// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! The N-port scattering matrix.
//!
//! Each port k is driven with 1 V while every other source is 0 V (a short),
//! which gives column k of the short-circuit admittance matrix: Y[j][k] is the
//! current at port j. With real reference impedances r_i and D = diag(sqrt(r_i)),
//! the power-wave scattering matrix is S = (I - D Y D)(I + D Y D)^-1. For one
//! port this is the familiar (Z - Z0) / (Z + Z0).

use sommerfeld_engine::{C64, FrequencyResult, SolveJob};

/// One job per port: that port at 1 V, the others at 0 V.
pub fn port_jobs(job: &SolveJob) -> Vec<SolveJob> {
    (0..job.excitations.len())
        .map(|k| {
            let mut j = job.clone();
            for (i, e) in j.excitations.iter_mut().enumerate() {
                e.voltage = if i == k { C64::ONE } else { C64::ZERO };
            }
            j
        })
        .collect()
}

/// A square complex matrix, row-major.
pub type Matrix = Vec<Vec<C64>>;

/// The S matrix at each frequency from the results of [`port_jobs`]
/// (`per_port[k]` is the solve with port k driven) and each port's reference
/// impedance. Port order is the job's excitation order.
pub fn s_matrices(
    job: &SolveJob,
    per_port: &[Vec<FrequencyResult>],
    z0: &[f64],
) -> Result<Vec<(f64, Matrix)>, String> {
    let n = job.excitations.len();
    if per_port.len() != n || z0.len() != n {
        return Err("one solve per port is needed".into());
    }
    if let Some(r) = z0.iter().find(|r| **r <= 0.0) {
        return Err(format!("reference impedance {r} ohm must be positive"));
    }
    let d: Vec<f64> = z0.iter().map(|r| r.sqrt()).collect();
    let mut out = Vec::new();
    for (fi, &f) in job.frequencies.iter().enumerate() {
        // Y[j][k] = current at port j with port k driven at 1 V.
        let mut a = vec![vec![C64::ZERO; n]; n]; // D Y D
        for (k, runs) in per_port.iter().enumerate() {
            let r = runs.get(fi).ok_or("missing result")?;
            for (j, e) in job.excitations.iter().enumerate() {
                let p = r
                    .ports
                    .iter()
                    .find(|p| p.id == e.id)
                    .ok_or("missing port")?;
                a[j][k] = p.current.scale(d[j] * d[k]);
            }
        }
        let ident = |i: usize, j: usize| if i == j { C64::ONE } else { C64::ZERO };
        let minus: Matrix = (0..n)
            .map(|i| (0..n).map(|j| ident(i, j) - a[i][j]).collect())
            .collect();
        let plus: Matrix = (0..n)
            .map(|i| (0..n).map(|j| ident(i, j) + a[i][j]).collect())
            .collect();
        let inv = invert(plus).ok_or_else(|| format!("singular network at {f} Hz"))?;
        out.push((f, multiply(&minus, &inv)));
    }
    Ok(out)
}

fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    let n = a.len();
    (0..n)
        .map(|i| {
            (0..n)
                .map(|j| (0..n).fold(C64::ZERO, |s, k| s + a[i][k] * b[k][j]))
                .collect()
        })
        .collect()
}

/// Gauss-Jordan inversion with partial pivoting.
fn invert(mut a: Matrix) -> Option<Matrix> {
    let n = a.len();
    let mut inv: Matrix = (0..n)
        .map(|i| {
            (0..n)
                .map(|j| if i == j { C64::ONE } else { C64::ZERO })
                .collect()
        })
        .collect();
    for col in 0..n {
        let piv = (col..n).max_by(|&x, &y| a[x][col].abs().total_cmp(&a[y][col].abs()))?;
        if a[piv][col].abs() < 1e-300 {
            return None;
        }
        a.swap(col, piv);
        inv.swap(col, piv);
        let p = a[col][col];
        for j in 0..n {
            a[col][j] = a[col][j] / p;
            inv[col][j] = inv[col][j] / p;
        }
        for row in 0..n {
            if row != col {
                let f = a[row][col];
                for j in 0..n {
                    a[row][j] = a[row][j] - f * a[col][j];
                    inv[row][j] = inv[row][j] - f * inv[col][j];
                }
            }
        }
    }
    Some(inv)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sommerfeld_engine::{Excitation, JobGround, OutputRequest, PortResult, PowerBudget};

    fn job(n: usize) -> SolveJob {
        SolveJob {
            wires: vec![],
            ground: JobGround::FreeSpace,
            excitations: (0..n)
                .map(|i| Excitation {
                    id: format!("p{i}"),
                    segment: i,
                    voltage: C64::ONE,
                })
                .collect(),
            loads: vec![],
            tlines: vec![],
            frequencies: vec![1e8],
            outputs: OutputRequest::default(),
        }
    }

    fn result(currents: &[C64]) -> FrequencyResult {
        FrequencyResult {
            frequency: 1e8,
            ports: currents
                .iter()
                .enumerate()
                .map(|(i, c)| PortResult {
                    id: format!("p{i}"),
                    voltage: C64::ONE,
                    current: *c,
                })
                .collect(),
            currents: None,
            far_field: None,
            power: PowerBudget::default(),
        }
    }

    #[test]
    fn one_port_is_the_reflection_coefficient() {
        let z = C64::new(73.0, 42.5);
        let s = s_matrices(&job(1), &[vec![result(&[C64::ONE / z])]], &[50.0]).unwrap();
        let want = (z - C64::real(50.0)) / (z + C64::real(50.0));
        assert!((s[0].1[0][0] - want).abs() < 1e-14);
    }

    #[test]
    fn two_matched_uncoupled_ports_have_zero_s() {
        // Each port sees 50 ohm and there is no coupling.
        let y = C64::real(1.0 / 50.0);
        let s = s_matrices(
            &job(2),
            &[vec![result(&[y, C64::ZERO])], vec![result(&[C64::ZERO, y])]],
            &[50.0, 50.0],
        )
        .unwrap();
        for row in &s[0].1 {
            for v in row {
                assert!(v.abs() < 1e-14);
            }
        }
    }

    #[test]
    fn inverse_is_an_inverse() {
        let m = vec![
            vec![C64::new(2.0, 1.0), C64::new(0.5, 0.0), C64::new(0.0, -1.0)],
            vec![C64::new(1.0, 0.0), C64::new(3.0, -2.0), C64::new(0.2, 0.1)],
            vec![C64::new(0.0, 0.3), C64::new(1.0, 1.0), C64::new(4.0, 0.0)],
        ];
        let p = multiply(&m, &invert(m.clone()).unwrap());
        for (i, row) in p.iter().enumerate() {
            for (j, v) in row.iter().enumerate() {
                let want = if i == j { C64::ONE } else { C64::ZERO };
                assert!((*v - want).abs() < 1e-13);
            }
        }
    }
}
