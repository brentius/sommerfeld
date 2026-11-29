// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! `sommerfeld deck`, `solve` and `export`.
//!
//! All three first run the full check (resolve, mesh, model checks) and refuse
//! to go on if it finds errors. Data goes to stdout or files; diagnostics and
//! progress go to stderr, so output can be piped.

use std::collections::HashSet;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;
use std::time::Instant;

use serde_json::{Value, json};
use sommerfeld_analysis::job::{Plan, build, pick_analysis};
use sommerfeld_analysis::metrics;
use sommerfeld_analysis::run::{Solved, solve as run_solve};
use sommerfeld_analysis::sparams;
use sommerfeld_cache::Cache;
use sommerfeld_engine::{Engine, JobControl};
use sommerfeld_mesh::Mesh;
use sommerfeld_model::diag::has_errors;
use sommerfeld_model::units::{self, Dim, Quantity, fmt_sig};
use sommerfeld_model::{Diagnostic, LineIndex, Model, Severity, resolve};
use sommerfeld_nec2::Nec2Engine;
use sommerfeld_nec2::deck::{DeckEnd, Frequencies, linear, write_deck};

use crate::report;
use crate::{EXIT_ERRORS, EXIT_USAGE};

/// A design that passed its checks, with the job for one analysis.
pub struct Prepared {
    pub file: PathBuf,
    pub src: String,
    pub model: Model,
    pub mesh: Mesh,
    pub diagnostics: Vec<Diagnostic>,
    pub plan: Plan,
}

fn ctx<'a>(file: &'a Path, src: &'a str) -> report::Ctx<'a> {
    report::Ctx {
        file,
        src,
        index: LineIndex::new(src),
    }
}

fn print_diags(file: &Path, src: &str, diags: &[Diagnostic], min: Severity) {
    let c = ctx(file, src);
    let mut explained = HashSet::new();
    for d in diags.iter().filter(|d| d.severity <= min) {
        eprint!("{}", report::diagnostic_text(&c, d, &mut explained));
    }
}

/// Read, check and plan. On failure the diagnostics are printed and the exit code returned.
pub fn prepare(file: &Path, analysis: Option<&str>, json: bool) -> Result<Prepared, ExitCode> {
    let src = std::fs::read_to_string(file).map_err(|e| {
        eprintln!("error: can't read {}: {e}", file.display());
        ExitCode::from(EXIT_USAGE)
    })?;
    let resolved = resolve(&src);
    let mut diags = resolved.diagnostics;
    let fail = |diags: &[Diagnostic]| {
        if json {
            let c = ctx(file, &src);
            let v = json!({
                "schema": "sommerfeld.solve/1",
                "file": file.display().to_string(),
                "ok": false,
                "summary": report::summary_json(diags),
                "diagnostics": diags.iter().map(|d| report::diagnostic_json(&c, d)).collect::<Vec<_>>(),
            });
            println!("{}", serde_json::to_string_pretty(&v).expect("json"));
        } else {
            print_diags(file, &src, diags, Severity::Info);
            eprint!("{}", report::summary_text(file, diags, true));
        }
        ExitCode::from(EXIT_ERRORS)
    };
    let Some(model) = resolved.model else {
        return Err(fail(&diags));
    };
    let (mesh, d) = sommerfeld_mesh::mesh(&model);
    diags.extend(d);
    diags.extend(sommerfeld_mesh::check(
        &model,
        &mesh,
        &sommerfeld_nec2::CAPABILITIES,
    ));
    diags.sort_by_key(|d| d.span.map_or(0, |s| s.start));
    if has_errors(&diags) {
        return Err(fail(&diags));
    }
    let plan = match pick_analysis(&model, analysis)
        .map_err(|d| vec![d])
        .and_then(|a| build(&model, &mesh, a))
    {
        Ok(p) => p,
        Err(mut errs) => {
            diags.append(&mut errs);
            return Err(fail(&diags));
        }
    };
    if !json {
        // Show warnings, but keep stdout for the data.
        print_diags(file, &src, &diags, Severity::Warning);
    }
    Ok(Prepared {
        file: file.to_path_buf(),
        src,
        model,
        mesh,
        diagnostics: diags,
        plan,
    })
}

