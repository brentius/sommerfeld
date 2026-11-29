// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Golden-file tests for the nec2c output parser (spec section 4.1).
//!
//! `tests/golden/<case>.nec` is the deck our writer produces for each case
//! below, and `<case>.out` is nec2c's server-mode output for it. The tests
//! parse the full-precision `@SFD` lines and check them against nec2c's own
//! 5-digit text tables in the same file, so a mistake in patch 0003, in the
//! parser or in the deck writer shows up as a mismatch. They need no nec2c.
//!
//! Regenerate after changing the deck writer or nec2c:
//! `cargo test -p sommerfeld-nec2 --test golden -- --ignored regenerate`

use std::path::PathBuf;

use sommerfeld_engine::{
    C64, Excitation, FarFieldRequest, JobGround, JobLoad, JobTline, JobWire, LoadKind,
    OutputRequest, SolveJob,
};
use sommerfeld_nec2::deck::{DeckEnd, Frequencies, write_deck};
use sommerfeld_nec2::machine;

const F: f64 = 299_792_458.0; // lambda = 1 m

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden")
}

fn dipole(z: f64, tag: u32, x: f64) -> JobWire {
    JobWire {
        tag,
        start: [x, -0.24, z],
        end: [x, 0.24, z],
        segments: 21,
        radius: 1e-3,
    }
}

fn cases() -> Vec<(&'static str, SolveJob)> {
    let ff = |upper| {
        Some(FarFieldRequest {
            theta_step: 30f64.to_radians(),
            phi_step: 45f64.to_radians(),
            upper_hemisphere: upper,
        })
    };
    let src = |id: &str, seg: usize, v: C64| Excitation {
        id: id.into(),
        segment: seg,
        voltage: v,
    };
    vec![
        (
            "dipole-free-space",
            SolveJob {
                wires: vec![dipole(0.0, 1, 0.0)],
                ground: JobGround::FreeSpace,
                excitations: vec![src("feed", 10, C64::ONE)],
                loads: vec![],
                tlines: vec![],
                frequencies: vec![F],
                outputs: OutputRequest {
                    currents: true,
                    far_field: ff(false),
                },
            },
        ),
        (
            "dipole-sommerfeld-ground",
            SolveJob {
                wires: vec![dipole(0.25, 1, 0.0)],
                ground: JobGround::Real {
                    sommerfeld: true,
                    eps_r: 13.0,
                    sigma: 0.005,
                },
                excitations: vec![src("feed", 10, C64::ONE)],
                loads: vec![],
                tlines: vec![],
                frequencies: vec![F],
                outputs: OutputRequest {
                    currents: true,
                    far_field: ff(true),
                },
            },
        ),
        (
            "two-port-loads-tline",
            SolveJob {
                wires: vec![dipole(0.0, 1, 0.0), dipole(0.0, 2, 0.1)],
                ground: JobGround::FreeSpace,
                excitations: vec![
                    src("a", 10, C64::ONE),
                    src("b", 31, C64::from_polar(1.0, 1.0)),
                ],
                loads: vec![
                    JobLoad {
                        id: "copper".into(),
                        first: 0,
                        last: 41,
                        kind: LoadKind::Conductivity { sigma: 5.8e7 },
                    },
                    JobLoad {
                        id: "trap".into(),
                        first: 3,
                        last: 3,
                        kind: LoadKind::SeriesRlc {
                            r: Some(10.0),
                            l: Some(1e-8),
                            c: None,
                        },
                    },
                ],
                tlines: vec![JobTline {
                    id: "line".into(),
                    a: 10,
                    b: 31,
                    z0: 75.0,
                    length: 0.3,
                    crossed: false,
                }],
                frequencies: vec![F],
                outputs: OutputRequest {
                    currents: true,
                    far_field: None,
                },
            },
        ),
    ]
}

fn deck(job: &SolveJob) -> String {
    write_deck(
        job,
        Frequencies::List(&job.frequencies),
        DeckEnd::Nx,
        &["Sommerfeld golden test".into()],
    )
}

#[test]
#[ignore = "regenerates the golden files; needs nec2c"]
fn regenerate() {
    let bin = sommerfeld_nec2::locate_nec2c().expect("nec2c");
    let mut w = sommerfeld_nec2::Worker::spawn(&bin).unwrap();
    for (name, job) in cases() {
        let d = deck(&job);
        let out = w.solve(&d).unwrap();
        // Drop the solve timings, which change from run to run.
        let out: String = out
            .lines()
            .filter(|l| !l.contains("TIME") && !l.contains("RUN TIME"))
            .map(|l| format!("{}\n", l.trim_end()))
            .collect();
        std::fs::write(dir().join(format!("{name}.nec")), &d).unwrap();
        std::fs::write(dir().join(format!("{name}.out")), out).unwrap();
    }
}

fn load(name: &str) -> (String, String) {
    let read = |ext: &str| {
        std::fs::read_to_string(dir().join(format!("{name}.{ext}")))
            .unwrap_or_else(|e| panic!("{name}.{ext}: {e}; run the regenerate test"))
    };
    (read("nec"), read("out"))
}

