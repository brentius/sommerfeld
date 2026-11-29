// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! `sommerfeld check --goals`: check, solve, evaluate goals and run the trust
//! checks (energy balance, the Average Gain Test, convergence).

use std::collections::HashSet;
use std::fmt::Write;
use std::io::IsTerminal;
use std::path::Path;
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::json;
use sommerfeld_analysis::goals::GoalResult;
use sommerfeld_analysis::trust::ConvergenceSettings;
use sommerfeld_analysis::verify::{Subject, Verification, VerifyError, verify};
use sommerfeld_cache::Cache;
use sommerfeld_engine::Engine;
use sommerfeld_model::diag::has_errors;
use sommerfeld_model::model::{AnalysisKind, Model};
use sommerfeld_model::units::{self, Dim, Quantity, fmt_sig};
use sommerfeld_model::{Diagnostic, LineIndex, resolve};
use sommerfeld_nec2::Nec2Engine;

use crate::report;
use crate::{EXIT_ERRORS, EXIT_USAGE};

/// A metric value for people.
pub fn show(metric: &str, v: f64) -> String {
    match metric {
        "swr" => fmt_sig(v, 4),
        "return_loss" | "front_to_back" => format!("{} dB", fmt_sig(v, 4)),
        "gain" | "directivity" => format!("{} dBi", fmt_sig(v, 4)),
        "rhcp_gain" | "lhcp_gain" => format!("{} dBic", fmt_sig(v, 4)),
        "efficiency" => format!("{}%", fmt_sig(v * 100.0, 4)),
        "impedance_real" | "impedance_imag" => format!("{} ohm", fmt_sig(v, 5)),
        "beamwidth" | "beamwidth_elevation" | "takeoff_angle" => {
            format!("{} deg", fmt_sig(v.to_degrees(), 4))
        }
        _ => fmt_sig(v, 6),
    }
}

fn mhz(f: f64) -> String {
    units::display(
        Quantity::new(f, Dim::FREQUENCY),
        units::unit("m").expect("m"),
    )
}

fn goal_label(g: &GoalResult) -> String {
    let port = g
        .port
        .as_deref()
        .map(|p| format!(" at {p}"))
        .unwrap_or_default();
    format!("{}{port} {} {}", g.metric, g.op, show(&g.metric, g.target))
}

/// Run `check --goals`.
pub fn check_goals(
    file: &Path,
    json_out: bool,
    no_cache: bool,
    workers: Option<usize>,
) -> ExitCode {
    let src = match std::fs::read_to_string(file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: can't read {}: {e}", file.display());
            return ExitCode::from(EXIT_USAGE);
        }
    };
    let ctx = report::Ctx {
        file,
        src: &src,
        index: LineIndex::new(&src),
    };
    let resolved = resolve(&src);
    let mut diags = resolved.diagnostics;
    let mut verifications: Vec<Verification> = Vec::new();
    if let Some(model) = &resolved.model {
        let (mesh, d) = sommerfeld_mesh::mesh(model);
        diags.extend(d);
        diags.extend(sommerfeld_mesh::check(
            model,
            &mesh,
            &sommerfeld_nec2::CAPABILITIES,
        ));
        if !has_errors(&diags) {
            match Nec2Engine::locate() {
                Ok(e) => {
                    let e = match workers {
                        Some(n) => e.with_max_workers(n),
                        None => e,
                    };
                    let cache = if no_cache {
                        None
                    } else {
                        Cache::for_design(file).ok()
                    };
                    run_all(
                        &e,
                        cache.as_ref(),
                        model,
                        &mesh,
                        &mut diags,
                        &mut verifications,
                    );
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    return ExitCode::from(EXIT_USAGE);
                }
            }
        }
    }
    diags.sort_by_key(|d| d.span.map_or(0, |s| s.start));
    let failed = has_errors(&diags);

    if json_out {
        let v = json!({
            "schema": "sommerfeld.check/1",
            "file": file.display().to_string(),
            "ok": !failed,
            "summary": report::summary_json(&diags),
            "diagnostics": diags.iter().map(|d| report::diagnostic_json(&ctx, d)).collect::<Vec<_>>(),
            "verification": verifications,
        });
        println!("{}", serde_json::to_string_pretty(&v).expect("json"));
    } else {
        let mut s = String::new();
        let mut explained = HashSet::new();
        for d in &diags {
            s += &report::diagnostic_text(&ctx, d, &mut explained);
        }
        for v in &verifications {
            s += &verification_text(v);
        }
        s += &report::summary_text(file, &diags, true);
        print!("{s}");
    }
    if failed {
        ExitCode::from(EXIT_ERRORS)
    } else {
        ExitCode::SUCCESS
    }
}