fn engine(workers: Option<usize>) -> Result<Nec2Engine, ExitCode> {
    let e = Nec2Engine::locate().map_err(|e| {
        eprintln!("error: {e}");
        eprintln!("  = help: build the engine with `make -C third_party/nec2c -f sommerfeld.mk`, or set SOMMERFELD_NEC2C");
        ExitCode::from(EXIT_USAGE)
    })?;
    Ok(match workers {
        Some(n) => e.with_max_workers(n),
        None => e,
    })
}

fn open_cache(p: &Prepared, no_cache: bool) -> Option<Cache> {
    if no_cache {
        return None;
    }
    match Cache::for_design(&p.file) {
        Ok(c) => Some(c),
        Err(e) => {
            eprintln!("warning: results cache unavailable ({e}); solving everything");
            None
        }
    }
}

/// Solve a job with a progress line on stderr when it is a terminal.
fn solve_with_progress(
    engine: &dyn Engine,
    cache: Option<&Cache>,
    job: &sommerfeld_engine::SolveJob,
    label: &str,
) -> Result<Solved, ExitCode> {
    let total = job.frequencies.len();
    let tty = std::io::stderr().is_terminal();
    let done = Mutex::new(0usize);
    let ctl = JobControl::new(|_| {
        let mut n = done.lock().expect("lock");
        *n += 1;
        if tty {
            eprint!("\r{label}: {}/{total} frequencies", *n);
        }
    });
    let r = run_solve(engine, cache, job, &ctl);
    if tty {
        eprint!("\r{}\r", " ".repeat(label.len() + 30));
    }
    r.map_err(|e| {
        eprintln!("error: {e}");
        ExitCode::from(EXIT_ERRORS)
    })
}

fn comments(p: &Prepared, engine: Option<&sommerfeld_engine::EngineInfo>) -> Vec<String> {
    let mut c = vec![
        format!("Generated by Sommerfeld {}", env!("CARGO_PKG_VERSION")),
        format!(
            "Design: {} ({})",
            p.model.design.name.as_deref().unwrap_or("unnamed"),
            p.file
                .file_name()
                .map_or(String::new(), |n| n.to_string_lossy().into_owned())
        ),
        format!("Analysis: {}", p.plan.analysis),
    ];
    if let Some(e) = engine {
        c.push(format!("Engine: {} [{}]", e.version, e.build));
    }
    c.push(format!("Job: {}", sommerfeld_cache::job_hash(&p.plan.job)));
    c
}

// ------------------------------------------------------------------ deck

/// `sommerfeld deck`.
pub fn deck(file: &Path, analysis: Option<&str>, out: Option<&Path>) -> ExitCode {
    let p = match prepare(file, analysis, false) {
        Ok(p) => p,
        Err(code) => return code,
    };
    let mut cm = comments(&p, None);
    // Map NEC tags back to element ids.
    for (i, em) in p.mesh.elements.iter().enumerate() {
        cm.push(format!("tag {} = {}", i + 1, em.id));
    }
    let freqs = &p.plan.job.frequencies;
    let fr = linear(freqs).unwrap_or(Frequencies::List(freqs));
    let text = write_deck(&p.plan.job, fr, DeckEnd::En, &cm);
    write_out(out, &text)
}

fn write_out(out: Option<&Path>, text: &str) -> ExitCode {
    match out {
        Some(path) => match std::fs::write(path, text) {
            Ok(()) => {
                eprintln!("wrote {}", path.display());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: can't write {}: {e}", path.display());
                ExitCode::from(EXIT_USAGE)
            }
        },
        None => {
            print!("{text}");
            ExitCode::SUCCESS
        }
    }
}

// ------------------------------------------------------------------ solve

