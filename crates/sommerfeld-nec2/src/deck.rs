// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Writing a NEC-2 card deck from a [`SolveJob`] (spec section 4.3).
//!
//! - Geometry is written as GW cards only. Straight elements become one GW
//!   with their segment count; arcs and helices arrive already split into
//!   chords and become one single-segment GW per chord, sharing the element's
//!   tag. That is the same geometry NEC's GA and GH cards would generate,
//!   without needing GM moves for arbitrarily placed curves.
//! - Sources, loads and transmission lines use absolute segment numbers
//!   (tag 0), which match the job's segment order because GW cards are
//!   written in that order.
//! - Units are metres and MHz. Every input line stays under nec2c's 132
//!   characters.

use std::fmt::Write;

use sommerfeld_engine::{JobGround, LoadKind, SolveJob};

/// How the deck ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeckEnd {
    /// `EN`: a complete deck for a stand-alone nec2c run.
    En,
    /// `NX`: one job for a server-mode worker.
    Nx,
}

/// The frequencies to put in the deck.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Frequencies<'a> {
    /// Exactly these, one FR card each.
    List(&'a [f64]),
    /// A linear sweep as a single FR card: start, step, count (Hz).
    Linear {
        /// First frequency, Hz.
        start: f64,
        /// Step, Hz.
        step: f64,
        /// Number of points.
        count: usize,
    },
}

/// A number in at most 15 characters with 9 significant digits.
fn n(x: f64) -> String {
    if x == 0.0 {
        return "0".into();
    }
    format!("{x:.8e}")
}

/// `true` when the frequencies are evenly spaced (to 1e-9 relative), so one FR
/// card can describe them.
pub fn linear(freqs: &[f64]) -> Option<Frequencies<'_>> {
    if freqs.len() < 2 {
        return None;
    }
    let step = (freqs[freqs.len() - 1] - freqs[0]) / (freqs.len() - 1) as f64;
    let even = freqs
        .iter()
        .enumerate()
        .all(|(i, f)| (f - (freqs[0] + step * i as f64)).abs() <= 1e-9 * f.abs());
    even.then_some(Frequencies::Linear {
        start: freqs[0],
        step,
        count: freqs.len(),
    })
}

