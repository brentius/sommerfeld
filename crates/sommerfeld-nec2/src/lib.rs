// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! The NEC-2 backend: runs the bundled nec2c as a subprocess.
//!
//! nec2c is never linked into Sommerfeld (spec section 4.1). This crate writes a
//! NEC card deck, runs nec2c on it in a private temporary directory and parses
//! the text output. In M0 it holds only what the risk spikes need: locating the
//! binary, running one deck (as a one-off process or on a persistent
//! [`Worker`]), and a minimal parser for the raw port values and
//! the far-field table. M2 adds the deck writer ([`deck`]), the parser for
//! patch 0003's full-precision output ([`machine`]) and the worker-pool
//! [`Nec2Engine`]. The text-table parser in [`parse`] remains for the M0
//! benchmarks and for cross-checking.

#![forbid(unsafe_code)]

use std::path::Path;
use std::process::Command;

pub mod deck;
mod engine;
pub mod locate;
pub mod machine;
pub mod necpp;
pub mod parse;
pub mod run;
pub mod worker;

pub use engine::Nec2Engine;
pub use necpp::{NecppEngine, locate_necpp};

pub use locate::{LocateError, locate_nec2c};
pub use run::{RunError, RunOutput, run_deck};
pub use worker::{Worker, WorkerError};

fn nec2c_command(bin: &Path) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = Command::new(bin);
        // A GUI parent has no console for nec2c to inherit.
        command.creation_flags(CREATE_NO_WINDOW);
        command
    }
    #[cfg(not(windows))]
    Command::new(bin)
}

/// What NEC-2 (nec2c) can model: thin wires over free space, perfect or real
/// ground, with lumped loads and lossless transmission lines.
pub const CAPABILITIES: sommerfeld_engine::Capabilities = sommerfeld_engine::Capabilities {
    name: "NEC-2",
    surfaces: false,
    dielectrics: false,
    insulated_wires: false,
    buried_wires: false,
    lossy_tlines: false,
};
