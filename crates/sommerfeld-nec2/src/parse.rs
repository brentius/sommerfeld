// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! A minimal parser for nec2c's text output (M0 spike).
//!
//! It extracts only raw engine outputs: the frequency, the source voltage and
//! current at each excitation, and the complex far-field components. Derived
//! quantities that nec2c also prints (impedance, gains, power budget) are
//! deliberately ignored; they are computed in `sommerfeld-analysis`. The full
//! parser, with golden-file tests, is M2 work.

/// A complex number as (real, imaginary).
pub type Complex = (f64, f64);

/// Raw values at one excitation.
#[derive(Debug, Clone, PartialEq)]
pub struct PortRaw {
    /// NEC wire tag number.
    pub tag: u32,
    /// Segment number (absolute).
    pub segment: u32,
    /// Source voltage in volts.
    pub voltage: Complex,
    /// Current into the source in amps.
    pub current: Complex,
}

/// One far-field sample.
#[derive(Debug, Clone, PartialEq)]
pub struct FarFieldRaw {
    /// Polar angle in degrees.
    pub theta_deg: f64,
    /// Azimuth in degrees.
    pub phi_deg: f64,
    /// E-theta as (magnitude in V/m, phase in degrees).
    pub e_theta: (f64, f64),
    /// E-phi as (magnitude in V/m, phase in degrees).
    pub e_phi: (f64, f64),
}

/// Raw results at one frequency.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FrequencyRaw {
    /// Frequency in hertz.
    pub freq_hz: f64,
    /// One entry per excitation.
    pub ports: Vec<PortRaw>,
    /// The far-field table, if one was requested.
    pub far_field: Vec<FarFieldRaw>,
    /// The power budget: input, structure loss, network loss (watts).
    pub power: (f64, f64, f64),
}

/// Parses nec2c output into one record per frequency.
pub fn parse_output(text: &str) -> Vec<FrequencyRaw> {
    let mut out: Vec<FrequencyRaw> = Vec::new();
    // Patch 0003's @SFD lines are interleaved with the tables; skip them here.
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| !l.trim_start().starts_with("@SFD"))
        .collect();
    let numeric = |l: &str| {
        l.split_whitespace()
            .next()
            .is_some_and(|w| w.parse::<f64>().is_ok())
    };
    // The data rows of the table whose title is at `i`: header lines are
    // skipped (nec2c and necpp print different numbers of them), then rows
    // are taken until the first non-numeric line.
    let rows = |i: usize, min_fields: usize| -> (Vec<Vec<&str>>, usize) {
        let mut j = i + 1;
        while j < lines.len() && !numeric(lines[j]) && j < i + 8 {
            j += 1;
        }
        let mut v = Vec::new();
        while j < lines.len() && numeric(lines[j]) {
            let f: Vec<&str> = lines[j].split_whitespace().collect();
            if f.len() < min_fields {
                break;
            }
            v.push(f);
            j += 1;
        }
        (v, j)
    };
    let power = |l: &str, key: &str| -> Option<f64> {
        l.trim()
            .strip_prefix(key)?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    };
    let mut i = 0;
    while i < lines.len() {
        let t = lines[i].trim();
        if let Some(rest) = t
            .strip_prefix("FREQUENCY :")
            .or_else(|| t.strip_prefix("FREQUENCY="))
        {
            let mhz = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(f64::NAN);
            out.push(FrequencyRaw {
                freq_hz: mhz * 1e6,
                ..Default::default()
            });
        } else if t.contains("ANTENNA INPUT PARAMETERS") {
            let (rs, next) = rows(i, 6);
            for f in rs {
                let num = |k: usize| f[k].parse::<f64>().unwrap_or(f64::NAN);
                if let (Ok(tag), Ok(segment), Some(cur)) =
                    (f[0].parse(), f[1].parse(), out.last_mut())
                {
                    cur.ports.push(PortRaw {
                        tag,
                        segment,
                        voltage: (num(2), num(3)),
                        current: (num(4), num(5)),
                    });
                }
            }
            i = next;
            continue;
        } else if t.contains("RADIATION PATTERNS") {
            let (rs, next) = rows(i, 11);
            for f in rs {
                // The polarization-sense column is blank when the field is zero,
                // so index the E-field columns from the end of the row.
                let n = f.len();
                let num = |k: usize| f[k].parse::<f64>().unwrap_or(f64::NAN);
                if let Some(cur) = out.last_mut() {
                    cur.far_field.push(FarFieldRaw {
                        theta_deg: num(0),
                        phi_deg: num(1),
                        e_theta: (num(n - 4), num(n - 3)),
                        e_phi: (num(n - 2), num(n - 1)),
                    });
                }
            }
            i = next;
            continue;
        } else if let Some(v) = power(t, "INPUT POWER   =") {
            if let Some(cur) = out.last_mut() {
                cur.power.0 = v;
            }
        } else if let Some(v) = power(t, "STRUCTURE LOSS=") {
            if let Some(cur) = out.last_mut() {
                cur.power.1 = v;
            }
        } else if let Some(v) = power(t, "NETWORK LOSS  =")
            && let Some(cur) = out.last_mut()
        {
            cur.power.2 = v;
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "
                               --------- FREQUENCY --------
                                FREQUENCY : 2.9979E+02 MHz
                                WAVELENGTH: 1.0000E+00 Mtr

                        --------- ANTENNA INPUT PARAMETERS ---------
  TAG   SEG       VOLTAGE (VOLTS)         CURRENT (AMPS)         IMPEDANCE (OHMS)        ADMITTANCE (MHOS)     POWER
  No:   No:     REAL      IMAGINARY     REAL      IMAGINARY     REAL      IMAGINARY    REAL       IMAGINARY   (WATTS)
    1    11  1.0000E+00  0.0000E+00  9.5049E-03 -5.3834E-03  7.9656E+01  4.5116E+01  9.5049E-03 -5.3834E-03  4.7525E-03


                             ---------- RADIATION PATTERNS -----------

 ---- ANGLES -----     ----- POWER GAINS -----       ---- POLARIZATION ----   ---- E(THETA) ----    ----- E(PHI) ------
  THETA      PHI       VERTC    HORIZ    TOTAL       AXIAL      TILT  SENSE   MAGNITUDE    PHASE    MAGNITUDE     PHASE
 DEGREES   DEGREES        DB       DB       DB       RATIO   DEGREES            VOLTS/M   DEGREES     VOLTS/M   DEGREES
    0.00      0.00   -999.99  -999.99  -999.99      0.0000      0.00         0.0000E+00      0.00  0.0000E+00      0.00
    5.00      0.00    -21.21  -999.99   -21.21      0.0000      0.00 LINEAR  4.6421E-02     58.47  0.0000E+00      0.00

";

    #[test]
    fn parses_ports_and_far_field() {
        let r = parse_output(SAMPLE);
        assert_eq!(r.len(), 1);
        let f = &r[0];
        assert!((f.freq_hz - 299.79e6).abs() < 1e3);
        assert_eq!(f.ports.len(), 1);
        assert_eq!((f.ports[0].tag, f.ports[0].segment), (1, 11));
        assert_eq!(f.ports[0].voltage, (1.0, 0.0));
        assert_eq!(f.ports[0].current, (9.5049e-3, -5.3834e-3));
        assert_eq!(f.far_field.len(), 2);
        assert_eq!(f.far_field[0].e_theta, (0.0, 0.0));
        assert_eq!(f.far_field[1].theta_deg, 5.0);
        assert_eq!(f.far_field[1].e_theta, (4.6421e-2, 58.47));
    }
}