pub fn run_all(
    engine: &dyn Engine,
    cache: Option<&Cache>,
    model: &Model,
    mesh: &sommerfeld_mesh::Mesh,
    diags: &mut Vec<Diagnostic>,
    out: &mut Vec<Verification>,
) {
    // Analyses with goals, plus sweeps named by convergence analyses; else the first sweep.
    let mut ids: Vec<(String, f64)> = Vec::new();
    fn add(ids: &mut Vec<(String, f64)>, id: &str, factor: f64) {
        if let Some(e) = ids.iter_mut().find(|(i, _)| i == id) {
            e.1 = e.1.max(factor);
        } else {
            ids.push((id.to_string(), factor));
        }
    }
    for g in &model.goals {
        add(&mut ids, &g.analysis, 2.0);
    }
    for a in &model.analyses {
        if let Some(c) = &a.convergence {
            add(&mut ids, &c.of, c.factor);
        }
    }
    if ids.is_empty()
        && let Some(a) = model
            .analyses
            .iter()
            .find(|a| a.kind == AnalysisKind::Sweep)
    {
        add(&mut ids, &a.id, 2.0);
    }
    if ids.is_empty() {
        diags.push(
            Diagnostic::error("missing-key", "nothing to solve: the design has no sweep")
                .help("add an [[analysis]] with kind = \"sweep\""),
        );
        return;
    }
    let tty = std::io::stderr().is_terminal();
    for (id, factor) in ids {
        let Some(analysis) = model.analyses.iter().find(|a| a.id == id) else {
            continue;
        };
        if analysis.kind != AnalysisKind::Sweep {
            diags.push(
                Diagnostic::error(
                    "not-checked-yet",
                    format!("goals on '{id}' can't be checked: only sweeps can be solved so far"),
                )
                .at(analysis.span),
            );
            continue;
        }
        let goals: Vec<_> = model.goals.iter().filter(|g| g.analysis == id).collect();
        let n = AtomicUsize::new(0);
        let progress = || {
            let k = n.fetch_add(1, Ordering::SeqCst) + 1;
            if tty {
                eprint!("\rchecking '{id}': {k} solves");
            }
        };
        let settings = ConvergenceSettings {
            factor,
            ..Default::default()
        };
        let subject = Subject {
            model,
            mesh,
            analysis,
        };
        let result = verify(engine, cache, subject, &goals, settings, &progress);
        if tty {
            eprint!("\r{}\r", " ".repeat(40 + id.len()));
        }
        match result {
            Ok(v) => {
                for (g, r) in goals.iter().zip(&v.goals) {
                    if let Some(e) = &r.error {
                        diags.push(
                            Diagnostic::error(
                                "goal-failed",
                                format!("goal '{}' couldn't be evaluated: {e}", goal_label(r)),
                            )
                            .at(g.span),
                        );
                    } else if !r.passed {
                        let at = r
                            .worst_frequency
                            .map(|f| format!(" at {}", mhz(f)))
                            .unwrap_or_else(|| " (mean)".into());
                        diags.push(
                            Diagnostic::error(
                                "goal-failed",
                                format!(
                                    "goal '{}' is not met: {}{at}",
                                    goal_label(r),
                                    show(&r.metric, r.value.unwrap_or(f64::NAN))
                                ),
                            )
                            .at(g.span),
                        );
                    }
                }
                if let Some(e) = &v.energy_balance
                    && !e.passed
                {
                    diags.push(
                        Diagnostic::error(
                            "energy-balance",
                            format!(
                                "'{id}' fails the energy balance at {}: radiated + losses differ from the input power by {}%",
                                mhz(e.frequency),
                                fmt_sig(e.relative_error * 100.0, 3)
                            ),
                        )
                        .at(analysis.span),
                    );
                }
                if let Some(a) = &v.average_gain
                    && !a.passed
                {
                    diags.push(
                        Diagnostic::error(
                            "average-gain",
                            format!(
                                "'{id}' fails the Average Gain Test at {}: {} dB",
                                mhz(a.frequency),
                                fmt_sig(a.average_gain_db, 3)
                            ),
                        )
                        .at(analysis.span),
                    );
                }
                match &v.convergence {
                    Ok(c) if !c.converged => diags.push(
                        Diagnostic::warning(
                            "not-converged",
                            format!(
                                "'{id}' is not converged: on a {}x denser mesh Z changes by up to {}%{}",
                                c.settings.factor,
                                fmt_sig(c.max_z_change * 100.0, 3),
                                c.max_gain_change_db.map(|g| format!(" and peak gain by {} dB", fmt_sig(g, 3))).unwrap_or_default()
                            ),
                        )
                        .at(analysis.span)
                        .help("use a finer [mesh] density"),
                    ),
                    Ok(_) => {}
                    Err(e) => diags.push(Diagnostic::warning("not-converged", format!("the convergence check for '{id}' couldn't run: {e}")).at(analysis.span)),
                }
                out.push(v);
            }
            Err(VerifyError::Plan(mut d)) => diags.append(&mut d),
            Err(VerifyError::Engine(e)) => {
                diags.push(Diagnostic::error("solve-failed", e.to_string()).at(analysis.span))
            }
        }
    }
}

