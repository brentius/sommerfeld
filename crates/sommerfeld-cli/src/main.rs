// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! The `sommerfeld` command-line tool.
//!
//! It is a thin front end over the same core crates the desktop app uses
//! (spec section 8). Exit codes: 0 means OK, 1 means the design has errors,
//! 2 means a usage or I/O error.

mod goals;
mod report;
mod solve;
mod validate;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use clap::{Parser, Subcommand};
use sommerfeld_model::diag::has_errors;
use sommerfeld_model::{Diagnostic, resolve};

/// Exit code when the design has errors.
pub(crate) const EXIT_ERRORS: u8 = 1;
/// Exit code for usage and I/O errors.
pub(crate) const EXIT_USAGE: u8 = 2;

#[derive(Parser)]
#[command(
    name = "sommerfeld",
    version = sommerfeld_model::VERSION,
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
        /// Also solve the design, check its goals, and run the trust checks
        /// (energy balance, Average Gain Test, convergence).
        #[arg(long)]
        goals: bool,
        /// With --goals: don't read or write the results cache.
        #[arg(long)]
        no_cache: bool,
        /// With --goals: number of nec2c worker processes.
        #[arg(long)]
        workers: Option<usize>,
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
    /// Write the NEC-2 card deck for an analysis (runs with stock nec2c).
    Deck {
        /// The design file (.sfd).
        file: PathBuf,
        /// The analysis to use (default: the first sweep).
        #[arg(long)]
        analysis: Option<String>,
        /// Write to this file instead of stdout.
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Solve an analysis and print impedance, SWR and return loss per port.
    Solve {
        /// The design file (.sfd).
        file: PathBuf,
        /// The analysis to run (default: the first sweep).
        #[arg(long)]
        analysis: Option<String>,
        /// Print the full results as JSON (SI units).
        #[arg(long)]
        json: bool,
        /// Write results into this directory (results.json, or results.csv with --format csv).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Format for --out, or for stdout: json or csv.
        #[arg(long, value_parser = ["json", "csv"])]
        format: Option<String>,
        /// Don't read or write the results cache.
        #[arg(long)]
        no_cache: bool,
        /// Number of nec2c worker processes (default: CPUs, at most 8).
        #[arg(long)]
        workers: Option<usize>,
    },
    /// Export results: Touchstone, CSV, a NEC deck or JSON.
    Export {
        /// The design file (.sfd).
        file: PathBuf,
        /// The analysis to use (default: the first sweep).
        #[arg(long)]
        analysis: Option<String>,
        /// Touchstone S-parameters (.s1p, .s2p, ...).
        #[arg(long)]
        touchstone: Option<PathBuf>,
        /// The sweep table as CSV.
        #[arg(long)]
        csv: Option<PathBuf>,
        /// Segment currents as CSV.
        #[arg(long)]
        currents_csv: Option<PathBuf>,
        /// The raw far field as CSV.
        #[arg(long)]
        far_field_csv: Option<PathBuf>,
        /// The NEC-2 deck.
        #[arg(long)]
        nec: Option<PathBuf>,
        /// The full results as JSON (the same as `solve --json`).
        #[arg(long)]
        json: Option<PathBuf>,
        /// Don't read or write the results cache.
        #[arg(long)]
        no_cache: bool,
        /// Number of nec2c worker processes.
        #[arg(long)]
        workers: Option<usize>,
    },
    /// Convert a NEC-2 deck (.nec, with 4nec2 SY symbols) to a .sfd design.
    Convert {
        /// The NEC deck.
        input: PathBuf,
        /// The .sfd file to write (default: stdout).
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Run the validation suite against reference values, on nec2c and necpp.
    Validate {
        /// Only this case (a file name in the suite, without .sfd).
        #[arg(long)]
        case: Option<String>,
        /// The suite's directory.
        #[arg(long, default_value = "validation")]
        dir: PathBuf,
        /// Print the result as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Open a design (or the app) in the desktop app; a running app takes it over.
    Open {
        /// The design file to open.
        file: Option<PathBuf>,
    },
    /// List the available engines and their versions.
    Engines,
}

fn main() -> ExitCode {
    match Cli::parse().command {
        Commands::Check {
            file,
            json,
            goals,
            no_cache,
            workers,
        } => {
            if goals {
                goals::check_goals(&file, json, no_cache, workers)
            } else {
                run(&file, json, Stage::Check)
            }
        }
        Commands::Resolve { file, json } => run(&file, json, Stage::Resolve),
        Commands::Mesh { file, json } => run(&file, json, Stage::Mesh),
        Commands::Deck {
            file,
            analysis,
            output,
        } => solve::deck(&file, analysis.as_deref(), output.as_deref()),
        Commands::Solve {
            file,
            analysis,
            json,
            out,
            format,
            no_cache,
            workers,
        } => solve::solve(
            &file,
            solve::SolveOptions {
                analysis: analysis.as_deref(),
                json: json || format.as_deref() == Some("json") && out.is_none(),
                out: out.as_deref(),
                csv: format.as_deref() == Some("csv"),
                no_cache,
                workers,
            },
        ),
        Commands::Export {
            file,
            analysis,
            touchstone,
            csv,
            currents_csv,
            far_field_csv,
            nec,
            json,
            no_cache,
            workers,
        } => solve::export(
            &file,
            solve::ExportOptions {
                analysis: analysis.as_deref(),
                touchstone: touchstone.as_deref(),
                csv: csv.as_deref(),
                currents_csv: currents_csv.as_deref(),
                far_field_csv: far_field_csv.as_deref(),
                nec: nec.as_deref(),
                json: json.as_deref(),
                no_cache,
                workers,
            },
        ),
        Commands::Convert { input, output } => convert(&input, output.as_deref()),
        Commands::Validate { case, dir, json } => validate::validate(&dir, case.as_deref(), json),
        Commands::Open { file } => open_app(file.as_deref()),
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

fn convert(input: &Path, output: Option<&Path>) -> ExitCode {
    let bytes = match std::fs::read(input) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("error: can't read {}: {e}", input.display());
            return ExitCode::from(EXIT_USAGE);
        }
    };
    // Decks are often Latin-1 or Windows-1252; comments may hold such bytes.
    let text = String::from_utf8(bytes.clone())
        .unwrap_or_else(|_| bytes.iter().map(|&b| b as char).collect());
    let name = input
        .file_stem()
        .map_or("imported".into(), |s| s.to_string_lossy().into_owned());
    match sommerfeld_io::nec_import::import(&text, &name) {
        Ok(imp) => {
            for w in &imp.warnings {
                eprintln!("warning: {w}");
            }
            // Check what we wrote, so a bad conversion never goes unnoticed.
            let r = resolve(&imp.sfd);
            if let Some(d) = r
                .diagnostics
                .iter()
                .find(|d| d.severity == sommerfeld_model::Severity::Error)
            {
                eprintln!(
                    "error: the converted design doesn't resolve ({}); please report this with the deck",
                    d.message
                );
                return ExitCode::from(EXIT_ERRORS);
            }
            match output {
                Some(p) => match std::fs::write(p, &imp.sfd) {
                    Ok(()) => {
                        eprintln!("wrote {}", p.display());
                        ExitCode::SUCCESS
                    }
                    Err(e) => {
                        eprintln!("error: can't write {}: {e}", p.display());
                        ExitCode::from(EXIT_USAGE)
                    }
                },
                None => {
                    print!("{}", imp.sfd);
                    ExitCode::SUCCESS
                }
            }
        }
        Err(e) => {
            eprintln!("error: {}:{}: {}", input.display(), e.line, e.message);
            ExitCode::from(EXIT_ERRORS)
        }
    }
}

/// The desktop app: `SOMMERFELD_APP`, or the app executable installed next to
/// this CLI (spec section 9.5, item 9).
fn find_app() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("SOMMERFELD_APP").map(PathBuf::from)
        && p.is_file()
    {
        return Some(p);
    }
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let exe = std::env::consts::EXE_SUFFIX;
    ["Sommerfeld", "sommerfeld-app"]
        .iter()
        .map(|n| dir.join(format!("{n}{exe}")))
        // On a case-insensitive file system "Sommerfeld.exe" can be this CLI
        // itself (in a development build); never launch ourselves.
        .find(|p| p.is_file() && !same_file(p, &std::env::current_exe().unwrap_or_default()))
}

fn same_file(a: &Path, b: &Path) -> bool {
    let canon = |p: &Path| {
        std::fs::canonicalize(p)
            .map(|c| c.display().to_string().to_lowercase())
            .ok()
    };
    canon(a).is_some() && canon(a) == canon(b)
}

fn open_app(file: Option<&Path>) -> ExitCode {
    let Some(app) = find_app() else {
        eprintln!("error: the Sommerfeld desktop app was not found next to this command");
        eprintln!("  = help: install the app, or set SOMMERFELD_APP to its executable");
        return ExitCode::from(EXIT_USAGE);
    };
    let mut cmd = Command::new(&app);
    if let Some(f) = file {
        if !f.is_file() {
            eprintln!("error: {} doesn't exist", f.display());
            return ExitCode::from(EXIT_USAGE);
        }
        cmd.arg(std::path::absolute(f).unwrap_or_else(|_| f.to_path_buf()));
    }
    match cmd
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(_) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: can't start {}: {e}", app.display());
            ExitCode::from(EXIT_USAGE)
        }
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
