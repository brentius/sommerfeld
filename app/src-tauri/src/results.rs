// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Solving from the app (spec sections 9.2 and 9.3): the same core as
//! `sommerfeld solve` and `sommerfeld check --goals`, run in the background
//! and reported as it goes.
//!
//! - **Live** (while a slider moves): one frequency (the design frequency),
//!   impedance and currents only, no cache. Exact Sommerfeld ground is
//!   swapped for the reflection-coefficient approximation, and models over
//!   [`LIVE_SEGMENTS`] segments are solved on a proportionally coarser mesh
//!   (spec 13, item 6); both are labelled.
//! - **Full** (after an edit settles, or on Solve): the whole sweep through
//!   the results cache, streamed frequency by frequency; then currents and the
//!   full-sphere pattern at the centre frequency; then the goals and trust
//!   checks (energy balance, Average Gain Test, convergence).
//!
//! A new run cancels the one before it. Derived values come from
//! `sommerfeld-analysis`; nothing here computes a metric of its own.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::AppHandle;
use tauri_specta::Event;

use sommerfeld_analysis::job::{Plan, build, pick_analysis};
use sommerfeld_analysis::verify::{Subject, verify};
use sommerfeld_analysis::{metrics, pattern, run, trust};
use sommerfeld_cache::Cache;
use sommerfeld_engine::{FarFieldRequest, FrequencyResult, JobControl, JobGround, OutputRequest};
use sommerfeld_mesh::Mesh;
use sommerfeld_model::{Severity, resolve};
use sommerfeld_nec2::Nec2Engine;

/// Above this many segments, live solves use a coarser mesh (spec 13, item 6).
pub const LIVE_SEGMENTS: usize = 200;

/// Live or full.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum SolveMode {
    /// One frequency while something is being dragged.
    Live,
    /// The whole analysis, then the trust checks.
    Full,
}

/// How a run is going.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    /// Solving the sweep.
    Sweeping,
    /// The sweep is in; solving the pattern and currents.
    Pattern,
    /// Running the goals and trust checks.
    Checking,
    /// Finished.
    Done,
    /// Replaced by a newer run.
    Cancelled,
    /// Failed; see `error`.
    Failed,
}

/// One frequency at one port.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct PortPoint {
    /// Hz.
    pub f: f64,
    /// Resistance, ohms.
    pub r: f64,
    /// Reactance, ohms.
    pub x: f64,
    /// SWR against the port's z0 (capped at 999).
    pub swr: f64,
    /// Return loss, dB (capped at 99).
    pub rl: f64,
    /// Reflection coefficient, real part.
    pub gamma_re: f64,
    /// Reflection coefficient, imaginary part.
    pub gamma_im: f64,
}

/// A port's values over the frequencies solved so far.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct PortSeries {
    /// The source id.
    pub id: String,
    /// Reference impedance, ohms.
    pub z0: f64,
    /// In frequency order.
    pub points: Vec<PortPoint>,
}

/// The current on one segment.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct CurrentSegment {
    /// The element it belongs to.
    pub element: String,
    /// First end, metres.
    pub start: [f64; 3],
    /// Second end, metres.
    pub end: [f64; 3],
    /// |I|, amps (for a 1 V source).
    pub magnitude: f64,
    /// Phase, degrees.
    pub phase: f64,
}

/// The far-field gain on a theta/phi grid at one frequency, with its metrics.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct PatternView {
    /// Hz.
    pub frequency: f64,
    /// Polar angles from the zenith, degrees.
    pub thetas: Vec<f64>,
    /// Azimuths from +x, degrees.
    pub phis: Vec<f64>,
    /// Realized gain, dBi, theta-major (`thetas.len() * phis.len()`), floored at -60.
    pub gain_dbi: Vec<f64>,
    /// Peak gain, dBi.
    pub peak_dbi: f64,
    /// Peak directivity, dBi.
    pub directivity_dbi: f64,
    /// Radiation efficiency, 0 to 1.
    pub efficiency: f64,
    /// Direction of the peak, degrees.
    pub peak_theta: f64,
    /// See `peak_theta`.
    pub peak_phi: f64,
    /// Elevation of the peak above the horizon, degrees.
    pub takeoff: f64,
    /// Front-to-back ratio, dB.
    pub front_to_back_db: Option<f64>,
    /// Half-power beamwidth in azimuth, degrees.
    pub beamwidth_az: Option<f64>,
    /// Half-power beamwidth in elevation, degrees.
    pub beamwidth_el: Option<f64>,
    /// Peak RHCP gain, dBic.
    pub rhcp_dbi: f64,
    /// Peak LHCP gain, dBic.
    pub lhcp_dbi: f64,
}

