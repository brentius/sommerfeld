// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! The `Engine` trait, the solve job and result types, and engine capabilities
//! (spec section 4.2). This crate contains no solver code.
//!
//! A [`SolveJob`] is engine-neutral: straight segments in SI units, ports,
//! loads, transmission lines, ground and frequencies. An engine solves it and
//! streams one [`FrequencyResult`] per frequency through [`JobControl`].
//! Results hold **raw** engine outputs only (port voltage and current, segment
//! currents, complex far field, power budget). Derived metrics such as
//! impedance, SWR and gain are computed in `sommerfeld-analysis`.

mod complex;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

pub use complex::C64;

/// A point in metres.
pub type Vec3 = [f64; 3];

/// What an engine can model, beyond plain thin wires (spec sections 3.2 and 4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Capabilities {
    /// The engine's short name, for messages (for example `"NEC-2"`).
    pub name: &'static str,
    /// `[[surface]]` patches and plates.
    pub surfaces: bool,
    /// `[[dielectric]]` substrates and radomes.
    pub dielectrics: bool,
    /// Wire `insulation`.
    pub insulated_wires: bool,
    /// Wires below real ground (buried radials).
    pub buried_wires: bool,
    /// Transmission-line `loss`.
    pub lossy_tlines: bool,
}

impl Capabilities {
    /// Whether the engine supports the reserved feature named as in
    /// `sommerfeld_model::model::Reserved::feature`.
    pub fn supports(&self, feature: &str) -> bool {
        match feature {
            "surface" => self.surfaces,
            "dielectric" => self.dielectrics,
            "insulation" => self.insulated_wires,
            "buried wire" => self.buried_wires,
            "tline loss" => self.lossy_tlines,
            _ => false,
        }
    }
}

/// Which engine produced a result, for provenance and the cache key.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EngineInfo {
    /// Stable id, for example `"nec2c"`.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Version string as the engine reports it.
    pub version: String,
    /// A hash of the engine build (for nec2c, of the binary).
    pub build: String,
}

/// A straight wire of equal segments. Segments are numbered across all wires
/// in job order, from 0.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JobWire {
    /// Group number (shared by the pieces of one model element), from 1.
    pub tag: u32,
    /// First end, metres.
    pub start: Vec3,
    /// Second end, metres.
    pub end: Vec3,
    /// Number of equal segments.
    pub segments: u32,
    /// Wire radius, metres.
    pub radius: f64,
}

/// The ground under the structure (the plane z = 0).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JobGround {
    /// No ground.
    FreeSpace,
    /// A perfect conductor.
    Perfect,
    /// Real ground.
    Real {
        /// Exact Sommerfeld integrals (`true`) or the reflection-coefficient approximation.
        sommerfeld: bool,
        /// Relative permittivity.
        eps_r: f64,
        /// Conductivity, S/m.
        sigma: f64,
    },
}

/// A voltage source on one segment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Excitation {
    /// The port id.
    pub id: String,
    /// The segment, numbered from 0 across the job.
    pub segment: usize,
    /// Source voltage, volts.
    pub voltage: C64,
}

/// A load's value. Absent parts are `None`: in series, a missing R or L is a
/// short and a missing C is no capacitor; in parallel, a missing part is open.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LoadKind {
    /// Series R, L, C on each segment of the range.
    SeriesRlc {
        /// Ohms.
        r: Option<f64>,
        /// Henries.
        l: Option<f64>,
        /// Farads.
        c: Option<f64>,
    },
    /// Parallel R, L, C on each segment of the range.
    ParallelRlc {
        /// Ohms.
        r: Option<f64>,
        /// Henries.
        l: Option<f64>,
        /// Farads.
        c: Option<f64>,
    },
    /// A fixed impedance on each segment of the range.
    Impedance {
        /// Resistance, ohms.
        r: f64,
        /// Reactance, ohms.
        x: f64,
    },
    /// Finite wire conductivity over the range, S/m.
    Conductivity {
        /// Conductivity, S/m.
        sigma: f64,
    },
}

/// A load over a range of segments.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JobLoad {
    /// The load (or wire, for conductivity) id.
    pub id: String,
    /// First segment, from 0.
    pub first: usize,
    /// Last segment, from 0, inclusive.
    pub last: usize,
    /// The value.
    pub kind: LoadKind,
}

/// A lossless transmission line between two segments.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JobTline {
    /// The id.
    pub id: String,
    /// Segment at one end, from 0.
    pub a: usize,
    /// Segment at the other end, from 0.
    pub b: usize,
    /// Characteristic impedance, ohms.
    pub z0: f64,
    /// Electrical length in metres of free space (physical length / velocity factor).
    pub length: f64,
    /// A crossed (phase-reversing) line, as in log-periodic feeds.
    #[serde(default)]
    pub crossed: bool,
}

/// A far-field grid.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FarFieldRequest {
    /// Theta step, radians. Theta runs from 0 (zenith).
    pub theta_step: f64,
    /// Phi step, radians. Phi runs from 0 up to (not including) 2 pi.
    pub phi_step: f64,
    /// Only theta from 0 to 90 degrees (over ground).
    pub upper_hemisphere: bool,
}

