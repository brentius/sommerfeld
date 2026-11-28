// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Tests that run the real nec2c binary.
//!
//! They are skipped when nec2c has not been built, unless
//! `SOMMERFELD_REQUIRE_NEC2C` is set (as in CI), in which case they fail.

use std::path::PathBuf;

use sommerfeld_nec2::parse::parse_output;
use sommerfeld_nec2::{Worker, WorkerError, locate_nec2c, run_deck};

fn nec2c() -> Option<PathBuf> {
    match locate_nec2c() {
        Ok(p) => Some(p),
        Err(e) if std::env::var_os("SOMMERFELD_REQUIRE_NEC2C").is_some() => panic!("{e}"),
        Err(_) => {
            eprintln!("skipping: nec2c not built");
            None
        }
    }
}

/// A centre-fed half-wave dipole at 299.792458 MHz (lambda = 1 m).
fn dipole(segs: u32, end: &str) -> String {
    format!(
        "CM dipole\nCE\nGW 1 {segs} 0 0 -0.25 0 0 0.25 0.001\nGE 0\n\
         EX 0 1 {} 0 1 0\nFR 0 1 0 0 299.792458 0\nXQ\n{end}\n",
        segs / 2 + 1
    )
}

#[test]
fn one_off_run_reports_source_current() {
    let Some(bin) = nec2c() else { return };
    let out = run_deck(&bin, &dipole(21, "EN")).unwrap();
    let r = parse_output(&out.text);
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].ports.len(), 1);
    assert_eq!(r[0].ports[0].segment, 11);
    assert_eq!(r[0].ports[0].voltage, (1.0, 0.0));
}

#[test]
fn worker_matches_one_off_run_across_many_jobs() {
    let Some(bin) = nec2c() else { return };
    let fresh = parse_output(&run_deck(&bin, &dipole(41, "EN")).unwrap().text);
    let mut w = Worker::spawn(&bin).unwrap();
    for segs in [41, 11, 41] {
        let r = parse_output(&w.solve(&dipole(segs, "NX")).unwrap());
        assert_eq!(r.len(), 1);
        if segs == 41 {
            // A job after a different structure gives exactly the same
            // numbers as a fresh process: no state leaks between jobs.
            assert_eq!(r[0].ports, fresh[0].ports);
        }
    }
    assert!(w.is_alive());
}

#[test]
fn worker_reports_death_on_bad_input() {
    let Some(bin) = nec2c() else { return };
    let mut w = Worker::spawn(&bin).unwrap();
    // A wire with zero segments makes nec2c abort.
    let bad = "CM bad\nCE\nGW 1 0 0 0 0 0 0 1 0.001\nGE 0\nXQ\nNX\n";
    match w.solve(bad) {
        Err(WorkerError::Died { .. }) => {}
        other => panic!("expected the worker to die, got {other:?}"),
    }
    assert!(!w.is_alive() || w.solve(&dipole(11, "NX")).is_err());
}

#[test]
fn worker_rejects_jobs_it_cannot_frame() {
    let Some(bin) = nec2c() else { return };
    let mut w = Worker::spawn(&bin).unwrap();
    assert!(matches!(
        w.solve("GW 1 11 0 0 0 0 0 1 0.001\nNX\n"),
        Err(WorkerError::BadJob(_))
    ));
    assert!(matches!(
        w.solve(&dipole(11, "EN")),
        Err(WorkerError::BadJob(_))
    ));
}
