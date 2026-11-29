// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Running a job on an engine, through the results cache.

use std::sync::Mutex;

use sommerfeld_cache::{Cache, key};
use sommerfeld_engine::{Engine, EngineError, EngineInfo, FrequencyResult, JobControl, SolveJob};

/// Every frequency's result, in the job's frequency order, with where they came from.
#[derive(Clone, Debug)]
pub struct Solved {
    /// Results in the job's frequency order (incomplete if cancelled).
    pub results: Vec<FrequencyResult>,
    /// The engine.
    pub engine: EngineInfo,
    /// How many came from the cache.
    pub cached: usize,
    /// Whether the solve was cancelled.
    pub cancelled: bool,
}

/// Solve `job` on `engine`. Frequencies already in `cache` are not solved
/// again, and new results are stored in it. Every result, cached or new, is
/// also passed to `ctl` as it becomes available (cached ones first), and
/// cancelling `ctl` stops the engine.
pub fn solve(
    engine: &dyn Engine,
    cache: Option<&Cache>,
    job: &SolveJob,
    ctl: &JobControl<'_>,
) -> Result<Solved, EngineError> {
    let info = engine.info();
    let mut done: Vec<Option<FrequencyResult>> = vec![None; job.frequencies.len()];
    let mut missing = Vec::new();
    for (i, &f) in job.frequencies.iter().enumerate() {
        match cache.and_then(|c| c.get(&key(job, f, &info))) {
            Some(r) => {
                ctl.emit(r.clone());
                done[i] = Some(r);
            }
            None => missing.push(i),
        }
    }
    let cached = job.frequencies.len() - missing.len();
    let mut cancelled = ctl.is_cancelled();
    if !missing.is_empty() && !cancelled {
        let sub = job.at(missing.iter().map(|&i| job.frequencies[i]).collect());
        let fresh: Mutex<Vec<FrequencyResult>> = Mutex::new(Vec::new());
        let inner = JobControl::with_cancel(ctl.cancel_flag(), |r: FrequencyResult| {
            if let Some(c) = cache {
                // A failed cache write only costs a re-solve later.
                let _ = c.put(&key(job, r.frequency, &info), &r);
            }
            ctl.emit(r.clone());
            fresh.lock().expect("lock").push(r);
        });
        let summary = engine.solve(&sub, &inner)?;
        drop(inner);
        cancelled = summary.cancelled;
        for r in fresh.into_inner().expect("lock") {
            if let Some(i) = job.frequencies.iter().position(|&f| f == r.frequency) {
                done[i] = Some(r);
            }
        }
    }
    let results: Vec<FrequencyResult> = done.into_iter().flatten().collect();
    if !cancelled && results.len() != job.frequencies.len() {
        return Err(EngineError::Failed {
            frequency: None,
            message: format!(
                "{} of {} frequencies came back",
                results.len(),
                job.frequencies.len()
            ),
        });
    }
    Ok(Solved {
        results,
        engine: info,
        cached,
        cancelled,
    })
}
