// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! The NEC-2 [`Engine`]: a pool of persistent nec2c workers (spec section 4.1).
//!
//! A job's frequencies are shared out across up to `max_workers` threads, one
//! frequency per nec2c job, so results stream back as each finishes. Workers
//! are kept between solves. A worker that dies (nec2c exits on bad input) is
//! discarded and the solve fails with nec2c's message.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use sha2::{Digest, Sha256};
use sommerfeld_engine::{
    Capabilities, Engine, EngineError, EngineInfo, JobControl, SolveJob, SolveSummary,
};

use crate::deck::{DeckEnd, Frequencies, write_deck};
use crate::worker::{Worker, WorkerError};
use crate::{CAPABILITIES, machine};

/// The NEC-2 engine backed by nec2c.
pub struct Nec2Engine {
    bin: PathBuf,
    info: EngineInfo,
    idle: Mutex<Vec<Worker>>,
    max_workers: usize,
}

impl Nec2Engine {
    /// An engine using the nec2c binary at `bin`.
    pub fn new(bin: &Path) -> Result<Self, EngineError> {
        let bytes =
            std::fs::read(bin).map_err(|e| EngineError::Io(format!("{}: {e}", bin.display())))?;
        let hex: String = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let build = format!("sha256:{hex}");
        let out = Command::new(bin)
            .arg("-v")
            .output()
            .map_err(|e| EngineError::Io(format!("{}: {e}", bin.display())))?;
        let version = String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .unwrap_or("nec2c (unknown version)")
            .trim()
            .to_string();
        if !version.contains("sommerfeld patches") || !version.contains("0003") {
            return Err(EngineError::Io(format!(
                "{} is not a Sommerfeld build of nec2c with patch 0003 (it reports '{version}')",
                bin.display()
            )));
        }
        let max_workers = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(8);
        Ok(Nec2Engine {
            bin: bin.to_path_buf(),
            info: EngineInfo {
                id: "nec2c".into(),
                name: "NEC-2 (nec2c)".into(),
                version,
                build,
            },
            idle: Mutex::new(Vec::new()),
            max_workers,
        })
    }

    /// An engine using the nec2c found by [`crate::locate_nec2c`].
    pub fn locate() -> Result<Self, EngineError> {
        let bin = crate::locate_nec2c().map_err(|e| EngineError::Io(e.to_string()))?;
        Self::new(&bin)
    }

    /// Use at most `n` workers (at least 1).
    pub fn with_max_workers(mut self, n: usize) -> Self {
        self.max_workers = n.max(1);
        self
    }

    /// The nec2c binary in use.
    pub fn binary(&self) -> &Path {
        &self.bin
    }

    fn take_worker(&self) -> Result<Worker, EngineError> {
        if let Some(w) = self.idle.lock().expect("pool lock").pop() {
            return Ok(w);
        }
        Worker::spawn(&self.bin).map_err(|e| EngineError::Io(format!("starting nec2c: {e}")))
    }

    fn give_back(&self, mut w: Worker) {
        if w.is_alive() {
            self.idle.lock().expect("pool lock").push(w);
        }
    }
}

/// The last few lines nec2c printed before dying, which hold its error message.
fn last_words(text: &str) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let tail = &lines[lines.len().saturating_sub(3)..];
    if tail.is_empty() {
        "nec2c exited without output".into()
    } else {
        tail.join(" / ")
    }
}

impl Engine for Nec2Engine {
    fn info(&self) -> EngineInfo {
        self.info.clone()
    }

    fn capabilities(&self) -> Capabilities {
        CAPABILITIES
    }

    fn solve(&self, job: &SolveJob, ctl: &JobControl<'_>) -> Result<SolveSummary, EngineError> {
        if job.excitations.is_empty() {
            return Err(EngineError::Unsupported(
                "a job needs at least one source".into(),
            ));
        }
        if job.wires.is_empty() {
            return Err(EngineError::Unsupported(
                "a job needs at least one wire".into(),
            ));
        }
        let n = job.frequencies.len();
        let next = AtomicUsize::new(0);
        let solved = AtomicUsize::new(0);
        let first_error: Mutex<Option<EngineError>> = Mutex::new(None);
        let threads = self.max_workers.min(n).max(1);

        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| {
                    let mut worker = match self.take_worker() {
                        Ok(w) => w,
                        Err(e) => {
                            first_error.lock().expect("lock").get_or_insert(e);
                            return;
                        }
                    };
                    loop {
                        if ctl.is_cancelled() || first_error.lock().expect("lock").is_some() {
                            break;
                        }
                        let i = next.fetch_add(1, Ordering::SeqCst);
                        if i >= n {
                            break;
                        }
                        let f = job.frequencies[i];
                        let deck = write_deck(
                            job,
                            Frequencies::List(&[f]),
                            DeckEnd::Nx,
                            &["Sommerfeld job".into()],
                        );
                        let fail = |message: String| EngineError::Failed {
                            frequency: Some(f),
                            message,
                        };
                        let result = match worker.solve(&deck) {
                            Ok(text) => machine::parse(&text, job)
                                .map_err(|e| fail(e.to_string()))
                                .and_then(|mut v| {
                                    v.pop()
                                        .ok_or_else(|| fail("nec2c produced no results".into()))
                                }),
                            Err(WorkerError::Died {
                                partial_output,
                                stderr,
                            }) => Err(fail(if stderr.trim().is_empty() {
                                last_words(&partial_output)
                            } else {
                                last_words(&stderr)
                            })),
                            Err(e) => Err(EngineError::Io(e.to_string())),
                        };
                        match result {
                            Ok(mut r) => {
                                // Report exactly the requested frequency, not nec2c's echo of it.
                                r.frequency = f;
                                solved.fetch_add(1, Ordering::SeqCst);
                                ctl.emit(r);
                            }
                            Err(e) => {
                                first_error.lock().expect("lock").get_or_insert(e);
                                break;
                            }
                        }
                    }
                    self.give_back(worker);
                });
            }
        });

        if let Some(e) = first_error.into_inner().expect("lock") {
            return Err(e);
        }
        Ok(SolveSummary {
            engine: self.info.clone(),
            solved: solved.into_inner(),
            cancelled: ctl.is_cancelled(),
        })
    }
}