/// Output options for `solve`.
pub struct SolveOptions<'a> {
    pub analysis: Option<&'a str>,
    pub json: bool,
    pub out: Option<&'a Path>,
    pub csv: bool,
    pub no_cache: bool,
    pub workers: Option<usize>,
}

fn c(v: sommerfeld_engine::C64) -> Value {
    json!([v.re, v.im])
}

/// The `sommerfeld.solve/1` JSON document.
pub fn solve_json(p: &Prepared, s: &Solved, elapsed: f64) -> Value {
    let rc = ctx(&p.file, &p.src);
    let freqs: Vec<Value> = s
        .results
        .iter()
        .map(|r| {
            let ports: Vec<Value> = p
                .plan
                .job
                .excitations
                .iter()
                .zip(&p.plan.z0)
                .filter_map(|(e, &z0)| {
                    let port = r.ports.iter().find(|x| x.id == e.id)?;
                    let m = metrics::port(port, z0);
                    Some(json!({
                        "id": e.id,
                        "voltage": c(port.voltage),
                        "current": c(port.current),
                        "z": c(m.z),
                        "z0": z0,
                        "gamma": c(m.gamma),
                        "swr": if m.swr.is_finite() { json!(m.swr) } else { Value::Null },
                        "return_loss_db": m.return_loss_db,
                    }))
                })
                .collect();
            let mut v = json!({
                "frequency": r.frequency,
                "ports": ports,
                "power": r.power,
            });
            if let Some(cur) = &r.currents {
                v["currents"] = json!(cur.iter().map(|x| c(*x)).collect::<Vec<_>>());
            }
            if let Some(ff) = &r.far_field {
                v["far_field"] = json!(
                    ff.iter()
                        .map(|q| json!({"theta": q.theta, "phi": q.phi, "e_theta": c(q.e_theta), "e_phi": c(q.e_phi)}))
                        .collect::<Vec<_>>()
                );
            }
            v
        })
        .collect();
    json!({
        "schema": "sommerfeld.solve/1",
        "file": p.file.display().to_string(),
        "ok": true,
        "summary": report::summary_json(&p.diagnostics),
        "diagnostics": p.diagnostics.iter().map(|d| report::diagnostic_json(&rc, d)).collect::<Vec<_>>(),
        "provenance": {
            "sommerfeld": env!("CARGO_PKG_VERSION"),
            "engine": s.engine,
            "job_hash": sommerfeld_cache::job_hash(&p.plan.job),
        },
        "analysis": p.plan.analysis,
        "segments": p.mesh.segments.len(),
        "solved": s.results.len() - s.cached,
        "cached": s.cached,
        "elapsed_s": elapsed,
        "frequencies": freqs,
    })
}

/// The text table for `solve`.
fn solve_text(p: &Prepared, s: &Solved, elapsed: f64, workers: usize) -> String {
    use std::fmt::Write;
    let unit = units::length_unit(p.model.design.units).expect("unit");
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{}: analysis '{}', {} frequencies, {} segments",
        p.file.display(),
        p.plan.analysis,
        p.plan.job.frequencies.len(),
        p.mesh.segments.len()
    );
    let _ = writeln!(
        out,
        "engine {} ({} worker{}): {} solved, {} from cache, {:.2} s",
        s.engine.version,
        workers,
        if workers == 1 { "" } else { "s" },
        s.results.len() - s.cached,
        s.cached,
        elapsed
    );
    out.push('\n');
    let mut header = format!("{:>14}", "frequency");
    for e in &p.plan.job.excitations {
        let _ = write!(
            header,
            "  {:>24}  {:>7}  {:>8}",
            format!("{} Z (ohm)", e.id),
            "SWR",
            "RL (dB)"
        );
    }
    let _ = writeln!(out, "{header}");
    for r in &s.results {
        let mut line = format!(
            "{:>14}",
            units::display(Quantity::new(r.frequency, Dim::FREQUENCY), unit)
        );
        for (e, &z0) in p.plan.job.excitations.iter().zip(&p.plan.z0) {
            match r.ports.iter().find(|x| x.id == e.id) {
                Some(port) => {
                    let m = metrics::port(port, z0);
                    let sign = if m.z.im < 0.0 { '-' } else { '+' };
                    let z = format!(
                        "{} {sign} j{}",
                        fmt_sig(m.z.re, 5),
                        fmt_sig(m.z.im.abs(), 5)
                    );
                    let swr = if m.swr.is_finite() && m.swr < 1e4 {
                        fmt_sig(m.swr, 4)
                    } else {
                        "inf".into()
                    };
                    let _ = write!(
                        line,
                        "  {z:>24}  {swr:>7}  {:>8}",
                        fmt_sig(m.return_loss_db, 4)
                    );
                }
                None => line += "  (no result)",
            }
        }
        let _ = writeln!(out, "{line}");
    }
    out
}

