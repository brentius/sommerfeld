// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Built-in reference data: wire gauges, conductor materials and ground presets.
//!
//! All values here are **literature-derived** (standard tables, rounded) and
//! must be treated as typical values, not measurements of a particular wire or
//! site.

/// The radius in metres of American Wire Gauge `n` (`-3` is 0000, `-1` is 00,
/// `0` is 0), from the defining formula d = 0.127 mm * 92^((36 - n) / 39).
/// Gauges from -3 to 40 are accepted, including fractional ones.
pub fn awg_radius(n: f64) -> Option<f64> {
    if !(-3.0..=40.0).contains(&n) {
        return None;
    }
    let d = 0.127e-3 * 92f64.powf((36.0 - n) / 39.0);
    Some(d / 2.0)
}

/// Imperial Standard Wire Gauge diameters in inches, for gauges 7/0 to 50.
/// Index 0 is 7/0 (written as -6), index 6 is gauge 0, index 56 is gauge 50.
const SWG_INCHES: [f64; 57] = [
    0.500, 0.464, 0.432, 0.400, 0.372, 0.348, // 7/0 .. 2/0
    0.324, 0.300, 0.276, 0.252, 0.232, 0.212, 0.192, 0.176, 0.160, 0.144, // 0 .. 9
    0.128, 0.116, 0.104, 0.092, 0.080, 0.072, 0.064, 0.056, 0.048, 0.040, // 10 .. 19
    0.036, 0.032, 0.028, 0.024, 0.022, 0.020, 0.018, 0.0164, 0.0148, 0.0136, // 20 .. 29
    0.0124, 0.0116, 0.0108, 0.0100, 0.0092, 0.0084, 0.0076, 0.0068, 0.0060,
    0.0052, // 30 .. 39
    0.0048, 0.0044, 0.0040, 0.0036, 0.0032, 0.0028, 0.0024, 0.0020, 0.0016,
    0.0012, // 40 .. 49
    0.0010, // 50
];

/// The radius in metres of Standard Wire Gauge `n`. Whole gauges from -6
/// (7/0) to 50 are accepted; `0` is gauge 0 and `-1` is 2/0.
pub fn swg_radius(n: f64) -> Option<f64> {
    if n.fract() != 0.0 || !(-6.0..=50.0).contains(&n) {
        return None;
    }
    let d_in = SWG_INCHES[(n + 6.0) as usize];
    Some(d_in * 0.0254 / 2.0)
}

/// A conductor material: name and conductivity in S/m (`None` for a perfect conductor).
pub const MATERIALS: &[(&str, Option<f64>)] = &[
    ("perfect", None),
    ("copper", Some(5.8e7)),
    ("silver", Some(6.3e7)),
    ("gold", Some(4.1e7)),
    ("aluminum", Some(3.5e7)),
    ("aluminium", Some(3.5e7)),
    ("brass", Some(1.5e7)),
    ("stainless_steel", Some(1.4e6)),
];

/// Look up a material by name.
pub fn material(name: &str) -> Option<Option<f64>> {
    MATERIALS.iter().find(|(n, _)| *n == name).map(|(_, s)| *s)
}

/// A ground preset: name, relative permittivity, conductivity in S/m.
/// These are the commonly used typical values for each ground type.
pub const GROUNDS: &[(&str, f64, f64)] = &[
    ("city", 3.0, 0.001),
    ("very_poor", 5.0, 0.001),
    ("poor", 13.0, 0.002),
    ("average", 13.0, 0.005),
    ("very_good", 20.0, 0.0303),
    ("fresh_water", 80.0, 0.001),
    ("sea_water", 81.0, 5.0),
];

/// Look up a ground preset by name, returning `(eps_r, sigma)`.
pub fn ground(name: &str) -> Option<(f64, f64)> {
    GROUNDS
        .iter()
        .find(|(n, ..)| *n == name)
        .map(|(_, e, s)| (*e, *s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn awg_matches_published_diameters() {
        // Published diameters (mm): 10 AWG 2.588, 14 AWG 1.628, 0000 AWG 11.684.
        for (n, d_mm) in [(10.0, 2.588), (14.0, 1.628), (-3.0, 11.684)] {
            let d = awg_radius(n).unwrap() * 2e3;
            assert!((d - d_mm).abs() < 2e-3, "AWG {n}: {d}");
        }
        assert!(awg_radius(41.0).is_none());
    }

    #[test]
    fn swg_lookup() {
        // SWG 14 is 0.080 in = 2.032 mm; SWG 0 is 0.324 in.
        assert!((swg_radius(14.0).unwrap() * 2.0 - 2.032e-3).abs() < 1e-9);
        assert!((swg_radius(0.0).unwrap() * 2.0 - 0.324 * 0.0254).abs() < 1e-12);
        assert!((swg_radius(-6.0).unwrap() * 2.0 - 0.5 * 0.0254).abs() < 1e-12);
        assert!(swg_radius(14.5).is_none());
        // The table must decrease monotonically.
        assert!(SWG_INCHES.windows(2).all(|w| w[0] > w[1]));
    }
}