/// What to compute besides the port values.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OutputRequest {
    /// Segment currents.
    pub currents: bool,
    /// The far field, if wanted.
    pub far_field: Option<FarFieldRequest>,
}

/// Everything an engine needs to solve a model at a list of frequencies.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SolveJob {
    /// The geometry.
    pub wires: Vec<JobWire>,
    /// The ground.
    pub ground: JobGround,
    /// Voltage sources.
    pub excitations: Vec<Excitation>,
    /// Loads, including wire conductivity.
    pub loads: Vec<JobLoad>,
    /// Transmission lines.
    pub tlines: Vec<JobTline>,
    /// Frequencies, Hz.
    pub frequencies: Vec<f64>,
    /// Extra outputs.
    pub outputs: OutputRequest,
}

impl SolveJob {
    /// The total number of segments.
    pub fn segment_count(&self) -> usize {
        self.wires.iter().map(|w| w.segments as usize).sum()
    }

    /// The same job at other frequencies.
    pub fn at(&self, frequencies: Vec<f64>) -> SolveJob {
        SolveJob {
            frequencies,
            ..self.clone()
        }
    }
}

/// Raw values at one port.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PortResult {
    /// The port id.
    pub id: String,
    /// Source voltage, volts.
    pub voltage: C64,
    /// Current into the structure at the source, amps.
    pub current: C64,
}

/// One far-field sample: r times E, in volts, for the job's excitation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FarFieldPoint {
    /// Polar angle from the zenith, radians.
    pub theta: f64,
    /// Azimuth from +x, radians.
    pub phi: f64,
    /// r E_theta, volts.
    pub e_theta: C64,
    /// r E_phi, volts.
    pub e_phi: C64,
}

/// Power at one frequency, watts (raw engine values).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PowerBudget {
    /// Total power delivered by the sources.
    pub input: f64,
    /// Power dissipated in loads and finite wire conductivity.
    pub structure_loss: f64,
    /// Power dissipated in networks and transmission lines.
    pub network_loss: f64,
}

/// Raw results at one frequency.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrequencyResult {
    /// Frequency, Hz.
    pub frequency: f64,
    /// One entry per excitation, in job order.
    pub ports: Vec<PortResult>,
    /// Current at each segment centre, amps, if requested.
    pub currents: Option<Vec<C64>>,
    /// The far field, if requested.
    pub far_field: Option<Vec<FarFieldPoint>>,
    /// Power budget.
    pub power: PowerBudget,
}

/// The outcome of [`Engine::solve`]. Results themselves go through [`JobControl`].
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SolveSummary {
    /// The engine that solved it.
    pub engine: EngineInfo,
    /// Frequencies solved.
    pub solved: usize,
    /// Whether the job was cancelled before finishing.
    pub cancelled: bool,
}

/// Why a solve failed.
#[derive(Debug, Clone, PartialEq)]
pub enum EngineError {
    /// The job uses something the engine can't model.
    Unsupported(String),
    /// The engine failed on the job.
    Failed {
        /// The frequency it failed at, if known.
        frequency: Option<f64>,
        /// What happened, including the engine's own message if any.
        message: String,
    },
    /// The engine couldn't be started or talked to.
    Io(String),
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EngineError::Unsupported(m) => write!(f, "not supported by this engine: {m}"),
            EngineError::Failed {
                frequency: Some(fr),
                message,
            } => write!(f, "the engine failed at {} MHz: {message}", fr / 1e6),
            EngineError::Failed { message, .. } => write!(f, "the engine failed: {message}"),
            EngineError::Io(m) => write!(f, "couldn't run the engine: {m}"),
        }
    }
}

impl std::error::Error for EngineError {}

/// Cancellation and the result stream for one solve.
pub struct JobControl<'a> {
    cancelled: Arc<AtomicBool>,
    sink: Box<dyn Fn(FrequencyResult) + Send + Sync + 'a>,
}

impl<'a> JobControl<'a> {
    /// A control that passes each result to `sink`, possibly from several
    /// threads and not in frequency order.
    pub fn new(sink: impl Fn(FrequencyResult) + Send + Sync + 'a) -> Self {
        Self::with_cancel(Arc::new(AtomicBool::new(false)), sink)
    }

    /// Like [`JobControl::new`], cancelled when `flag` is set (so several
    /// controls, or another thread, can share one cancel switch).
    pub fn with_cancel(
        flag: Arc<AtomicBool>,
        sink: impl Fn(FrequencyResult) + Send + Sync + 'a,
    ) -> Self {
        JobControl {
            cancelled: flag,
            sink: Box::new(sink),
        }
    }

    /// The shared cancel flag.
    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.cancelled.clone()
    }

    /// Ask the engine to stop as soon as it can.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    /// Whether [`JobControl::cancel`] was called.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Deliver one result (called by engines).
    pub fn emit(&self, r: FrequencyResult) {
        (self.sink)(r);
    }
}

/// A field solver.
pub trait Engine: Send + Sync {
    /// Which engine this is.
    fn info(&self) -> EngineInfo;
    /// What it can model.
    fn capabilities(&self) -> Capabilities;
    /// Solve `job`, sending each frequency's result to `ctl` as it is ready.
    fn solve(&self, job: &SolveJob, ctl: &JobControl<'_>) -> Result<SolveSummary, EngineError>;
}