/// `sommerfeld solve`.
pub fn solve(file: &Path, o: SolveOptions<'_>) -> ExitCode {
    let p = match prepare(file, o.analysis, o.json) {
        Ok(p) => p,
        Err(code) => return code,
    };
    let engine = match engine(o.workers) {
        Ok(e) => e,
        Err(code) => return code,
    };
    let cache = open_cache(&p, o.no_cache);
    let t = Instant::now();
    let solved = match solve_with_progress(&engine, cache.as_ref(), &p.plan.job, "solving") {
        Ok(s) => s,
        Err(code) => return code,
    };
    let elapsed = t.elapsed().as_secs_f64();
    let workers = o.workers.unwrap_or_else(|| {
        std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(8)
    });

    if let Some(dir) = o.out {
        if let Err(e) = std::fs::create_dir_all(dir) {
            eprintln!("error: can't create {}: {e}", dir.display());
            return ExitCode::from(EXIT_USAGE);
        }
        let (name, text) = if o.csv {
            (
                "results.csv",
                sommerfeld_io::csv::sweep(&p.plan.job, &p.plan.z0, &solved.results),
            )
        } else {
            (
                "results.json",
                serde_json::to_string_pretty(&solve_json(&p, &solved, elapsed)).expect("json")
                    + "\n",
            )
        };
        let code = write_out(Some(&dir.join(name)), &text);
        if code != ExitCode::SUCCESS {
            return code;
        }
    }
    if o.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&solve_json(&p, &solved, elapsed)).expect("json")
        );
    } else if o.csv && o.out.is_none() {
        print!(
            "{}",
            sommerfeld_io::csv::sweep(&p.plan.job, &p.plan.z0, &solved.results)
        );
    } else {
        print!("{}", solve_text(&p, &solved, elapsed, workers));
    }
    ExitCode::SUCCESS
}

// ------------------------------------------------------------------ export

/// What `export` writes.
pub struct ExportOptions<'a> {
    pub analysis: Option<&'a str>,
    pub touchstone: Option<&'a Path>,
    pub csv: Option<&'a Path>,
    pub currents_csv: Option<&'a Path>,
    pub far_field_csv: Option<&'a Path>,
    pub nec: Option<&'a Path>,
    pub json: Option<&'a Path>,
    pub no_cache: bool,
    pub workers: Option<usize>,
}