/// Write `job` as a NEC-2 deck at `freqs`, with `comments` as CM lines.
pub fn write_deck(
    job: &SolveJob,
    freqs: Frequencies<'_>,
    end: DeckEnd,
    comments: &[String],
) -> String {
    let mut d = String::new();
    for c in comments {
        // CM lines are free text, but keep them ASCII and short.
        let c: String = c
            .chars()
            .map(|ch| {
                if ch.is_ascii() && !ch.is_ascii_control() {
                    ch
                } else {
                    '?'
                }
            })
            .take(120)
            .collect();
        let _ = writeln!(d, "CM {c}");
    }
    let _ = writeln!(d, "CE");

    for w in &job.wires {
        let [x1, y1, z1] = w.start;
        let [x2, y2, z2] = w.end;
        let _ = writeln!(
            d,
            "GW {} {} {} {} {} {} {} {} {}",
            w.tag,
            w.segments,
            n(x1),
            n(y1),
            n(z1),
            n(x2),
            n(y2),
            n(z2),
            n(w.radius)
        );
    }
    let has_ground = !matches!(job.ground, JobGround::FreeSpace);
    let _ = writeln!(d, "GE {}", i32::from(has_ground));

    match job.ground {
        JobGround::FreeSpace => {}
        JobGround::Perfect => {
            let _ = writeln!(d, "GN 1");
        }
        JobGround::Real {
            sommerfeld,
            eps_r,
            sigma,
        } => {
            let _ = writeln!(
                d,
                "GN {} 0 0 0 {} {}",
                if sommerfeld { 2 } else { 0 },
                n(eps_r),
                n(sigma)
            );
        }
    }

    for l in &job.loads {
        let (first, last) = (l.first + 1, l.last + 1);
        let o = |v: Option<f64>| n(v.unwrap_or(0.0));
        let _ = match l.kind {
            LoadKind::SeriesRlc { r, l: ind, c } => {
                writeln!(d, "LD 0 0 {first} {last} {} {} {}", o(r), o(ind), o(c))
            }
            LoadKind::ParallelRlc { r, l: ind, c } => {
                writeln!(d, "LD 1 0 {first} {last} {} {} {}", o(r), o(ind), o(c))
            }
            LoadKind::Impedance { r, x } => writeln!(d, "LD 4 0 {first} {last} {} {}", n(r), n(x)),
            LoadKind::Conductivity { sigma } => writeln!(d, "LD 5 0 {first} {last} {}", n(sigma)),
        };
    }

    for e in &job.excitations {
        let _ = writeln!(
            d,
            "EX 0 0 {} 0 {} {}",
            e.segment + 1,
            n(e.voltage.re),
            n(e.voltage.im)
        );
    }

    for t in &job.tlines {
        let _ = writeln!(
            d,
            "TL 0 {} 0 {} {} {} 0 0 0 0",
            t.a + 1,
            t.b + 1,
            // NEC marks a crossed line with a negative Z0.
            n(if t.crossed { -t.z0 } else { t.z0 }),
            n(t.length)
        );
    }

    if !job.outputs.currents {
        // Don't print the current table (and, with patch 0003, the @SFD CUR lines).
        let _ = writeln!(d, "PT -1");
    }

    let exec = |d: &mut String| match job.outputs.far_field {
        Some(ff) => {
            let dth = ff.theta_step.to_degrees();
            let dph = ff.phi_step.to_degrees();
            let theta_max = if ff.upper_hemisphere { 90.0 } else { 180.0 };
            let nth = (theta_max / dth + 1e-9).floor() as usize + 1;
            let nph = ((360.0 / dph) - 1e-9).ceil().max(1.0) as usize;
            let _ = writeln!(d, "RP 0 {nth} {nph} 1000 0 0 {} {}", n(dth), n(dph));
        }
        None => {
            let _ = writeln!(d, "XQ");
        }
    };

    match freqs {
        Frequencies::Linear { start, step, count } => {
            let _ = writeln!(d, "FR 0 {count} 0 0 {} {}", n(start / 1e6), n(step / 1e6));
            exec(&mut d);
        }
        Frequencies::List(list) => {
            for f in list {
                let _ = writeln!(d, "FR 0 1 0 0 {} 0", n(f / 1e6));
                exec(&mut d);
            }
        }
    }
    let _ = writeln!(
        d,
        "{}",
        match end {
            DeckEnd::En => "EN",
            DeckEnd::Nx => "NX",
        }
    );
    debug_assert!(d.lines().all(|l| l.len() <= 132), "deck line too long");
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use sommerfeld_engine::{C64, Excitation, FarFieldRequest, JobLoad, JobWire, OutputRequest};

    fn job() -> SolveJob {
        SolveJob {
            wires: vec![JobWire {
                tag: 1,
                start: [0.0, 0.0, -0.25],
                end: [0.0, 0.0, 0.25],
                segments: 11,
                radius: 1e-3,
            }],
            ground: JobGround::FreeSpace,
            excitations: vec![Excitation {
                id: "p".into(),
                segment: 5,
                voltage: C64::ONE,
            }],
            loads: vec![JobLoad {
                id: "a".into(),
                first: 0,
                last: 10,
                kind: LoadKind::Conductivity { sigma: 5.8e7 },
            }],
            tlines: vec![],
            frequencies: vec![300e6],
            outputs: OutputRequest {
                currents: true,
                far_field: Some(FarFieldRequest {
                    theta_step: 5f64.to_radians(),
                    phi_step: 5f64.to_radians(),
                    upper_hemisphere: false,
                }),
            },
        }
    }

    #[test]
    fn writes_cards() {
        let d = write_deck(
            &job(),
            Frequencies::List(&[300e6]),
            DeckEnd::Nx,
            &["test".into()],
        );
        let lines: Vec<&str> = d.lines().collect();
        assert_eq!(lines[0], "CM test");
        assert_eq!(lines[1], "CE");
        assert!(
            lines[2].starts_with("GW 1 11 0 0 -2.50000000e-1 0 0 2.50000000e-1 1.00000000e-3"),
            "{}",
            lines[2]
        );
        assert_eq!(lines[3], "GE 0");
        assert_eq!(lines[4], "LD 5 0 1 11 5.80000000e7");
        assert_eq!(lines[5], "EX 0 0 6 0 1.00000000e0 0");
        assert_eq!(lines[6], "FR 0 1 0 0 3.00000000e2 0");
        assert_eq!(lines[7], "RP 0 37 72 1000 0 0 5.00000000e0 5.00000000e0");
        assert_eq!(lines[8], "NX");
    }

    #[test]
    fn linear_sweeps_use_one_card() {
        let f: Vec<f64> = (0..27).map(|i| 902e6 + 1e6 * i as f64).collect();
        let fr = linear(&f).unwrap();
        let d = write_deck(&job(), fr, DeckEnd::En, &[]);
        assert!(d.contains("FR 0 27 0 0 9.02000000e2 1.00000000e0\n"), "{d}");
        assert!(d.ends_with("EN\n"));
        assert!(linear(&[1.0, 2.0, 4.0]).is_none());
    }
}
