// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Physical dimensions, quantities and the unit table (spec section 3.3).
//!
//! Every value is stored as an SI `f64` with a dimension vector over the base
//! units metre, kilogram, second, ampere and radian. Angles get their own base
//! dimension so that `"45 deg" + "3 mm"` is caught, even though SI treats the
//! radian as dimensionless.

use std::fmt;

use serde::Serialize;

/// Exponents of the base units `[m, kg, s, A, rad]`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
pub struct Dim(pub [i8; 5]);

impl Dim {
    /// A pure number.
    pub const NONE: Dim = Dim([0, 0, 0, 0, 0]);
    /// Metres.
    pub const LENGTH: Dim = Dim([1, 0, 0, 0, 0]);
    /// Hertz.
    pub const FREQUENCY: Dim = Dim([0, 0, -1, 0, 0]);
    /// Radians.
    pub const ANGLE: Dim = Dim([0, 0, 0, 0, 1]);
    /// Metres per second.
    pub const VELOCITY: Dim = Dim([1, 0, -1, 0, 0]);
    /// Ohms.
    pub const IMPEDANCE: Dim = Dim([2, 1, -3, -2, 0]);
    /// Henries.
    pub const INDUCTANCE: Dim = Dim([2, 1, -2, -2, 0]);
    /// Farads.
    pub const CAPACITANCE: Dim = Dim([-2, -1, 4, 2, 0]);
    /// Siemens per metre.
    pub const CONDUCTIVITY: Dim = Dim([-3, -1, 3, 2, 0]);

    /// The product of two dimensions, or `None` on exponent overflow.
    pub fn times(self, other: Dim) -> Option<Dim> {
        self.zip(other, i8::checked_add)
    }

    /// The quotient of two dimensions, or `None` on exponent overflow.
    pub fn per(self, other: Dim) -> Option<Dim> {
        self.zip(other, i8::checked_sub)
    }

    /// This dimension raised to an integer power.
    pub fn powi(self, n: i8) -> Option<Dim> {
        let mut out = [0i8; 5];
        for (o, e) in out.iter_mut().zip(self.0) {
            *o = e.checked_mul(n)?;
        }
        Some(Dim(out))
    }

    /// The square root, if every exponent is even.
    pub fn sqrt(self) -> Option<Dim> {
        if self.0.iter().all(|e| e % 2 == 0) {
            Some(Dim(self.0.map(|e| e / 2)))
        } else {
            None
        }
    }

    fn zip(self, other: Dim, f: fn(i8, i8) -> Option<i8>) -> Option<Dim> {
        let mut out = [0i8; 5];
        for i in 0..5 {
            out[i] = f(self.0[i], other.0[i])?;
        }
        Some(Dim(out))
    }

    /// A readable name: `length`, `frequency`, ... or base units such as `m^2 s^-1`.
    pub fn name(self) -> String {
        const NAMED: &[(Dim, &str)] = &[
            (Dim::NONE, "a plain number"),
            (Dim::LENGTH, "length"),
            (Dim::FREQUENCY, "frequency"),
            (Dim::ANGLE, "angle"),
            (Dim::VELOCITY, "velocity"),
            (Dim::IMPEDANCE, "impedance"),
            (Dim::INDUCTANCE, "inductance"),
            (Dim::CAPACITANCE, "capacitance"),
            (Dim::CONDUCTIVITY, "conductivity"),
        ];
        if let Some((_, n)) = NAMED.iter().find(|(d, _)| *d == self) {
            return (*n).to_string();
        }
        let symbols = ["m", "kg", "s", "A", "rad"];
        let parts: Vec<String> = self
            .0
            .iter()
            .zip(symbols)
            .filter(|(e, _)| **e != 0)
            .map(|(e, s)| {
                if *e == 1 {
                    s.to_string()
                } else {
                    format!("{s}^{e}")
                }
            })
            .collect();
        parts.join(" ")
    }
}

impl fmt::Display for Dim {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name())
    }
}

/// A value in SI units with its dimension.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Quantity {
    /// The value in SI base units (radians for angles).
    pub value: f64,
    /// Its dimension.
    pub dim: Dim,
}

impl Quantity {
    /// A quantity of the given value and dimension.
    pub fn new(value: f64, dim: Dim) -> Self {
        Quantity { value, dim }
    }

    /// A plain number.
    pub fn number(value: f64) -> Self {
        Quantity::new(value, Dim::NONE)
    }
}

/// A unit that can follow a number in an expression, such as `mm` or `MHz`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unit {
    /// The ASCII spelling.
    pub name: &'static str,
    /// The value of one of this unit in SI.
    pub factor: f64,
    /// The dimension.
    pub dim: Dim,
}

const fn u(name: &'static str, factor: f64, dim: Dim) -> Unit {
    Unit { name, factor, dim }
}