pub fn verification_text(v: &Verification) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "analysis '{}' ({})", v.analysis, v.engine.version);
    for g in &v.goals {
        let verdict = if g.passed { "pass" } else { "FAIL" };
        let got = match (&g.error, g.value) {
            (Some(e), _) => e.clone(),
            (None, Some(x)) => {
                let at = g
                    .worst_frequency
                    .map(|f| format!(" at {}", mhz(f)))
                    .unwrap_or_else(|| " mean".into());
                format!("worst {}{at}", show(&g.metric, x)).replace(
                    "worst ",
                    if g.worst_frequency.is_some() {
                        "worst "
                    } else {
                        ""
                    },
                )
            }
            (None, None) => String::new(),
        };
        let _ = writeln!(s, "  {verdict:4}  {:32} {got}", goal_label(g));
    }
    match &v.energy_balance {
        Some(e) => {
            let _ = writeln!(
                s,
                "  {:4}  energy balance at {}: {}% (limit 1%)",
                if e.passed { "ok" } else { "FAIL" },
                mhz(e.frequency),
                fmt_sig(e.relative_error * 100.0, 3)
            );
        }
        None => {
            let _ = writeln!(s, "  --    energy balance: not applicable (real ground)");
        }
    }
    match &v.average_gain {
        Some(a) => {
            let _ = writeln!(
                s,
                "  {:4}  average gain test at {}: {} dB (limit 0.1 dB)",
                if a.passed { "ok" } else { "FAIL" },
                mhz(a.frequency),
                fmt_sig(a.average_gain_db, 3)
            );
        }
        None => {
            let _ = writeln!(
                s,
                "  --    average gain test: only for lossless antennas in free space"
            );
        }
    }
    match &v.convergence {
        Ok(c) => {
            let gain = c
                .max_gain_change_db
                .map(|g| format!(", peak gain {} dB", fmt_sig(g, 3)))
                .unwrap_or_default();
            let _ = writeln!(
                s,
                "  {:4}  convergence ({} -> {} segments): |dZ|/|Z| up to {}%{gain}",
                if c.converged { "ok" } else { "WARN" },
                c.segments[0],
                c.segments[1],
                fmt_sig(c.max_z_change * 100.0, 3)
            );
        }
        Err(e) => {
            let _ = writeln!(s, "  WARN  convergence not checked: {e}");
        }
    }
    s.push('\n');
    s
}
