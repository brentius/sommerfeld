// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! `sommerfeld validate`: the validation suite (spec section 6.4).
//!
//! Each case is a `.sfd` file in `validation/` whose `[[goal]]`s state the
//! reference values and tolerances, with the source of each reference in the
//! design's description. A case passes when, on nec2c, every goal is met and
//! the trust checks pass (energy balance, Average Gain Test, convergence),
//! and, on necpp, the impedance and peak gain agree with nec2c.

use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde::Serialize;
use serde_json::json;
use sommerfeld_analysis::job::build;
use sommerfeld_analysis::pattern;
use sommerfeld_analysis::run::solve;
use sommerfeld_analysis::verify::Verification;
use sommerfeld_cache::Cache;
use sommerfeld_engine::{Engine, JobControl};
use sommerfeld_model::diag::has_errors;
use sommerfeld_model::model::AnalysisKind;
use sommerfeld_model::units::fmt_sig;
use sommerfeld_model::{Diagnostic, Severity, resolve};
use sommerfeld_nec2::{Nec2Engine, NecppEngine};

use crate::{EXIT_ERRORS, EXIT_USAGE, goals};

/// Largest |dZ|/|Z| between nec2c and necpp.
const CROSS_Z_TOLERANCE: f64 = 0.005;
/// Largest peak-gain difference between nec2c and necpp, dB.
const CROSS_GAIN_TOLERANCE_DB: f64 = 0.05;

#[derive(Serialize)]
struct CrossCheck {
    analysis: String,
    max_z_difference: f64,
    max_gain_difference_db: Option<f64>,
    passed: bool,
}

#[derive(Serialize)]
struct CaseResult {
    case: String,
    name: Option<String>,
    passed: bool,
    problems: Vec<String>,
    verification: Vec<Verification>,
    cross_check: Vec<CrossCheck>,
}

fn cross_check(
    nec2c: &dyn Engine,
    necpp: &dyn Engine,
    model: &sommerfeld_model::Model,
    mesh: &sommerfeld_mesh::Mesh,
) -> Result<Vec<CrossCheck>, String> {
    let mut out = Vec::new();
    for a in model
        .analyses
        .iter()
        .filter(|a| a.kind == AnalysisKind::Sweep)
    {
        let mut plan = build(model, mesh, a)
            .map_err(|d| d.first().map_or(String::new(), |d| d.message.clone()))?;
        plan.job.outputs.currents = false;
        let ctl = JobControl::new(|_| {});
        let ours = solve(nec2c, None, &plan.job, &ctl).map_err(|e| e.to_string())?;
        let theirs = solve(necpp, None, &plan.job, &ctl).map_err(|e| e.to_string())?;
        let mut max_z: f64 = 0.0;
        let mut max_g: Option<f64> = None;
        for (r1, r2) in ours.results.iter().zip(&theirs.results) {
            for p1 in &r1.ports {
                let Some(p2) = r2.ports.iter().find(|p| p.id == p1.id) else {
                    return Err(format!("necpp has no result for port '{}'", p1.id));
                };
                let (z1, z2) = (p1.voltage / p1.current, p2.voltage / p2.current);
                max_z = max_z.max((z2 - z1).abs() / z1.abs());
            }
            if let (Some(g1), Some(g2)) = (pattern::metrics(r1), pattern::metrics(r2)) {
                let d = (g1.gain_dbi - g2.gain_dbi).abs();
                max_g = Some(max_g.map_or(d, |m: f64| m.max(d)));
            }
        }
        out.push(CrossCheck {
            analysis: a.id.clone(),
            max_z_difference: max_z,
            max_gain_difference_db: max_g,
            passed: max_z <= CROSS_Z_TOLERANCE
                && max_g.is_none_or(|g| g <= CROSS_GAIN_TOLERANCE_DB),
        });
    }
    Ok(out)
}

