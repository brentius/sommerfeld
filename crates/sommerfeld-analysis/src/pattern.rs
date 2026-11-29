// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Pattern metrics from the raw far field (spec section 7).
//!
//! The engine gives r E_theta and r E_phi (peak phasors, volts) on a regular
//! theta/phi grid for the design's own excitation, and the input power
//! P_in = 1/2 Re(V I*). From these:
//! - radiation intensity U = (|r E_theta|^2 + |r E_phi|^2) / (2 eta0), W/sr;
//! - gain G = 4 pi U / P_in (realized against the input power, as NEC does);
//! - directivity D = 4 pi U / P_rad with P_rad = P_in - structure and network losses;
//! - efficiency P_rad / P_in.
//!
//! Over real ground, P_rad also excludes power absorbed by the ground only
//! through the gain; the budget can't separate it, so directivity there is
//! relative to the power leaving the structure.

use serde::Serialize;
use sommerfeld_engine::{C64, FarFieldPoint, FrequencyResult};

/// The impedance of free space, ohms (mu0 c, with the 2019 SI mu0).
pub const ETA0: f64 = 376.730_313_412;

/// Radiation intensity at a far-field point, W/sr.
pub fn intensity(p: &FarFieldPoint) -> f64 {
    (p.e_theta.norm_sqr() + p.e_phi.norm_sqr()) / (2.0 * ETA0)
}

/// Decibels of a power ratio; very small values clamp to -999 dB.
pub fn db(x: f64) -> f64 {
    if x <= 1e-100 {
        -999.0
    } else {
        10.0 * x.log10()
    }
}

/// Right- and left-hand circular components (IEEE convention, e^(j omega t)):
/// E_R = (E_theta + j E_phi) / sqrt 2, E_L = (E_theta - j E_phi) / sqrt 2.
pub fn circular(p: &FarFieldPoint) -> (C64, C64) {
    let j_ephi = C64::new(-p.e_phi.im, p.e_phi.re);
    let s = std::f64::consts::FRAC_1_SQRT_2;
    ((p.e_theta + j_ephi).scale(s), (p.e_theta - j_ephi).scale(s))
}

/// A regular theta/phi grid over the far-field points.
struct Grid<'a> {
    pts: &'a [FarFieldPoint],
    thetas: Vec<f64>,
    phis: Vec<f64>,
}

impl<'a> Grid<'a> {
    fn new(pts: &'a [FarFieldPoint]) -> Option<Self> {
        let mut thetas: Vec<f64> = Vec::new();
        let mut phis: Vec<f64> = Vec::new();
        for p in pts {
            if !thetas.iter().any(|t| (t - p.theta).abs() < 1e-9) {
                thetas.push(p.theta);
            }
            if !phis.iter().any(|f| (f - p.phi).abs() < 1e-9) {
                phis.push(p.phi);
            }
        }
        thetas.sort_by(f64::total_cmp);
        phis.sort_by(f64::total_cmp);
        (thetas.len() * phis.len() == pts.len()).then_some(Grid { pts, thetas, phis })
    }

    fn at(&self, it: usize, ip: usize) -> &FarFieldPoint {
        let (t, f) = (self.thetas[it], self.phis[ip]);
        self.pts
            .iter()
            .find(|p| (p.theta - t).abs() < 1e-9 && (p.phi - f).abs() < 1e-9)
            .expect("regular grid")
    }

    /// Whether phi covers a full turn (so it wraps around).
    fn full_phi(&self) -> bool {
        let n = self.phis.len();
        n >= 2 && {
            let step = self.phis[1] - self.phis[0];
            (self.phis[n - 1] + step - self.phis[0] - std::f64::consts::TAU).abs() < 1e-6
        }
    }
}

/// Pattern metrics at one frequency.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PatternMetrics {
    /// Peak gain, dBi.
    pub gain_dbi: f64,
    /// Peak directivity, dBi.
    pub directivity_dbi: f64,
    /// Radiation efficiency, 0 to 1.
    pub efficiency: f64,
    /// Direction of the peak: theta and phi, radians.
    pub peak_theta: f64,
    /// See `peak_theta`.
    pub peak_phi: f64,
    /// Elevation of the peak above the horizon, radians (90 deg - theta).
    pub takeoff_angle: f64,
    /// Gain at the peak over the gain in the opposite azimuth at the same
    /// elevation, dB, if that direction is on the grid.
    pub front_to_back_db: Option<f64>,
    /// Half-power width in azimuth at the peak's elevation, radians (None for omnidirectional).
    pub beamwidth_azimuth: Option<f64>,
    /// Half-power width in elevation at the peak's azimuth, radians (None if it doesn't drop 3 dB on the grid).
    pub beamwidth_elevation: Option<f64>,
    /// Peak right-hand circular gain, dBic.
    pub rhcp_gain_dbi: f64,
    /// Peak left-hand circular gain, dBic.
    pub lhcp_gain_dbi: f64,
}

