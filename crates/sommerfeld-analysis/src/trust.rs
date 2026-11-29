// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Physics sanity checks after a solve, and the convergence check
//! (spec sections 6.2 and 6.3).

use serde::Serialize;
use sommerfeld_engine::{FrequencyResult, JobGround};
use sommerfeld_model::Model;

use crate::pattern;

/// Energy balance passes within this relative error.
pub const ENERGY_TOLERANCE: f64 = 0.01;
/// The Average Gain Test passes within this many dB of 0 dB.
pub const AVERAGE_GAIN_TOLERANCE_DB: f64 = 0.1;

/// Input power against radiated power plus losses at one frequency.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EnergyBalance {
    /// Hz.
    pub frequency: f64,
    /// Power from the sources, W.
    pub input: f64,
    /// Far field integrated over the sphere (or hemisphere over perfect ground), W.
    pub radiated: f64,
    /// Structure and network losses, W.
    pub losses: f64,
    /// (radiated + losses - input) / input.
    pub relative_error: f64,
    /// Within [`ENERGY_TOLERANCE`].
    pub passed: bool,
}

/// The energy balance for `r`, if it can be checked: the far field must cover
/// the full sphere in free space, or the upper hemisphere over perfect ground.
/// Real ground absorbs power the budget can't account for, so it is not checked.
pub fn energy_balance(r: &FrequencyResult, ground: &JobGround) -> Option<EnergyBalance> {
    let theta_max = pattern::theta_max(r)?;
    let covers = match ground {
        JobGround::FreeSpace => (theta_max - std::f64::consts::PI).abs() < 1e-6,
        JobGround::Perfect => (theta_max - std::f64::consts::FRAC_PI_2).abs() < 1e-6,
        JobGround::Real { .. } => false,
    };
    if !covers || r.power.input <= 0.0 {
        return None;
    }
    let radiated = pattern::radiated_power(r)?;
    let losses = r.power.structure_loss + r.power.network_loss;
    let relative_error = (radiated + losses - r.power.input) / r.power.input;
    Some(EnergyBalance {
        frequency: r.frequency,
        input: r.power.input,
        radiated,
        losses,
        relative_error,
        passed: relative_error.abs() <= ENERGY_TOLERANCE,
    })
}

/// The Average Gain Test at one frequency.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AverageGain {
    /// Hz.
    pub frequency: f64,
    /// The gain averaged over the sphere, dB (0 dB for a correct lossless solve).
    pub average_gain_db: f64,
    /// Within [`AVERAGE_GAIN_TOLERANCE_DB`].
    pub passed: bool,
}

/// The Average Gain Test for `r`: only for lossless structures in free space
/// with a full-sphere far field.
pub fn average_gain(r: &FrequencyResult, ground: &JobGround) -> Option<AverageGain> {
    if *ground != JobGround::FreeSpace || r.power.structure_loss > 0.0 || r.power.network_loss > 0.0
    {
        return None;
    }
    let e = energy_balance(r, ground)?;
    let average_gain_db = pattern::db(e.radiated / e.input);
    Some(AverageGain {
        frequency: r.frequency,
        average_gain_db,
        passed: average_gain_db.abs() <= AVERAGE_GAIN_TOLERANCE_DB,
    })
}

/// Settings for the convergence check.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct ConvergenceSettings {
    /// How much denser the second mesh is (2 by default, 4 for a deep check).
    pub factor: f64,
    /// Largest allowed |dZ| / |Z|.
    pub z_tolerance: f64,
    /// Largest allowed change in peak gain, dB.
    pub gain_tolerance_db: f64,
}

impl Default for ConvergenceSettings {
    fn default() -> Self {
        ConvergenceSettings {
            factor: 2.0,
            z_tolerance: 0.02,
            gain_tolerance_db: 0.2,
        }
    }
}