fn rows_after(text: &str, header: &str, skip: usize, min_fields: usize) -> Vec<Vec<f64>> {
    let mut lines = text
        .lines()
        .skip_while(|l| !l.contains(header))
        .skip(1 + skip);
    let mut rows = Vec::new();
    for l in lines.by_ref() {
        if l.trim().starts_with("@SFD") {
            continue;
        }
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() < min_fields {
            break;
        }
        rows.push(f.iter().filter_map(|x| x.parse().ok()).collect());
    }
    rows
}

/// `a` matches a 5-significant-digit printout `b`.
fn close(a: f64, b: f64, scale: f64) -> bool {
    (a - b).abs() <= 6e-5 * a.abs().max(b.abs()) + 1e-12 * scale
}

#[test]
fn decks_are_what_the_writer_produces() {
    for (name, job) in cases() {
        let (d, _) = load(name);
        assert_eq!(
            d.replace("\r\n", "\n"),
            deck(&job),
            "{name}: deck writer output changed; regenerate the golden files"
        );
    }
}

#[test]
fn machine_values_match_the_text_tables() {
    for (name, job) in cases() {
        let (_, out) = load(name);
        let r = machine::parse(&out, &job).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(r.len(), 1, "{name}");
        let r = &r[0];
        assert!((r.frequency - F).abs() < 1e-3, "{name}");

        // Ports: TAG SEG V_re V_im I_re I_im ...
        let ports = rows_after(&out, "ANTENNA INPUT PARAMETERS", 2, 11);
        assert_eq!(ports.len(), job.excitations.len(), "{name}");
        for row in &ports {
            let seg = row[1] as usize;
            let e = job
                .excitations
                .iter()
                .find(|e| e.segment + 1 == seg)
                .unwrap();
            let p = r.ports.iter().find(|p| p.id == e.id).unwrap();
            let scale = p.current.abs();
            for (a, b) in [
                (p.voltage.re, row[2]),
                (p.voltage.im, row[3]),
                (p.current.re, row[4]),
                (p.current.im, row[5]),
            ] {
                assert!(
                    close(a, b, scale.max(1.0)),
                    "{name} port {}: {a} vs {b}",
                    e.id
                );
            }
        }

        // Currents: SEG TAG X Y Z LENGTH REAL IMAG MAGN PHASE
        let cur = r.currents.as_ref().unwrap();
        assert_eq!(cur.len(), job.segment_count(), "{name}");
        let rows = rows_after(&out, "CURRENTS AND LOCATION", 4, 10);
        assert_eq!(rows.len(), cur.len(), "{name}");
        let scale = cur.iter().map(|c| c.abs()).fold(0.0, f64::max);
        for (c, row) in cur.iter().zip(&rows) {
            assert!(
                close(c.re, row[6], scale) && close(c.im, row[7], scale),
                "{name}: {c:?} vs {row:?}"
            );
        }

        // Power budget.
        let input: f64 = out
            .lines()
            .find_map(|l| l.trim().strip_prefix("INPUT POWER   ="))
            .and_then(|v| v.split_whitespace().next()?.parse().ok())
            .unwrap();
        assert!(
            close(r.power.input, input, 1.0),
            "{name}: {} vs {input}",
            r.power.input
        );

        // Far field: magnitudes against the text table's E(THETA) and E(PHI).
        if let (Some(ff), Some(req)) = (&r.far_field, job.outputs.far_field) {
            let nth = if req.upper_hemisphere { 4 } else { 7 }; // 30-degree steps
            assert_eq!(ff.len(), nth * 8, "{name}");
            let rows = rows_after(&out, "RADIATION PATTERNS", 4, 10);
            assert_eq!(rows.len(), ff.len(), "{name}");
            let scale = ff
                .iter()
                .map(|p| p.e_theta.abs().max(p.e_phi.abs()))
                .fold(0.0, f64::max);
            for (p, row) in ff.iter().zip(&rows) {
                let n = row.len();
                assert!(
                    (p.theta.to_degrees() - row[0]).abs() < 1e-9
                        && (p.phi.to_degrees() - row[1]).abs() < 1e-9
                );
                assert!(
                    close(p.e_theta.abs(), row[n - 4], scale),
                    "{name}: {p:?} vs {row:?}"
                );
                assert!(
                    close(p.e_phi.abs(), row[n - 2], scale),
                    "{name}: {p:?} vs {row:?}"
                );
            }
        } else {
            assert!(r.far_field.is_none());
        }
    }
}

#[test]
fn parser_rejects_inconsistent_output() {
    let (_, job) = cases().remove(0);
    let (_, out) = load("dipole-free-space");
    // Drop one segment current.
    let mut dropped = false;
    let cut: String = out
        .lines()
        .filter(|l| {
            if !dropped && l.starts_with("@SFD CUR 5 ") {
                dropped = true;
                return false;
            }
            true
        })
        .map(|l| format!("{l}\n"))
        .collect();
    assert!(machine::parse(&cut, &job).is_err());
}

#[test]
fn the_text_parser_ignores_machine_lines() {
    let (_, out) = load("dipole-free-space");
    let r = sommerfeld_nec2::parse::parse_output(&out);
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].ports.len(), 1);
    assert_eq!(r[0].far_field.len(), 7 * 8);
}
