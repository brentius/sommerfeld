// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Tests of the worker-pool engine against the real nec2c. Skipped when nec2c
//! isn't built, unless `SOMMERFELD_REQUIRE_NEC2C` is set (as in CI).

use std::sync::Mutex;

use sommerfeld_engine::{
    C64, Engine, EngineError, Excitation, FrequencyResult, JobControl, JobGround, JobWire,
    OutputRequest, SolveJob,
};
use sommerfeld_nec2::Nec2Engine;

fn engine() -> Option<Nec2Engine> {
    match Nec2Engine::locate() {
        Ok(e) => Some(e),
        Err(e) if std::env::var_os("SOMMERFELD_REQUIRE_NEC2C").is_some() => panic!("{e}"),
        Err(e) => {
            eprintln!("skipping: {e}");
            None
        }
    }
}

/// A half-wave dipole for 299.79 MHz, 21 segments, radius 1 mm.
fn dipole(freqs: Vec<f64>, ground: JobGround) -> SolveJob {
    let z = if ground == JobGround::FreeSpace {
        0.0
    } else {
        0.25
    };
    SolveJob {
        wires: vec![JobWire {
            tag: 1,
            start: [0.0, -0.25, z],
            end: [0.0, 0.25, z],
            segments: 21,
            radius: 1e-3,
        }],
        ground,
        excitations: vec![Excitation {
            id: "feed".into(),
            segment: 10,
            voltage: C64::ONE,
        }],
        loads: vec![],
        tlines: vec![],
        frequencies: freqs,
        outputs: OutputRequest {
            currents: true,
            far_field: None,
        },
    }
}

fn run(e: &Nec2Engine, job: &SolveJob) -> Result<Vec<FrequencyResult>, EngineError> {
    let got = Mutex::new(Vec::new());
    let ctl = JobControl::new(|r| got.lock().unwrap().push(r));
    e.solve(job, &ctl)?;
    drop(ctl);
    let mut v = got.into_inner().unwrap();
    v.sort_by(|a, b| a.frequency.total_cmp(&b.frequency));
    Ok(v)
}

#[test]
fn solves_a_dipole() {
    let Some(e) = engine() else { return };
    let r = run(&e, &dipole(vec![299_792_458.0], JobGround::FreeSpace)).unwrap();
    assert_eq!(r.len(), 1);
    let p = &r[0].ports[0];
    let z = p.voltage / p.current;
    // Calculated, not validated: a 0.5 lambda dipole of radius 1e-3 lambda,
    // 21 segments (M0 found 87.7 + j49.3 ohm). Loose bounds catch gross errors.
    assert!(
        (80.0..95.0).contains(&z.re) && (40.0..60.0).contains(&z.im),
        "{z:?}"
    );
    assert_eq!(r[0].currents.as_ref().unwrap().len(), 21);
    assert!(r[0].power.input > 0.0);
    assert!(e.info().version.contains("0003"));
}

#[test]
fn a_pool_gives_exactly_the_single_worker_results() {
    let Some(e) = engine() else { return };
    let freqs: Vec<f64> = (0..12).map(|i| 250e6 + 10e6 * i as f64).collect();
    let job = dipole(freqs, JobGround::FreeSpace);
    let pooled = run(&e.with_max_workers(4), &job).unwrap();
    let single = run(&engine().unwrap().with_max_workers(1), &job).unwrap();
    assert_eq!(pooled.len(), 12);
    assert_eq!(pooled, single);
}

#[test]
fn no_state_leaks_between_jobs_on_a_worker() {
    let Some(e) = engine() else { return };
    let e = e.with_max_workers(1);
    let free = dipole(vec![299_792_458.0], JobGround::FreeSpace);
    let fresh = run(&engine().unwrap().with_max_workers(1), &free).unwrap();
    // Sommerfeld ground, then free space again, on the same worker.
    let ground = JobGround::Real {
        sommerfeld: true,
        eps_r: 13.0,
        sigma: 0.005,
    };
    let over_ground = run(&e, &dipole(vec![299_792_458.0], ground)).unwrap();
    assert_ne!(over_ground[0].ports, fresh[0].ports);
    assert_eq!(run(&e, &free).unwrap(), fresh);
}

#[test]
fn a_bad_job_fails_cleanly_and_the_engine_recovers() {
    let Some(e) = engine() else { return };
    let mut bad = dipole(vec![299_792_458.0], JobGround::FreeSpace);
    bad.wires[0].segments = 0; // nec2c rejects a wire with no segments
    let err = run(&e, &bad).unwrap_err();
    match &err {
        EngineError::Failed { message, .. } => assert!(
            message.contains("nec2c") || message.to_lowercase().contains("error"),
            "{message}"
        ),
        e => panic!("{e:?}"),
    }
    let ok = run(&e, &dipole(vec![299_792_458.0], JobGround::FreeSpace)).unwrap();
    assert_eq!(ok.len(), 1);
}

#[test]
fn cancel_stops_early() {
    let Some(e) = engine() else { return };
    let e = e.with_max_workers(1);
    let freqs: Vec<f64> = (0..50).map(|i| 200e6 + 1e6 * i as f64).collect();
    let n = Mutex::new(0);
    let ctl = JobControl::new(|_| *n.lock().unwrap() += 1);
    let ctl_ref = &ctl;
    let job = dipole(freqs, JobGround::FreeSpace);
    let s = std::thread::scope(|s| {
        let h = s.spawn(|| e.solve(&job, ctl_ref));
        while *n.lock().unwrap() < 2 {
            std::thread::yield_now();
        }
        ctl_ref.cancel();
        h.join().unwrap()
    })
    .unwrap();
    assert!(s.cancelled);
    assert!(s.solved < 50, "{}", s.solved);
}