/// `model` with every segment count multiplied by `factor`: automatic
/// densities scale, and fixed counts are multiplied (kept odd for centre-fed wires).
pub fn refined(model: &Model, factor: f64) -> Model {
    let mut m = model.clone();
    m.mesh.density.per_wavelength *= factor;
    m.mesh.density.name = format!("{} x{}", m.mesh.density.name, factor);
    for (_, d) in &mut m.mesh.overrides {
        d.per_wavelength *= factor;
    }
    let centre_fed: Vec<String> = model
        .sources
        .iter()
        .filter(|s| s.at == sommerfeld_model::model::Placement::Center)
        .map(|s| s.element.clone())
        .collect();
    for e in &mut m.elements {
        if let Some(n) = e.segments {
            let mut k = (n as f64 * factor).round().max(1.0) as u32;
            if centre_fed.contains(&e.id) && k.is_multiple_of(2) {
                k += 1;
            }
            e.segments = Some(k);
        }
    }
    m
}

/// The band edges and centre of a frequency list (fewer if it is short).
pub fn representative(freqs: &[f64]) -> Vec<f64> {
    let mut v: Vec<f64> = match freqs.len() {
        0 => vec![],
        1 | 2 => freqs.to_vec(),
        n => vec![freqs[0], freqs[n / 2], freqs[n - 1]],
    };
    v.dedup();
    v
}

/// One port at one frequency in the convergence check.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ConvergencePoint {
    /// Hz.
    pub frequency: f64,
    /// The port.
    pub port: String,
    /// Z on the design's mesh, ohms, as [re, im].
    pub z: [f64; 2],
    /// Z on the denser mesh.
    pub z_refined: [f64; 2],
    /// |dZ| / |Z|.
    pub z_change: f64,
    /// Peak gain change, dB, if both have a far field.
    pub gain_change_db: Option<f64>,
}

/// The convergence verdict.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Convergence {
    /// The settings used.
    pub settings: ConvergenceSettings,
    /// Segments on the design's mesh and on the denser one.
    pub segments: [usize; 2],
    /// Per port and frequency.
    pub points: Vec<ConvergencePoint>,
    /// Largest |dZ| / |Z|.
    pub max_z_change: f64,
    /// Largest peak-gain change, dB.
    pub max_gain_change_db: Option<f64>,
    /// Both within tolerance.
    pub converged: bool,
}

/// Compare results on the design's mesh (`coarse`) with results on a denser
/// mesh (`fine`), matched by frequency and port id.
pub fn compare(
    coarse: &[FrequencyResult],
    fine: &[FrequencyResult],
    segments: [usize; 2],
    settings: ConvergenceSettings,
) -> Convergence {
    let mut points = Vec::new();
    for c in coarse {
        let Some(f) = fine.iter().find(|f| f.frequency == c.frequency) else {
            continue;
        };
        let gain = |r: &FrequencyResult| pattern::metrics(r).map(|m| m.gain_dbi);
        let gain_change_db = gain(c).zip(gain(f)).map(|(a, b)| (b - a).abs());
        for pc in &c.ports {
            let Some(pf) = f.ports.iter().find(|p| p.id == pc.id) else {
                continue;
            };
            let z = pc.voltage / pc.current;
            let zr = pf.voltage / pf.current;
            points.push(ConvergencePoint {
                frequency: c.frequency,
                port: pc.id.clone(),
                z: [z.re, z.im],
                z_refined: [zr.re, zr.im],
                z_change: (zr - z).abs() / z.abs(),
                gain_change_db,
            });
        }
    }
    let max_z_change = points.iter().map(|p| p.z_change).fold(0.0, f64::max);
    let max_gain_change_db = points
        .iter()
        .filter_map(|p| p.gain_change_db)
        .reduce(f64::max);
    let converged = !points.is_empty()
        && max_z_change <= settings.z_tolerance
        && max_gain_change_db.is_none_or(|g| g <= settings.gain_tolerance_db);
    Convergence {
        settings,
        segments,
        points,
        max_z_change,
        max_gain_change_db,
        converged,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn representative_frequencies() {
        let f: Vec<f64> = (0..27).map(|i| i as f64).collect();
        assert_eq!(representative(&f), vec![0.0, 13.0, 26.0]);
        assert_eq!(representative(&[5.0]), vec![5.0]);
    }
}
