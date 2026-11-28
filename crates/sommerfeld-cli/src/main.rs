// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! The `sommerfeld` command-line tool.
//!
//! It is a thin front end over the same core crates the desktop app uses
//! (spec section 8). In M0 it only reports the engines it can find; the
//! design commands (`check`, `solve`, ...) arrive from M1.

use std::process::{Command, ExitCode};

use clap::{Parser, Subcommand};

/// Exit code for usage and I/O errors (spec section 8).
const EXIT_USAGE: u8 = 2;

#[derive(Parser)]
#[command(
    name = "sommerfeld",
    version,
    about = "Antenna engineering from the command line"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// List the available engines and their versions.
    Engines,
}

fn main() -> ExitCode {
    match Cli::parse().command {
        Commands::Engines => engines(),
    }
}

fn engines() -> ExitCode {
    match sommerfeld_nec2::locate_nec2c() {
        Ok(bin) => {
            let version = Command::new(&bin)
                .arg("-v")
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .unwrap_or_else(|e| format!("(could not run: {e})"));
            println!("nec2   {version}   {}", bin.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(EXIT_USAGE)
        }
    }
}
