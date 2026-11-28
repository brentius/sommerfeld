// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Running one deck through nec2c.

use std::fmt;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// File names used inside the private working directory. nec2c rejects file
/// names longer than 75 characters, so it always gets these short relative
/// names and runs with the working directory set.
const DECK: &str = "in.nec";
const OUTPUT: &str = "out.txt";

/// The result of one nec2c run.
#[derive(Debug, Clone)]
pub struct RunOutput {
    /// nec2c's complete text output.
    pub text: String,
    /// Anything nec2c wrote to stderr.
    pub stderr: String,
    /// Wall time from spawning the process until it exited.
    pub process_time: Duration,
}

/// Running nec2c failed.
#[derive(Debug)]
pub enum RunError {
    /// The temporary directory or files could not be written or read.
    Io(io::Error),
    /// nec2c exited with a non-zero status.
    Failed {
        /// The exit code, if there was one.
        code: Option<i32>,
        /// nec2c's stderr.
        stderr: String,
    },
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunError::Io(e) => write!(f, "running nec2c: {e}"),
            RunError::Failed { code, stderr } => {
                write!(f, "nec2c failed (exit code {code:?}): {}", stderr.trim())
            }
        }
    }
}

impl std::error::Error for RunError {}

impl From<io::Error> for RunError {
    fn from(e: io::Error) -> Self {
        RunError::Io(e)
    }
}

/// Runs `deck` through the nec2c at `bin` in a fresh temporary directory and
/// returns its output. The directory is removed afterwards.
pub fn run_deck(bin: &Path, deck: &str) -> Result<RunOutput, RunError> {
    let dir = tempfile::Builder::new().prefix("sfnec").tempdir()?;
    std::fs::write(dir.path().join(DECK), deck)?;

    let start = Instant::now();
    let out = Command::new(bin)
        .args(["-i", DECK, "-o", OUTPUT])
        .current_dir(dir.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()?;
    let process_time = start.elapsed();

    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    if !out.status.success() {
        return Err(RunError::Failed {
            code: out.status.code(),
            stderr,
        });
    }
    let bytes = std::fs::read(dir.path().join(OUTPUT))?;
    Ok(RunOutput {
        text: String::from_utf8_lossy(&bytes).into_owned(),
        stderr,
        process_time,
    })
}