/// Pattern metrics for `r`, or `None` if it has no regular far-field grid.
pub fn metrics(r: &FrequencyResult) -> Option<PatternMetrics> {
    let pts = r.far_field.as_deref()?;
    let grid = Grid::new(pts)?;
    let p_in = r.power.input;
    if p_in <= 0.0 {
        return None;
    }
    let p_rad = (p_in - r.power.structure_loss - r.power.network_loss).max(1e-300);
    let gain = |p: &FarFieldPoint| 4.0 * std::f64::consts::PI * intensity(p) / p_in;

    let (mut it_pk, mut ip_pk, mut g_pk) = (0, 0, -1.0);
    let (mut g_r, mut g_l) = (0.0f64, 0.0f64);
    for it in 0..grid.thetas.len() {
        for ip in 0..grid.phis.len() {
            let p = grid.at(it, ip);
            let g = gain(p);
            if g > g_pk {
                (it_pk, ip_pk, g_pk) = (it, ip, g);
            }
            let (er, el) = circular(p);
            let k = 4.0 * std::f64::consts::PI / (2.0 * ETA0 * p_in);
            g_r = g_r.max(k * er.norm_sqr());
            g_l = g_l.max(k * el.norm_sqr());
        }
    }
    let peak = grid.at(it_pk, ip_pk);
    let nph = grid.phis.len();
    let g_db = |it: usize, ip: usize| db(gain(grid.at(it, ip)));
    let peak_db = db(g_pk);

    // Front-to-back: the opposite azimuth at the same theta.
    let back_phi = (peak.phi + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU);
    let front_to_back_db = grid
        .phis
        .iter()
        .position(|f| {
            (f - back_phi).abs() < 1e-6 || (f - back_phi).abs() > std::f64::consts::TAU - 1e-6
        })
        .map(|ip| peak_db - g_db(it_pk, ip));

    // Half-power width along a cut: walk both ways from the peak until the
    // gain falls 3 dB, interpolating linearly in dB.
    let half_width = |len: usize,
                      wrap: bool,
                      step: f64,
                      at: &dyn Fn(usize) -> f64,
                      start: usize|
     -> Option<f64> {
        let target = at(start) - 3.0;
        let mut sides = [0.0; 2];
        for (side, dir) in [1isize, -1].into_iter().enumerate() {
            let mut prev = at(start);
            let mut found = None;
            for k in 1..len {
                let idx = start as isize + dir * k as isize;
                let idx = if wrap {
                    idx.rem_euclid(len as isize) as usize
                } else if idx < 0 || idx >= len as isize {
                    break;
                } else {
                    idx as usize
                };
                let g = at(idx);
                if g <= target {
                    found = Some((k as f64 - 1.0 + (prev - target) / (prev - g)) * step);
                    break;
                }
                prev = g;
            }
            sides[side] = found?;
        }
        Some(sides[0] + sides[1])
    };
    let beamwidth_azimuth = if grid.full_phi() && nph > 2 {
        let step = grid.phis[1] - grid.phis[0];
        half_width(nph, true, step, &|ip| g_db(it_pk, ip), ip_pk)
    } else {
        None
    };
    let beamwidth_elevation = if grid.thetas.len() > 2 {
        let step = grid.thetas[1] - grid.thetas[0];
        half_width(grid.thetas.len(), false, step, &|it| g_db(it, ip_pk), it_pk)
    } else {
        None
    };

    Some(PatternMetrics {
        gain_dbi: peak_db,
        directivity_dbi: db(4.0 * std::f64::consts::PI * intensity(peak) / p_rad),
        efficiency: p_rad / p_in,
        peak_theta: peak.theta,
        peak_phi: peak.phi,
        takeoff_angle: std::f64::consts::FRAC_PI_2 - peak.theta,
        front_to_back_db,
        beamwidth_azimuth,
        beamwidth_elevation,
        rhcp_gain_dbi: db(g_r),
        lhcp_gain_dbi: db(g_l),
    })
}

