// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! A persistent nec2c worker process.
//!
//! Starting a process costs 40-90 ms on a managed Windows laptop (M0
//! measurement), which alone exceeds the live-solve budget. A worker instead
//! keeps one nec2c alive in server mode (`nec2c -s`, Sommerfeld patch 0002):
//! each job is a deck ending in an NX card, written to nec2c's stdin, and
//! nec2c prints a marker line on stdout when the job is finished.
//!
//! nec2c still exits on bad input. A worker whose process has died returns
//! [`WorkerError::Died`] and must be replaced; crash isolation is unchanged.

use std::fmt;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Stdio};

use crate::nec2c_command;

/// The line nec2c prints after each job in server mode.
pub const JOB_END: &str = "<<SOMMERFELD-JOB-END>>";

/// A worker failure.
#[derive(Debug)]
pub enum WorkerError {
    /// The process could not be started or written to.
    Io(io::Error),
    /// nec2c exited before finishing the job (usually rejected input). Its
    /// output up to that point is included.
    Died {
        /// Output written before the process exited.
        partial_output: String,
        /// What nec2c wrote to stderr (its error message).
        stderr: String,
    },
    /// The deck is not a valid server-mode job.
    BadJob(&'static str),
}

impl fmt::Display for WorkerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WorkerError::Io(e) => write!(f, "nec2c worker: {e}"),
            WorkerError::Died { .. } => write!(f, "nec2c worker exited during a job"),
            WorkerError::BadJob(why) => write!(f, "invalid nec2c job: {why}"),
        }
    }
}

impl std::error::Error for WorkerError {}

impl From<io::Error> for WorkerError {
    fn from(e: io::Error) -> Self {
        WorkerError::Io(e)
    }
}

/// One long-lived nec2c process.
pub struct Worker {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    stderr: Option<ChildStderr>,
    dead: bool,
}

impl Worker {
    /// Starts nec2c in server mode.
    pub fn spawn(bin: &Path) -> Result<Worker, WorkerError> {
        let mut child = nec2c_command(bin)
            .arg("-s")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // nec2c writes to stderr only when it gives up, so the pipe can't
            // fill during normal work; it is read after the process has died.
            .stderr(Stdio::piped())
            .spawn()?;
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().expect("piped stdout"));
        let stderr = child.stderr.take();
        Ok(Worker {
            child,
            stdin,
            stdout,
            stderr,
            dead: false,
        })
    }

    /// Runs one job and returns its text output.
    ///
    /// The deck must start with CM/CE comment cards (nec2c rewinds its input
    /// otherwise, which a pipe cannot do) and must end with an NX card.
    pub fn solve(&mut self, deck: &str) -> Result<String, WorkerError> {
        let head = deck.trim_start();
        if !(head.starts_with("CM") || head.starts_with("CE")) {
            return Err(WorkerError::BadJob("a job must start with a CM or CE card"));
        }
        if !deck.trim_end().ends_with("NX") {
            return Err(WorkerError::BadJob("a job must end with an NX card"));
        }
        let stdin = self
            .stdin
            .as_mut()
            .ok_or(WorkerError::BadJob("worker closed"))?;

        // nec2c starts writing output before it has read the whole deck, so
        // write and read concurrently; otherwise a large deck and a large
        // output could fill both pipes and deadlock.
        let mut output = String::new();
        let read_result = std::thread::scope(|s| {
            let writer = s.spawn(move || -> io::Result<()> {
                stdin.write_all(deck.as_bytes())?;
                if !deck.ends_with('\n') {
                    stdin.write_all(b"\n")?;
                }
                stdin.flush()
            });
            let mut line = String::new();
            let read = loop {
                line.clear();
                match self.stdout.read_line(&mut line) {
                    Ok(0) => break Ok(false),
                    Ok(_) if line.trim_end() == JOB_END => break Ok(true),
                    Ok(_) => output.push_str(&line),
                    Err(e) => break Err(e),
                }
            };
            let written = writer.join().expect("writer thread panicked");
            (read, written)
        });
        match read_result {
            (Ok(true), Ok(())) => Ok(output),
            (Ok(false), _) | (_, Err(_)) => {
                self.dead = true;
                self.stdin = None;
                let _ = self.child.kill();
                let _ = self.child.wait();
                let mut stderr = String::new();
                if let Some(mut e) = self.stderr.take() {
                    let _ = e.read_to_string(&mut stderr);
                }
                Err(WorkerError::Died {
                    partial_output: output,
                    stderr,
                })
            }
            (Err(e), _) => {
                self.dead = true;
                Err(WorkerError::Io(e))
            }
        }
    }

    /// Whether the process is still running.
    pub fn is_alive(&mut self) -> bool {
        !self.dead && matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Closing stdin makes nec2c hit end of input and exit; kill it in case
        // it is in the middle of a long job.
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