/// One trust check or goal, ready to show.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct CheckView {
    /// What was checked.
    pub label: String,
    /// Passed (`None`: couldn't be run, see `detail`).
    pub passed: Option<bool>,
    /// The numbers, in words.
    pub detail: String,
}

/// The goals and trust checks of a full run.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct TrustView {
    /// Whether the convergence check passed (`None` if it couldn't run).
    pub converged: Option<bool>,
    /// Goals, then energy balance, Average Gain Test and convergence.
    pub checks: Vec<CheckView>,
}

/// Everything a run has produced so far.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct ResultsView {
    /// Increases with every run.
    pub run: u32,
    /// Live or full.
    pub mode: SolveMode,
    /// Where the run is.
    pub state: RunState,
    /// Why it failed.
    pub error: Option<String>,
    /// The analysis solved.
    pub analysis: String,
    /// Milliseconds since the run started.
    pub elapsed_ms: f64,
    /// Frequencies done, and in total.
    pub done: u32,
    /// See `done`.
    pub total: u32,
    /// How many came from the cache.
    pub cached: u32,
    /// Exact ground was replaced by the reflection approximation (live).
    pub approx_ground: bool,
    /// The segments solved, and in the design's own mesh (they differ for a coarse live mesh).
    pub segments: u32,
    /// See `segments`.
    pub design_segments: u32,
    /// The design frequency, Hz.
    pub design_frequency: f64,
    /// Port values.
    pub ports: Vec<PortSeries>,
    /// Currents at the centre (full) or design (live) frequency.
    pub currents: Vec<CurrentSegment>,
    /// The frequency the currents are at, Hz.
    pub currents_frequency: Option<f64>,
    /// The pattern at the centre frequency (full runs).
    pub pattern: Option<PatternView>,
    /// Goals and trust checks (full runs, at the end).
    pub trust: Option<TrustView>,
}

/// New or updated results.
#[derive(Clone, Debug, Serialize, Deserialize, Type, Event)]
pub struct ResultsChanged(pub ResultsView);

/// The solver behind the window.
#[derive(Default)]
pub struct Solver {
    run: AtomicU32,
    cancel: Mutex<Option<Arc<AtomicBool>>>,
}