/// Every unit the expression language knows (spec section 3.3).
pub const UNITS: &[Unit] = &[
    u("m", 1.0, Dim::LENGTH),
    u("cm", 1e-2, Dim::LENGTH),
    u("mm", 1e-3, Dim::LENGTH),
    u("um", 1e-6, Dim::LENGTH),
    u("in", 0.0254, Dim::LENGTH),
    u("ft", 0.3048, Dim::LENGTH),
    u("Hz", 1.0, Dim::FREQUENCY),
    u("kHz", 1e3, Dim::FREQUENCY),
    u("MHz", 1e6, Dim::FREQUENCY),
    u("GHz", 1e9, Dim::FREQUENCY),
    u("deg", std::f64::consts::PI / 180.0, Dim::ANGLE),
    u("rad", 1.0, Dim::ANGLE),
    u("ohm", 1.0, Dim::IMPEDANCE),
    u("kohm", 1e3, Dim::IMPEDANCE),
    u("H", 1.0, Dim::INDUCTANCE),
    u("mH", 1e-3, Dim::INDUCTANCE),
    u("uH", 1e-6, Dim::INDUCTANCE),
    u("nH", 1e-9, Dim::INDUCTANCE),
    u("F", 1.0, Dim::CAPACITANCE),
    u("uF", 1e-6, Dim::CAPACITANCE),
    u("nF", 1e-9, Dim::CAPACITANCE),
    u("pF", 1e-12, Dim::CAPACITANCE),
    u("S/m", 1.0, Dim::CONDUCTIVITY),
];

/// Look up a unit by its exact spelling.
pub fn unit(name: &str) -> Option<&'static Unit> {
    UNITS.iter().find(|u| u.name == name)
}

/// Look up a length unit (for `[design] units`).
pub fn length_unit(name: &str) -> Option<&'static Unit> {
    unit(name).filter(|u| u.dim == Dim::LENGTH)
}

/// The speed of light in vacuum, m/s (exact, by definition of the metre).
pub const C0: f64 = 299_792_458.0;

/// Format `x` with up to `sig` significant digits, without trailing zeros.
pub fn fmt_sig(x: f64, sig: usize) -> String {
    if x == 0.0 || !x.is_finite() {
        return format!("{x}");
    }
    let mag = x.abs().log10().floor() as i32;
    if !(-4..=6).contains(&mag) {
        let s = format!("{:.*e}", sig.saturating_sub(1), x);
        // Trim zeros in the mantissa: 1.500e3 -> 1.5e3.
        if let Some((m, e)) = s.split_once('e') {
            let m = if m.contains('.') {
                m.trim_end_matches('0').trim_end_matches('.')
            } else {
                m
            };
            return format!("{m}e{e}");
        }
        return s;
    }
    let decimals = (sig as i32 - 1 - mag).max(0) as usize;
    let s = format!("{x:.decimals$}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

/// Format a quantity for people, choosing a sensible unit for its dimension.
/// Lengths use `length_unit` (the design's default unit).
pub fn display(q: Quantity, length_unit: &Unit) -> String {
    let v = q.value;
    let pick = |units: &[&str]| -> String {
        // Use the largest unit that keeps the number at or above 1.
        let mut chosen = unit(units[0]).expect("unit in table");
        for name in units {
            let u = unit(name).expect("unit in table");
            if v.abs() >= u.factor * 0.999_999 {
                chosen = u;
            }
        }
        format!("{} {}", fmt_sig(v / chosen.factor, 6), chosen.name)
    };
    match q.dim {
        Dim::NONE => fmt_sig(v, 6),
        Dim::LENGTH => format!(
            "{} {}",
            fmt_sig(v / length_unit.factor, 6),
            length_unit.name
        ),
        Dim::FREQUENCY => pick(&["Hz", "kHz", "MHz", "GHz"]),
        Dim::ANGLE => format!("{} deg", fmt_sig(v.to_degrees(), 6)),
        Dim::IMPEDANCE => pick(&["ohm", "kohm"]),
        Dim::INDUCTANCE => pick(&["nH", "uH", "mH", "H"]),
        Dim::CAPACITANCE => pick(&["pF", "nF", "uF", "F"]),
        Dim::CONDUCTIVITY => format!("{} S/m", fmt_sig(v, 6)),
        d => format!("{} {}", fmt_sig(v, 6), d.name()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lambda_is_a_length() {
        assert_eq!(Dim::VELOCITY.per(Dim::FREQUENCY), Some(Dim::LENGTH));
    }

    #[test]
    fn sqrt_needs_even_exponents() {
        assert_eq!(Dim::LENGTH.powi(2).unwrap().sqrt(), Some(Dim::LENGTH));
        assert_eq!(Dim::LENGTH.sqrt(), None);
    }

    #[test]
    fn names_are_readable() {
        assert_eq!(Dim::IMPEDANCE.name(), "impedance");
        assert_eq!(Dim([2, 0, -1, 0, 0]).name(), "m^2 s^-1");
    }

    #[test]
    fn formats_significant_digits() {
        assert_eq!(fmt_sig(81.9134, 4), "81.91");
        assert_eq!(fmt_sig(0.5, 6), "0.5");
        assert_eq!(fmt_sig(1500.0, 6), "1500");
        assert_eq!(fmt_sig(5.8e7, 6), "5.8e7");
        let mm = unit("mm").unwrap();
        assert_eq!(display(Quantity::new(0.0819, Dim::LENGTH), mm), "81.9 mm");
        assert_eq!(display(Quantity::new(915e6, Dim::FREQUENCY), mm), "915 MHz");
        assert_eq!(
            display(Quantity::new(2.2e-12, Dim::CAPACITANCE), mm),
            "2.2 pF"
        );
    }

    #[test]
    fn every_unit_is_ascii_and_unique() {
        let mut seen = std::collections::HashSet::new();
        for u in UNITS {
            assert!(u.name.is_ascii());
            assert!(seen.insert(u.name));
        }
    }
}
