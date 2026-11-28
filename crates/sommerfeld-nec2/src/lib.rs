// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! The NEC-2 backend: runs the bundled nec2c as a subprocess.
//!
//! nec2c is never linked into Sommerfeld (spec section 4.1). This crate writes a
//! NEC card deck, runs nec2c on it in a private temporary directory and parses
//! the text output. In M0 it holds only what the risk spikes need: locating the
//! binary, running one deck (as a one-off process or on a persistent
//! [`Worker`]), and a minimal parser for the raw port values and
//! the far-field table. The full deck writer, worker pool and golden-tested
//! parser arrive in M2.

#![forbid(unsafe_code)]

pub mod locate;
pub mod parse;
pub mod run;
pub mod worker;

pub use locate::{LocateError, locate_nec2c};
pub use run::{RunError, RunOutput, run_deck};
pub use worker::{Worker, WorkerError};
