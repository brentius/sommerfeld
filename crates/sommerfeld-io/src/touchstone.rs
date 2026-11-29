// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Touchstone 1.1 export (`.s1p`, `.s2p`, ... `.sNp`).

use std::fmt::Write;

use sommerfeld_analysis::sparams::Matrix;
use sommerfeld_engine::C64;

/// Write S-parameters as Touchstone 1.1, real/imaginary, frequencies in Hz.
/// Touchstone 1 has one reference impedance for all ports, so every entry of
/// `z0` must be equal. `comments` become `!` lines at the top.
pub fn write(s: &[(f64, Matrix)], z0: &[f64], comments: &[String]) -> Result<String, String> {
    let Some(&r) = z0.first() else {
        return Err("no ports".into());
    };
    if z0.iter().any(|z| (z - r).abs() > 1e-12 * r) {
        return Err(format!(
            "Touchstone 1 files need one reference impedance for all ports, but the ports use {}",
            z0.iter()
                .map(|z| format!("{z} ohm"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let n = z0.len();
    let mut out = String::new();
    for c in comments {
        let _ = writeln!(out, "! {c}");
    }
    let _ = writeln!(out, "# Hz S RI R {r}");
    let v = |c: C64| format!(" {:.11e} {:.11e}", c.re, c.im);
    for (f, m) in s {
        if m.len() != n {
            return Err("matrix size doesn't match the port count".into());
        }
        let mut line = format!("{f:.11e}");
        match n {
            1 => line += &v(m[0][0]),
            // Touchstone's 2-port order is S11 S21 S12 S22.
            2 => {
                for c in [m[0][0], m[1][0], m[0][1], m[1][1]] {
                    line += &v(c);
                }
            }
            _ => {
                // One matrix row per line group, at most four pairs per line.
                for (i, row) in m.iter().enumerate() {
                    for (j, c) in row.iter().enumerate() {
                        if (i > 0 && j == 0) || (j > 0 && j % 4 == 0) {
                            let _ = writeln!(out, "{line}");
                            line = String::from("               ");
                        }
                        line += &v(*c);
                    }
                }
            }
        }
        let _ = writeln!(out, "{line}");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_port() {
        let s = vec![(1e8, vec![vec![C64::new(0.5, -0.25)]])];
        let t = write(&s, &[50.0], &["test".into()]).unwrap();
        let lines: Vec<&str> = t.lines().collect();
        assert_eq!(lines[0], "! test");
        assert_eq!(lines[1], "# Hz S RI R 50");
        assert_eq!(
            lines[2],
            "1.00000000000e8 5.00000000000e-1 -2.50000000000e-1"
        );
    }

    #[test]
    fn two_port_column_order() {
        let c = |x: f64| C64::real(x);
        let s = vec![(1e8, vec![vec![c(11.0), c(12.0)], vec![c(21.0), c(22.0)]])];
        let t = write(&s, &[50.0, 50.0], &[]).unwrap();
        let nums: Vec<f64> = t
            .lines()
            .nth(1)
            .unwrap()
            .split_whitespace()
            .map(|x| x.parse().unwrap())
            .collect();
        assert_eq!(nums, [1e8, 11.0, 0.0, 21.0, 0.0, 12.0, 0.0, 22.0, 0.0]);
    }

    #[test]
    fn mixed_reference_impedances_are_refused() {
        assert!(write(&[], &[50.0, 75.0], &[]).is_err());
    }
}