/// `sommerfeld export`.
pub fn export(file: &Path, o: ExportOptions<'_>) -> ExitCode {
    let any = [
        o.touchstone,
        o.csv,
        o.currents_csv,
        o.far_field_csv,
        o.nec,
        o.json,
    ]
    .iter()
    .any(Option::is_some);
    if !any {
        eprintln!(
            "error: say what to export: --touchstone, --csv, --currents-csv, --far-field-csv, --nec or --json"
        );
        return ExitCode::from(EXIT_USAGE);
    }
    let mut p = match prepare(file, o.analysis, false) {
        Ok(p) => p,
        Err(code) => return code,
    };
    if let Some(path) = o.nec {
        let mut cm = comments(&p, None);
        for (i, em) in p.mesh.elements.iter().enumerate() {
            cm.push(format!("tag {} = {}", i + 1, em.id));
        }
        let freqs = p.plan.job.frequencies.clone();
        let fr = linear(&freqs).unwrap_or(Frequencies::List(&freqs));
        let code = write_out(Some(path), &write_deck(&p.plan.job, fr, DeckEnd::En, &cm));
        if code != ExitCode::SUCCESS {
            return code;
        }
    }
    let needs_solve = o.csv.is_some()
        || o.currents_csv.is_some()
        || o.far_field_csv.is_some()
        || o.json.is_some();
    if !needs_solve && o.touchstone.is_none() {
        return ExitCode::SUCCESS;
    }
    let engine = match engine(o.workers) {
        Ok(e) => e,
        Err(code) => return code,
    };
    let cache = open_cache(&p, o.no_cache);

    if needs_solve {
        // Currents and the far field are only in the results if requested.
        if o.currents_csv.is_some() {
            p.plan.job.outputs.currents = true;
        }
        if o.far_field_csv.is_some() && p.plan.job.outputs.far_field.is_none() {
            p.plan.job.outputs.far_field = Some(sommerfeld_engine::FarFieldRequest {
                theta_step: 5f64.to_radians(),
                phi_step: 5f64.to_radians(),
                upper_hemisphere: p.plan.job.ground != sommerfeld_engine::JobGround::FreeSpace,
            });
        }
        let t = Instant::now();
        let s = match solve_with_progress(&engine, cache.as_ref(), &p.plan.job, "solving") {
            Ok(s) => s,
            Err(code) => return code,
        };
        let elapsed = t.elapsed().as_secs_f64();
        let files: [(Option<&Path>, &dyn Fn() -> String); 4] = [
            (o.csv, &|| {
                sommerfeld_io::csv::sweep(&p.plan.job, &p.plan.z0, &s.results)
            }),
            (o.currents_csv, &|| {
                sommerfeld_io::csv::currents(&p.mesh, &s.results)
            }),
            (o.far_field_csv, &|| {
                sommerfeld_io::csv::far_field(&s.results)
            }),
            (o.json, &|| {
                serde_json::to_string_pretty(&solve_json(&p, &s, elapsed)).expect("json") + "\n"
            }),
        ];
        for (path, text) in files {
            if let Some(path) = path {
                let code = write_out(Some(path), &text());
                if code != ExitCode::SUCCESS {
                    return code;
                }
            }
        }
    }

    if let Some(path) = o.touchstone {
        // S-parameters: one solve per port, without currents or the far field.
        let mut base = p.plan.job.clone();
        base.outputs = Default::default();
        let mut per_port = Vec::new();
        for (k, job) in sparams::port_jobs(&base).into_iter().enumerate() {
            let label = format!("S-parameters, port {}/{}", k + 1, base.excitations.len());
            match solve_with_progress(&engine, cache.as_ref(), &job, &label) {
                Ok(s) => per_port.push(s.results),
                Err(code) => return code,
            }
        }
        let s = match sparams::s_matrices(&base, &per_port, &p.plan.z0) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::from(EXIT_ERRORS);
            }
        };
        let mut cm = comments(&p, Some(&engine.info()));
        cm.push(format!(
            "Ports: {}",
            base.excitations
                .iter()
                .map(|e| e.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
        let text = match sommerfeld_io::touchstone::write(&s, &p.plan.z0, &cm) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::from(EXIT_ERRORS);
            }
        };
        let n = base.excitations.len();
        if path.extension().and_then(|e| e.to_str()) != Some(&format!("s{n}p")) {
            eprintln!("warning: a {n}-port Touchstone file is usually named *.s{n}p");
        }
        let code = write_out(Some(path), &text);
        if code != ExitCode::SUCCESS {
            return code;
        }
    }
    ExitCode::SUCCESS
}
