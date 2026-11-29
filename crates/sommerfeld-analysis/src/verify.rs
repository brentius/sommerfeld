// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Goals plus trust checks for one analysis: what `sommerfeld check --goals`
//! runs (spec sections 6.2, 6.3 and 8).

use serde::Serialize;
use sommerfeld_cache::Cache;
use sommerfeld_engine::{
    Engine, EngineError, EngineInfo, FarFieldRequest, JobControl, JobGround, SolveJob,
};
use sommerfeld_mesh::Mesh;
use sommerfeld_model::model::{Analysis, Goal};
use sommerfeld_model::{Diagnostic, Model};

use crate::goals::{GoalResult, evaluate, needs_far_field};
use crate::job::{Plan, build};
use crate::run::{Solved, solve};
use crate::trust::{self, AverageGain, Convergence, ConvergenceSettings, EnergyBalance};

/// Everything checked for one analysis.
#[derive(Clone, Debug, Serialize)]
pub struct Verification {
    /// The analysis id.
    pub analysis: String,
    /// The engine.
    pub engine: EngineInfo,
    /// One per goal on this analysis.
    pub goals: Vec<GoalResult>,
    /// Energy balance at the centre frequency, if it applies.
    pub energy_balance: Option<EnergyBalance>,
    /// The Average Gain Test at the centre frequency, if it applies.
    pub average_gain: Option<AverageGain>,
    /// The convergence check, or why it couldn't run.
    pub convergence: Result<Convergence, String>,
}

/// Why verification couldn't run.
#[derive(Debug)]
pub enum VerifyError {
    /// The model can't be turned into a job.
    Plan(Vec<Diagnostic>),
    /// The engine failed.
    Engine(EngineError),
}

impl From<EngineError> for VerifyError {
    fn from(e: EngineError) -> Self {
        VerifyError::Engine(e)
    }
}

fn run(
    engine: &dyn Engine,
    cache: Option<&Cache>,
    job: &SolveJob,
    progress: &(dyn Fn() + Sync),
) -> Result<Solved, EngineError> {
    let ctl = JobControl::new(|_| progress());
    solve(engine, cache, job, &ctl)
}

fn full_grid(ground: JobGround) -> FarFieldRequest {
    FarFieldRequest {
        theta_step: 5f64.to_radians(),
        phi_step: 5f64.to_radians(),
        upper_hemisphere: ground != JobGround::FreeSpace,
    }
}

/// What to verify: a design, its mesh and one of its analyses.
#[derive(Clone, Copy)]
pub struct Subject<'a> {
    /// The resolved design.
    pub model: &'a Model,
    /// Its mesh.
    pub mesh: &'a Mesh,
    /// The analysis (a sweep).
    pub analysis: &'a Analysis,
}

/// Solve the subject's analysis, evaluate `goals` on it, and run the trust
/// checks. `progress` is called once per solved or cached frequency.
pub fn verify(
    engine: &dyn Engine,
    cache: Option<&Cache>,
    subject: Subject<'_>,
    goals: &[&Goal],
    settings: ConvergenceSettings,
    progress: &(dyn Fn() + Sync),
) -> Result<Verification, VerifyError> {
    let Subject {
        model,
        mesh,
        analysis,
    } = subject;
    let mut plan: Plan = build(model, mesh, analysis).map_err(VerifyError::Plan)?;
    if plan.job.outputs.far_field.is_none() && goals.iter().any(|g| needs_far_field(&g.metric)) {
        plan.job.outputs.far_field = Some(full_grid(plan.job.ground));
    }
    let main = run(engine, cache, &plan.job, progress)?;

    let z0_of = |port: &Option<String>| {
        let id = port.as_deref()?;
        plan.job
            .excitations
            .iter()
            .position(|e| e.id == id)
            .map(|i| plan.z0[i])
    };
    let goal_results = goals
        .iter()
        .map(|g| evaluate(g, &main.results, z0_of(&g.port)))
        .collect();

    // Energy balance and the Average Gain Test at the centre frequency,
    // with a full 5-degree far field.
    let freqs = &plan.job.frequencies;
    let centre = freqs[freqs.len() / 2];
    let mut trust_job = plan.job.at(vec![centre]);
    trust_job.outputs.far_field = Some(full_grid(plan.job.ground));
    let tj = run(engine, cache, &trust_job, progress)?;
    let (energy_balance, average_gain) = match tj.results.first() {
        Some(r) => (
            trust::energy_balance(r, &plan.job.ground),
            trust::average_gain(r, &plan.job.ground),
        ),
        None => (None, None),
    };

    // Convergence: the band edges and centre on a mesh `factor` times denser.
    let rep = trust::representative(freqs);
    let coarse_job = plan.job.at(rep.clone());
    let convergence = (|| -> Result<Convergence, String> {
        let fine_model = trust::refined(model, settings.factor);
        let (fine_mesh, mut d) = sommerfeld_mesh::mesh(&fine_model);
        d.extend(sommerfeld_mesh::check(
            &fine_model,
            &fine_mesh,
            &engine.capabilities(),
        ));
        if let Some(e) = d
            .iter()
            .find(|d| d.severity == sommerfeld_model::Severity::Error)
        {
            return Err(format!(
                "the {}x denser mesh fails its checks: {}",
                settings.factor, e.message
            ));
        }
        let fine_plan = build(&fine_model, &fine_mesh, analysis)
            .map_err(|e| e.first().map_or(String::new(), |d| d.message.clone()))?;
        let mut fine_job = fine_plan.job.at(rep.clone());
        fine_job.outputs = coarse_job.outputs;
        let coarse = run(engine, cache, &coarse_job, progress).map_err(|e| e.to_string())?;
        let fine = run(engine, cache, &fine_job, progress).map_err(|e| e.to_string())?;
        Ok(trust::compare(
            &coarse.results,
            &fine.results,
            [coarse_job.segment_count(), fine_job.segment_count()],
            settings,
        ))
    })();

    Ok(Verification {
        analysis: analysis.id.clone(),
        engine: main.engine,
        goals: goal_results,
        energy_balance,
        average_gain,
        convergence,
    })
}