/// The power radiated through the grid, W: the integral of U over the
/// sampled solid angle (trapezoid rule in theta with sin(theta) weights, and
/// a periodic sum in phi). `None` unless phi covers a full turn and theta
/// starts at the zenith.
pub fn radiated_power(r: &FrequencyResult) -> Option<f64> {
    let pts = r.far_field.as_deref()?;
    let grid = Grid::new(pts)?;
    let (nt, np) = (grid.thetas.len(), grid.phis.len());
    if nt < 3 || !grid.full_phi() || grid.thetas[0].abs() > 1e-9 {
        return None;
    }
    let dth = grid.thetas[1] - grid.thetas[0];
    let dph = std::f64::consts::TAU / np as f64;
    let mut total = 0.0;
    for it in 0..nt {
        let w = if it == 0 || it == nt - 1 { 0.5 } else { 1.0 };
        let ring: f64 = (0..np).map(|ip| intensity(grid.at(it, ip))).sum();
        total += w * ring * grid.thetas[it].sin();
    }
    Some(total * dth * dph)
}

/// The largest theta on the grid, radians.
pub fn theta_max(r: &FrequencyResult) -> Option<f64> {
    r.far_field
        .as_ref()?
        .iter()
        .map(|p| p.theta)
        .reduce(f64::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sommerfeld_engine::PowerBudget;

    /// A short-dipole pattern (E_theta = k sin theta) on a 5-degree full sphere,
    /// scaled so that it radiates `p_rad` watts.
    fn short_dipole(p_in: f64, p_rad: f64) -> FrequencyResult {
        // Radiated power of |rE| = k sin(theta): (8 pi / 3) k^2 / (2 eta0).
        let k = (p_rad * 2.0 * ETA0 * 3.0 / (8.0 * std::f64::consts::PI)).sqrt();
        let mut ff = Vec::new();
        for it in 0..=36 {
            for ip in 0..72 {
                let theta = (5.0 * it as f64).to_radians();
                ff.push(FarFieldPoint {
                    theta,
                    phi: (5.0 * ip as f64).to_radians(),
                    e_theta: C64::real(k * theta.sin()),
                    e_phi: C64::ZERO,
                });
            }
        }
        FrequencyResult {
            frequency: 1e8,
            ports: vec![],
            currents: None,
            far_field: Some(ff),
            power: PowerBudget {
                input: p_in,
                structure_loss: p_in - p_rad,
                network_loss: 0.0,
            },
        }
    }

    #[test]
    fn short_dipole_metrics() {
        let r = short_dipole(1.0, 1.0);
        let m = metrics(&r).unwrap();
        // Directivity of a short dipole is 1.5 (1.76 dBi), broadside.
        assert!(
            (m.gain_dbi - 1.5f64.log10() * 10.0).abs() < 1e-9,
            "{}",
            m.gain_dbi
        );
        assert!((m.peak_theta.to_degrees() - 90.0).abs() < 1e-9);
        assert!(m.beamwidth_azimuth.is_none(), "omnidirectional");
        // Half-power at sin^2 = 1/2: theta = 45 and 135 deg, so 90 deg wide
        // (linear interpolation on a 5-degree grid is close).
        let bw = m.beamwidth_elevation.unwrap().to_degrees();
        assert!((bw - 90.0).abs() < 0.5, "{bw}");
        assert!((m.efficiency - 1.0).abs() < 1e-12);
        assert!(m.front_to_back_db.unwrap().abs() < 1e-9);
        // Linear polarization: equal RHCP and LHCP, each 3 dB below the total.
        assert!((m.rhcp_gain_dbi - (m.gain_dbi - 3.0103)).abs() < 1e-3);
        assert!((m.rhcp_gain_dbi - m.lhcp_gain_dbi).abs() < 1e-9);
    }

    #[test]
    fn efficiency_and_directivity_with_losses() {
        let r = short_dipole(2.0, 1.0);
        let m = metrics(&r).unwrap();
        assert!((m.efficiency - 0.5).abs() < 1e-12);
        assert!((m.directivity_dbi - 1.5f64.log10() * 10.0).abs() < 1e-9);
        assert!((m.gain_dbi - m.directivity_dbi + 3.0103).abs() < 1e-3);
    }

    #[test]
    fn integration_recovers_the_radiated_power() {
        let r = short_dipole(1.0, 1.0);
        let p = radiated_power(&r).unwrap();
        // Trapezoid on a 5-degree grid: well within the 1% energy-balance tolerance.
        assert!((p - 1.0).abs() < 2e-3, "{p}");
    }

    #[test]
    fn circular_components() {
        // Pure RHCP toward the zenith: E = theta_hat - j phi_hat.
        let p = FarFieldPoint {
            theta: 0.0,
            phi: 0.0,
            e_theta: C64::ONE,
            e_phi: C64::new(0.0, -1.0),
        };
        let (r, l) = circular(&p);
        assert!((r.abs() - 2f64.sqrt()).abs() < 1e-12 && l.abs() < 1e-12);
    }
}