fn run_case(path: &Path, nec2c: &Nec2Engine, necpp: Option<&NecppEngine>) -> CaseResult {
    let case = path
        .file_stem()
        .map_or(String::new(), |s| s.to_string_lossy().into_owned());
    let mut r = CaseResult {
        case,
        name: None,
        passed: false,
        problems: Vec::new(),
        verification: Vec::new(),
        cross_check: Vec::new(),
    };
    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            r.problems.push(format!("can't read: {e}"));
            return r;
        }
    };
    let resolved = resolve(&src);
    let Some(model) = resolved.model else {
        r.problems
            .extend(resolved.diagnostics.iter().map(|d| d.message.clone()));
        return r;
    };
    r.name = model.design.name.clone();
    let (mesh, mut diags) = sommerfeld_mesh::mesh(&model);
    diags.extend(resolved.diagnostics);
    diags.extend(sommerfeld_mesh::check(
        &model,
        &mesh,
        &sommerfeld_nec2::CAPABILITIES,
    ));
    if !has_errors(&diags) {
        // A cache in a temporary directory keeps the repository clean.
        let dir = tempfile::tempdir().ok();
        let cache = dir.as_ref().and_then(|d| Cache::open(d.path()).ok());
        goals::run_all(
            nec2c,
            cache.as_ref(),
            &model,
            &mesh,
            &mut diags,
            &mut r.verification,
        );
    }
    // In the validation suite, warnings (such as not converged) also fail a case.
    r.problems.extend(
        diags
            .iter()
            .filter(|d: &&Diagnostic| d.severity <= Severity::Warning)
            .map(|d| format!("{}[{}]: {}", d.severity.as_str(), d.code, d.message)),
    );
    if let Some(np) = necpp
        && r.problems.is_empty()
    {
        match cross_check(nec2c, np, &model, &mesh) {
            Ok(c) => {
                for x in c.iter().filter(|x| !x.passed) {
                    r.problems.push(format!(
                        "nec2c and necpp disagree on '{}': Z by {}%{}",
                        x.analysis,
                        fmt_sig(x.max_z_difference * 100.0, 3),
                        x.max_gain_difference_db
                            .map(|g| format!(", peak gain by {} dB", fmt_sig(g, 3)))
                            .unwrap_or_default()
                    ));
                }
                r.cross_check = c;
            }
            Err(e) => r.problems.push(format!("cross-check failed: {e}")),
        }
    }
    r.passed = r.problems.is_empty();
    r
}

/// `sommerfeld validate`.
pub fn validate(dir: &Path, case: Option<&str>, json_out: bool) -> ExitCode {
    let mut cases: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "sfd"))
            .collect(),
        Err(e) => {
            eprintln!("error: can't read {}: {e}", dir.display());
            return ExitCode::from(EXIT_USAGE);
        }
    };
    cases.sort();
    if let Some(c) = case {
        cases.retain(|p| p.file_stem().is_some_and(|s| s == c));
        if cases.is_empty() {
            eprintln!("error: no case '{c}' in {}", dir.display());
            return ExitCode::from(EXIT_USAGE);
        }
    }
    let nec2c = match Nec2Engine::locate() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(EXIT_USAGE);
        }
    };
    let necpp = match NecppEngine::locate() {
        Some(Ok(e)) => Some(e),
        Some(Err(e)) => {
            eprintln!("error: {e}");
            return ExitCode::from(EXIT_USAGE);
        }
        None if std::env::var_os("SOMMERFELD_REQUIRE_NECPP").is_some() => {
            eprintln!(
                "error: necpp is required (SOMMERFELD_REQUIRE_NECPP) but not built; run scripts/build-necpp.sh"
            );
            return ExitCode::from(EXIT_USAGE);
        }
        None => {
            eprintln!(
                "warning: necpp is not built, so the cross-engine check is skipped (run scripts/build-necpp.sh)"
            );
            None
        }
    };

    let results: Vec<CaseResult> = cases
        .iter()
        .map(|p| run_case(p, &nec2c, necpp.as_ref()))
        .collect();
    let failed = results.iter().filter(|r| !r.passed).count();

    if json_out {
        let v = json!({
            "schema": "sommerfeld.validate/1",
            "engines": {
                "nec2c": nec2c.info(),
                "necpp": necpp.as_ref().map(|e| e.info()),
            },
            "passed": results.len() - failed,
            "failed": failed,
            "cases": results,
        });
        println!("{}", serde_json::to_string_pretty(&v).expect("json"));
    } else {
        let mut s = String::new();
        for r in &results {
            let _ = writeln!(
                s,
                "{} {}  {}",
                if r.passed { "PASS" } else { "FAIL" },
                r.case,
                r.name.as_deref().unwrap_or("")
            );
            for v in &r.verification {
                for line in goals::verification_text(v)
                    .lines()
                    .skip(1)
                    .filter(|l| !l.is_empty())
                {
                    let _ = writeln!(s, "    {line}");
                }
            }
            for c in &r.cross_check {
                let _ = writeln!(
                    s,
                    "      {:4}  nec2c vs necpp on '{}': Z within {}%{}",
                    if c.passed { "ok" } else { "FAIL" },
                    c.analysis,
                    fmt_sig(c.max_z_difference * 100.0, 3),
                    c.max_gain_difference_db
                        .map(|g| format!(", peak gain within {} dB", fmt_sig(g, 3)))
                        .unwrap_or_default()
                );
            }
            for p in &r.problems {
                let _ = writeln!(s, "    ! {p}");
            }
        }
        let _ = writeln!(
            s,
            "\nvalidation: {} passed, {failed} failed",
            results.len() - failed
        );
        print!("{s}");
    }
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(EXIT_ERRORS)
    }
}
