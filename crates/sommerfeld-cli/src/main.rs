// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! The `sommerfeld` command-line tool.
//!
//! It is a thin front end over the same core crates the desktop app uses
//! (spec section 8). Exit codes: 0 means OK, 1 means the design has errors,
//! 2 means a usage or I/O error.

mod report;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use clap::{Parser, Subcommand};
use sommerfeld_model::diag::has_errors;
use sommerfeld_model::{Diagnostic, resolve};

/// Exit code when the design has errors.
const EXIT_ERRORS: u8 = 1;
/// Exit code for usage and I/O errors.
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
    /// Check a design: read it, resolve it, segment it and run the model checks.
    Check {
        /// The design file (.sfd).
        file: PathBuf,
        /// Print the result as JSON.
        #[arg(long)]
        json: bool,
        /// Also solve the design and check its goals (arrives in M3).
        #[arg(long)]
        goals: bool,
    },
    /// Show a design with every expression evaluated and transform applied (SI units in JSON).
    Resolve {
        /// The design file (.sfd).
        file: PathBuf,
        /// Print the result as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Show how a design is segmented.
    Mesh {
        /// The design file (.sfd).
        file: PathBuf,
        /// Print the result as JSON, including every segment.
        #[arg(long)]
        json: bool,
    },
    /// List the available engines and their versions.
    Engines,
}

fn main() -> ExitCode {
    match Cli::parse().command {
        Commands::Check { file, json, goals } => {
            if goals {
                eprintln!("error: `check --goals` needs the solver, which arrives in milestone M3");
                return ExitCode::from(EXIT_USAGE);
            }
            run(&file, json, Stage::Check)
        }
        Commands::Resolve { file, json } => run(&file, json, Stage::Resolve),
        Commands::Mesh { file, json } => run(&file, json, Stage::Mesh),
        Commands::Engines => engines(),
    }
}

/// How far down the pipeline a command goes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Resolve,
    Mesh,
    Check,
}

fn run(file: &Path, json: bool, stage: Stage) -> ExitCode {
    let src = match std::fs::read_to_string(file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: can't read {}: {e}", file.display());
            return ExitCode::from(EXIT_USAGE);
        }
    };
    let resolved = resolve(&src);
    let mut diags: Vec<Diagnostic> = resolved.diagnostics;
    let model = resolved.model;
    let mut mesh = None;
    if stage != Stage::Resolve
        && let Some(m) = &model
    {
        let (me, mut d) = sommerfeld_mesh::mesh(m);
        if stage == Stage::Check {
            d.extend(sommerfeld_mesh::check(
                m,
                &me,
                &sommerfeld_nec2::CAPABILITIES,
            ));
        }
        diags.extend(d);
        diags.sort_by_key(|d| d.span.map_or(0, |s| s.start));
        mesh = Some(me);
    }
    let failed = has_errors(&diags);
    let ctx = report::Ctx {
        file,
        src: &src,
        index: sommerfeld_model::LineIndex::new(&src),
    };
    let out = if json {
        let mut v = serde_json::json!({
            "schema": format!("sommerfeld.{}/1", stage_name(stage)),
            "file": file.display().to_string(),
            "ok": !failed,
            "summary": report::summary_json(&diags),
            "diagnostics": diags.iter().map(|d| report::diagnostic_json(&ctx, d)).collect::<Vec<_>>(),
        });
        match stage {
            Stage::Resolve => v["model"] = serde_json::to_value(&model).expect("serializable"),
            Stage::Mesh => v["mesh"] = serde_json::to_value(&mesh).expect("serializable"),
            Stage::Check => {}
        }
        serde_json::to_string_pretty(&v).expect("serializable") + "\n"
    } else {
        let mut s = String::new();
        let mut explained = std::collections::HashSet::new();
        for d in &diags {
            s += &report::diagnostic_text(&ctx, d, &mut explained);
        }
        match (stage, &model, &mesh) {
            (Stage::Resolve, Some(m), _) if !failed => s += &report::model_text(m),
            (Stage::Mesh, Some(m), Some(me)) if !failed => s += &report::mesh_text(m, me),
            _ => {}
        }
        s += &report::summary_text(file, &diags, stage == Stage::Check);
        s
    };
    print!("{out}");
    if failed {
        ExitCode::from(EXIT_ERRORS)
    } else {
        ExitCode::SUCCESS
    }
}

fn stage_name(stage: Stage) -> &'static str {
    match stage {
        Stage::Resolve => "resolve",
        Stage::Mesh => "mesh",
        Stage::Check => "check",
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