pub(crate) fn engine() -> Result<&'static Nec2Engine, String> {
    static ENGINE: OnceLock<Result<Nec2Engine, String>> = OnceLock::new();
    ENGINE
        .get_or_init(|| {
            Nec2Engine::locate().map_err(|e| format!("the NEC-2 engine isn't available: {e}"))
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

fn finite(x: f64, cap: f64) -> f64 {
    if x.is_finite() {
        x.clamp(-cap, cap)
    } else {
        cap
    }
}

/// Port series from results in frequency order.
fn port_series(plan: &Plan, results: &[FrequencyResult]) -> Vec<PortSeries> {
    plan.job
        .excitations
        .iter()
        .enumerate()
        .map(|(i, e)| PortSeries {
            id: e.id.clone(),
            z0: plan.z0[i],
            points: results
                .iter()
                .filter_map(|r| {
                    let m = metrics::port(r.ports.get(i)?, plan.z0[i]);
                    Some(PortPoint {
                        f: r.frequency,
                        r: finite(m.z.re, 1e9),
                        x: finite(m.z.im, 1e9),
                        swr: finite(m.swr, 999.0),
                        rl: finite(m.return_loss_db, 99.0),
                        gamma_re: finite(m.gamma.re, 10.0),
                        gamma_im: finite(m.gamma.im, 10.0),
                    })
                })
                .collect(),
        })
        .collect()
}

/// Currents segment by segment. The job's wires follow the mesh's segment order.
fn currents(mesh: &Mesh, r: &FrequencyResult) -> Vec<CurrentSegment> {
    let Some(cur) = &r.currents else {
        return Vec::new();
    };
    mesh.segments
        .iter()
        .zip(cur)
        .map(|(s, i)| CurrentSegment {
            element: mesh.elements[s.element].id.clone(),
            start: s.start,
            end: s.end,
            magnitude: finite(i.abs(), 1e9),
            phase: i.im.atan2(i.re).to_degrees(),
        })
        .collect()
}

/// The gain grid and metrics of a full-sphere (or hemisphere) far field.
fn pattern_view(r: &FrequencyResult) -> Option<PatternView> {
    let pts = r.far_field.as_deref()?;
    let m = pattern::metrics(r)?;
    let mut thetas: Vec<f64> = pts.iter().map(|p| p.theta.to_degrees()).collect();
    let mut phis: Vec<f64> = pts.iter().map(|p| p.phi.to_degrees()).collect();
    let dedup = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    };
    dedup(&mut thetas);
    dedup(&mut phis);
    let idx = |v: &[f64], x: f64| v.iter().position(|y| (y - x).abs() < 1e-6);
    let mut gain = vec![-60.0; thetas.len() * phis.len()];
    for p in pts {
        if let (Some(t), Some(f)) = (
            idx(&thetas, p.theta.to_degrees()),
            idx(&phis, p.phi.to_degrees()),
        ) {
            let g = 4.0 * std::f64::consts::PI * pattern::intensity(p) / r.power.input;
            gain[t * phis.len() + f] = finite(pattern::db(g), 60.0).max(-60.0);
        }
    }
    Some(PatternView {
        frequency: r.frequency,
        thetas,
        phis,
        gain_dbi: gain,
        peak_dbi: finite(m.gain_dbi, 999.0),
        directivity_dbi: finite(m.directivity_dbi, 999.0),
        efficiency: finite(m.efficiency, 10.0),
        peak_theta: m.peak_theta.to_degrees(),
        peak_phi: m.peak_phi.to_degrees(),
        takeoff: m.takeoff_angle.to_degrees(),
        front_to_back_db: m.front_to_back_db.map(|x| finite(x, 999.0)),
        beamwidth_az: m.beamwidth_azimuth.map(f64::to_degrees),
        beamwidth_el: m.beamwidth_elevation.map(f64::to_degrees),
        rhcp_dbi: finite(m.rhcp_gain_dbi, 999.0),
        lhcp_dbi: finite(m.lhcp_gain_dbi, 999.0),
    })
}

fn full_grid(ground: JobGround) -> FarFieldRequest {
    FarFieldRequest {
        theta_step: 5f64.to_radians(),
        phi_step: 5f64.to_radians(),
        upper_hemisphere: ground != JobGround::FreeSpace,
    }
}

fn fmt_sig(x: f64) -> String {
    sommerfeld_model::units::fmt_sig(x, 4)
}

impl Solver {
    /// Start a run on `text` (the design as it is now); returns its number.
    /// The previous run is cancelled.
    pub fn start(
        &self,
        app: &AppHandle,
        text: String,
        path: Option<std::path::PathBuf>,
        mode: SolveMode,
        analysis: Option<String>,
    ) -> u32 {
        let run = self.run.fetch_add(1, Ordering::SeqCst) + 1;
        let cancel = Arc::new(AtomicBool::new(false));
        if let Some(old) = self.cancel.lock().expect("lock").replace(cancel.clone()) {
            old.store(true, Ordering::SeqCst);
        }
        let app = app.clone();
        std::thread::spawn(move || {
            let mut view = ResultsView {
                run,
                mode,
                state: RunState::Sweeping,
                error: None,
                analysis: analysis.clone().unwrap_or_default(),
                elapsed_ms: 0.0,
                done: 0,
                total: 0,
                cached: 0,
                approx_ground: false,
                segments: 0,
                design_segments: 0,
                design_frequency: 0.0,
                ports: Vec::new(),
                currents: Vec::new(),
                currents_frequency: None,
                pattern: None,
                trust: None,
            };
            let t0 = Instant::now();
            if let Err(e) = solve_run(
                &app,
                &text,
                path.as_deref(),
                analysis.as_deref(),
                &cancel,
                &mut view,
                t0,
            ) {
                view.state = if cancel.load(Ordering::SeqCst) {
                    RunState::Cancelled
                } else {
                    RunState::Failed
                };
                view.error = Some(e);
            }
            view.elapsed_ms = ms(t0);
            // A cancelled run says nothing more: a newer one is reporting.
            if view.state != RunState::Cancelled {
                let _ = ResultsChanged(view).emit(&app);
            }
        });
        run
    }

    /// Cancel whatever is running.
    pub fn cancel(&self) {
        if let Some(c) = self.cancel.lock().expect("lock").take() {
            c.store(true, Ordering::SeqCst);
        }
    }
}

fn solve_run(
    app: &AppHandle,
    text: &str,
    path: Option<&std::path::Path>,
    analysis: Option<&str>,
    cancel: &Arc<AtomicBool>,
    view: &mut ResultsView,
    t0: Instant,
) -> Result<(), String> {
    let cancelled = || cancel.load(Ordering::SeqCst);
    let emit = |v: &ResultsView| {
        if !cancel.load(Ordering::SeqCst) {
            let mut v = v.clone();
            v.elapsed_ms = ms(t0);
            let _ = ResultsChanged(v).emit(app);
        }
    };

    let resolved = resolve(text);
    let Some(model) = resolved.model else {
        return Err("the design has errors; fix them to solve (see Problems)".into());
    };
    let (mesh, mut diags) = sommerfeld_mesh::mesh(&model);
    diags.extend(sommerfeld_mesh::check(
        &model,
        &mesh,
        &sommerfeld_nec2::CAPABILITIES,
    ));
    if diags.iter().any(|d| d.severity == Severity::Error) {
        return Err("the model checks found errors; fix them to solve (see Problems)".into());
    }
    let chosen = pick_analysis(&model, analysis).map_err(|d| d.message)?;
    view.analysis = chosen.id.clone();
    view.design_frequency = model.design.frequency;
    view.design_segments = mesh.segments.len() as u32;
    let engine = engine()?;

    if view.mode == SolveMode::Live {
        // A coarser mesh above the live budget, approximate ground, one frequency.
        let (lmodel, lmesh) = if mesh.segments.len() > LIVE_SEGMENTS {
            let m = trust::refined(&model, LIVE_SEGMENTS as f64 / mesh.segments.len() as f64);
            let (lm, _) = sommerfeld_mesh::mesh(&m);
            (m, lm)
        } else {
            (model.clone(), mesh.clone())
        };
        let plan = build(&lmodel, &lmesh, chosen).map_err(|d| {
            d.into_iter()
                .map(|d| d.message)
                .collect::<Vec<_>>()
                .join("; ")
        })?;
        let mut job = plan.job.at(vec![model.design.frequency]);
        job.outputs = OutputRequest {
            currents: true,
            far_field: None,
        };
        if let JobGround::Real { sommerfeld, .. } = &mut job.ground
            && *sommerfeld
        {
            *sommerfeld = false;
            view.approx_ground = true;
        }
        view.segments = lmesh.segments.len() as u32;
        view.total = 1;
        let ctl = JobControl::with_cancel(cancel.clone(), |_| {});
        let solved = run::solve(engine, None, &job, &ctl).map_err(|e| e.to_string())?;
        if cancelled() {
            return Err("cancelled".into());
        }
        view.ports = port_series(&plan, &solved.results);
        if let Some(r) = solved.results.first() {
            view.currents = currents(&lmesh, r);
            view.currents_frequency = Some(r.frequency);
        }
        view.done = 1;
        view.state = RunState::Done;
        return Ok(());
    }

    // Full: the sweep, streamed.
    let plan = build(&model, &mesh, chosen).map_err(|d| {
        d.into_iter()
            .map(|d| d.message)
            .collect::<Vec<_>>()
            .join("; ")
    })?;
    view.segments = mesh.segments.len() as u32;
    view.total = plan.job.frequencies.len() as u32;
    let cache = path.and_then(|p| Cache::for_design(p).ok());
    let got: Mutex<Vec<FrequencyResult>> = Mutex::new(Vec::new());
    let last_emit = Mutex::new(Instant::now());
    {
        let progress = Mutex::new(view.clone());
        let ctl = JobControl::with_cancel(cancel.clone(), |r: FrequencyResult| {
            let mut all = got.lock().expect("lock");
            all.push(r);
            all.sort_by(|a, b| a.frequency.total_cmp(&b.frequency));
            let mut le = last_emit.lock().expect("lock");
            if le.elapsed().as_millis() >= 120 {
                *le = Instant::now();
                let mut v = progress.lock().expect("lock");
                v.ports = port_series(&plan, &all);
                v.done = all.len() as u32;
                emit(&v);
            }
        });
        let solved =
            run::solve(engine, cache.as_ref(), &plan.job, &ctl).map_err(|e| e.to_string())?;
        view.cached = solved.cached as u32;
    }
    if cancelled() {
        return Err("cancelled".into());
    }
    let results = got.into_inner().expect("lock");
    view.ports = port_series(&plan, &results);
    view.done = results.len() as u32;
    view.state = RunState::Pattern;
    emit(view);

    // Currents and the pattern at the centre frequency.
    let freqs = &plan.job.frequencies;
    let centre = freqs[freqs.len() / 2];
    let mut cjob = plan.job.at(vec![centre]);
    cjob.outputs = OutputRequest {
        currents: true,
        far_field: Some(full_grid(plan.job.ground)),
    };
    let ctl = JobControl::with_cancel(cancel.clone(), |_| {});
    let cs = run::solve(engine, cache.as_ref(), &cjob, &ctl).map_err(|e| e.to_string())?;
    if cancelled() {
        return Err("cancelled".into());
    }
    if let Some(r) = cs.results.first() {
        view.currents = currents(&mesh, r);
        view.currents_frequency = Some(r.frequency);
        view.pattern = pattern_view(r);
    }
    view.state = RunState::Checking;
    emit(view);

    // Goals and the trust checks (the sweep comes back from the cache).
    let goals: Vec<_> = model
        .goals
        .iter()
        .filter(|g| g.analysis == chosen.id)
        .collect();
    let subject = Subject {
        model: &model,
        mesh: &mesh,
        analysis: chosen,
    };
    let v = verify(
        engine,
        cache.as_ref(),
        subject,
        &goals,
        Default::default(),
        &|| {},
    )
    .map_err(|e| match e {
        sommerfeld_analysis::verify::VerifyError::Plan(d) => d
            .into_iter()
            .map(|d| d.message)
            .collect::<Vec<_>>()
            .join("; "),
        sommerfeld_analysis::verify::VerifyError::Engine(e) => e.to_string(),
    })?;
    if cancelled() {
        return Err("cancelled".into());
    }
    let mut checks = Vec::new();
    for g in &v.goals {
        checks.push(CheckView {
            label: format!("goal: {} {} {}", g.metric, g.op, fmt_sig(g.target)),
            passed: g.error.is_none().then_some(g.passed),
            detail: match (&g.error, g.value) {
                (Some(e), _) => e.clone(),
                (None, Some(x)) => format!(
                    "worst {}{}",
                    fmt_sig(x),
                    g.worst_frequency
                        .map(|f| format!(" at {} MHz", fmt_sig(f / 1e6)))
                        .unwrap_or_default()
                ),
                (None, None) => "no value".into(),
            },
        });
    }
    match &v.energy_balance {
        Some(e) => checks.push(CheckView {
            label: "energy balance".into(),
            passed: Some(e.passed),
            detail: format!(
                "radiated + losses differ from input by {:+.2}%",
                e.relative_error * 100.0
            ),
        }),
        None => checks.push(CheckView {
            label: "energy balance".into(),
            passed: None,
            detail: "not applicable to this ground".into(),
        }),
    }
    if let Some(a) = &v.average_gain {
        checks.push(CheckView {
            label: "average gain test".into(),
            passed: Some(a.passed),
            detail: format!(
                "{:+.2} dB (0 dB for a sound lossless model)",
                a.average_gain_db
            ),
        });
    }
    let converged = match &v.convergence {
        Ok(c) => {
            checks.push(CheckView {
                label: "convergence".into(),
                passed: Some(c.converged),
                detail: format!(
                    "x{} mesh ({} -> {} segments): impedance changes {:.2}%{}",
                    c.settings.factor,
                    c.segments[0],
                    c.segments[1],
                    c.max_z_change * 100.0,
                    c.max_gain_change_db
                        .map(|g| format!(", gain {g:.2} dB"))
                        .unwrap_or_default()
                ),
            });
            Some(c.converged)
        }
        Err(why) => {
            checks.push(CheckView {
                label: "convergence".into(),
                passed: None,
                detail: why.clone(),
            });
            None
        }
    };
    view.trust = Some(TrustView { converged, checks });
    view.state = RunState::Done;
    Ok(())
}
