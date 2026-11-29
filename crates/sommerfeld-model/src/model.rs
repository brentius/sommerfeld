// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! The resolved model: every expression evaluated, every transform applied,
//! all values in SI units (metres, hertz, radians, ohms, ...).
//!
//! This is what `sommerfeld resolve --json` prints, so field names are part of
//! the CLI's output contract.

use serde::Serialize;

use crate::geom::{Path, Vec3};
use crate::span::Span;
use crate::units::C0;

/// A fully resolved design.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Model {
    /// The file's format version, as written (for example `"0.1"`).
    pub format_version: String,
    /// The `[design]` table.
    pub design: Design,
    /// Parameters, in file order.
    pub params: Vec<Param>,
    /// Named points, in file order.
    pub points: Vec<Point>,
    /// Wires, arcs and helices after transforms: the file's elements in file
    /// order, then the copies transforms made, in the order they were made.
    pub elements: Vec<Element>,
    /// Ports.
    pub sources: Vec<Source>,
    /// Lumped and distributed loads.
    pub loads: Vec<Load>,
    /// Transmission lines.
    pub tlines: Vec<Tline>,
    /// The ground.
    pub ground: Ground,
    /// Meshing settings.
    pub mesh: MeshSettings,
    /// Analyses.
    pub analyses: Vec<Analysis>,
    /// Goals.
    pub goals: Vec<Goal>,
    /// Reserved features the file uses (surfaces, dielectrics, insulation, ...).
    pub reserved: Vec<Reserved>,
}

impl Model {
    /// The highest frequency any analysis uses, or the design frequency if
    /// there are no sweeps. Meshing and the model checks work at this frequency.
    pub fn f_max(&self) -> f64 {
        self.analyses
            .iter()
            .filter_map(|a| a.sweep.as_ref().map(|s| s.to.max(s.from)))
            .fold(None, |m: Option<f64>, f| Some(m.map_or(f, |m| m.max(f))))
            .unwrap_or(self.design.frequency)
    }

    /// The wavelength at [`Model::f_max`], in metres.
    pub fn lambda_min(&self) -> f64 {
        C0 / self.f_max()
    }

    /// The element with id `id`.
    pub fn element(&self, id: &str) -> Option<(usize, &Element)> {
        self.elements.iter().enumerate().find(|(_, e)| e.id == id)
    }
}

/// The `[design]` table.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Design {
    /// Free-text name.
    pub name: Option<String>,
    /// Free-text description.
    pub description: Option<String>,
    /// Design frequency in Hz.
    pub frequency: f64,
    /// Wavelength at the design frequency in metres (the built-in `lambda`).
    pub lambda: f64,
    /// The default length unit for bare numbers (for example `"mm"`).
    pub units: &'static str,
    /// Default port reference impedance in ohms.
    pub z0: f64,
    /// Tags.
    pub tags: Vec<String>,
}

/// A resolved parameter.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Param {
    /// The name.
    pub name: String,
    /// The value in SI.
    pub value: f64,
    /// The value's dimension, readable (for example `"length"`).
    pub dimension: String,
    /// Lower bound (SI), if given.
    pub min: Option<f64>,
    /// Upper bound (SI), if given.
    pub max: Option<f64>,
    /// Whether the optimizer may vary it.
    pub vary: bool,
    /// Slider or optimizer step (SI), if given.
    pub step: Option<f64>,
    /// Free-text documentation.
    pub doc: Option<String>,
    /// Where the parameter is defined.
    #[serde(skip)]
    pub span: Span,
    /// The dimension itself.
    #[serde(skip)]
    pub dim: crate::units::Dim,
}

/// A resolved named point.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Point {
    /// The name (referenced as `@name`).
    pub name: String,
    /// Position in metres.
    pub position: Vec3,
    /// Where the point is defined.
    #[serde(skip)]
    pub span: Span,
}

/// The kind of geometry element.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ElementKind {
    /// `[[wire]]`
    Wire,
    /// `[[arc]]`
    Arc,
    /// `[[helix]]`
    Helix,
}

impl ElementKind {
    /// The table name.
    pub fn as_str(self) -> &'static str {
        match self {
            ElementKind::Wire => "wire",
            ElementKind::Arc => "arc",
            ElementKind::Helix => "helix",
        }
    }
}

/// A wire, arc or helix, in absolute coordinates.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Element {
    /// The id. Copies made by transforms are named `base#2`, `base#3`, ...
    pub id: String,
    /// Wire, arc or helix.
    pub kind: ElementKind,
    /// The geometry.
    pub path: Path,
    /// Wire radius in metres.
    pub radius: f64,
    /// Conductor.
    pub material: Material,
    /// A fixed segment count, or `None` for automatic segmentation.
    pub segments: Option<u32>,
    /// Insulation (reserved; no v0.1 engine supports it).
    pub insulation: Option<Insulation>,
    /// For a copy, the id of the element it was copied from.
    pub copy_of: Option<String>,
    /// The element's `id` value in the file (for copies, the original's).
    #[serde(skip)]
    pub span: Span,
    /// The spans of the values defining the two ends (`from` and `to` for wires).
    #[serde(skip)]
    pub end_spans: [Span; 2],
}

impl Element {
    /// The part of the id before any `#`: copies share the base of their original.
    pub fn base(&self) -> &str {
        self.id.split('#').next().unwrap_or(&self.id)
    }
}

/// A conductor material.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Material {
    /// The library name, or `"custom"`.
    pub name: String,
    /// Conductivity in S/m; `None` for a perfect conductor.
    pub conductivity: Option<f64>,
}

/// Wire insulation (reserved).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Insulation {
    /// Thickness in metres.
    pub thickness: f64,
    /// Relative permittivity.
    pub eps_r: f64,
}

/// Where on an element a source or load sits.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Placement {
    /// The first segment.
    Start,
    /// The last segment.
    End,
    /// The middle segment.
    Center,
    /// The segment at this fraction of the length, 0 to 1.
    Fraction(f64),
    /// The segment at this distance from the start, in metres.
    Distance(f64),
    /// Spread over every segment of the element (loads only).
    Distributed,
}

/// A port.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Source {
    /// The id.
    pub id: String,
    /// The element it is on.
    pub element: String,
    /// Where on the element.
    pub at: Placement,
    /// Source kind; v0.1 has only `"voltage"`.
    pub kind: String,
    /// Reference impedance in ohms.
    pub z0: f64,
    /// Amplitude in volts.
    pub amplitude: f64,
    /// Phase in radians.
    pub phase: f64,
    /// Where it is defined.
    #[serde(skip)]
    pub span: Span,
    /// The span of its `at` value.
    #[serde(skip)]
    pub at_span: Span,
}

/// A load's electrical value.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LoadValue {
    /// R, L and C in series; missing parts are absent (a short for R and L, no capacitor for C).
    SeriesRlc {
        /// Resistance in ohms.
        r: Option<f64>,
        /// Inductance in henries.
        l: Option<f64>,
        /// Capacitance in farads.
        c: Option<f64>,
    },
    /// R, L and C in parallel; missing parts are absent (open).
    ParallelRlc {
        /// Resistance in ohms.
        r: Option<f64>,
        /// Inductance in henries.
        l: Option<f64>,
        /// Capacitance in farads.
        c: Option<f64>,
    },
    /// A fixed impedance `r + j x`, in ohms.
    Impedance {
        /// Resistance.
        r: f64,
        /// Reactance.
        x: f64,
    },
}

/// A load.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Load {
    /// The id.
    pub id: String,
    /// The element it is on.
    pub element: String,
    /// Where on the element.
    pub at: Placement,
    /// The value.
    pub value: LoadValue,
    /// Where it is defined.
    #[serde(skip)]
    pub span: Span,
    /// The span of its `at` value.
    #[serde(skip)]
    pub at_span: Span,
}

/// One end of a transmission line.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TlineEnd {
    /// At a port's segment.
    Port {
        /// The source id.
        id: String,
    },
    /// At a segment of an element.
    Segment {
        /// The element id.
        element: String,
        /// Where on it.
        at: Placement,
    },
}

/// A transmission line.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Tline {
    /// The id.
    pub id: String,
    /// First end.
    pub from: TlineEnd,
    /// Second end.
    pub to: TlineEnd,
    /// Characteristic impedance in ohms.
    pub z0: f64,
    /// Physical length in metres.
    pub length: f64,
    /// Velocity factor, 0 to 1.
    pub velocity_factor: f64,
    /// Whether the line is crossed (the conductors swap, reversing the phase).
    pub crossed: bool,
    /// Where it is defined.
    #[serde(skip)]
    pub span: Span,
}

/// The kind of ground.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GroundKind {
    /// No ground.
    FreeSpace,
    /// A perfectly conducting plane at z = 0.
    Perfect,
    /// Real (lossy) ground at z = 0.
    Real,
}

/// How a real ground is modelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GroundModel {
    /// Exact Sommerfeld integrals (slow, accurate near the ground).
    Sommerfeld,
    /// The reflection-coefficient approximation (fast, poor near the ground).
    Reflection,
}

/// The ground.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Ground {
    /// Free space, perfect or real.
    pub kind: GroundKind,
    /// For real ground, the model.
    pub model: Option<GroundModel>,
    /// For real ground, relative permittivity.
    pub eps_r: Option<f64>,
    /// For real ground, conductivity in S/m.
    pub sigma: Option<f64>,
    /// The preset used, if any.
    pub preset: Option<String>,
    /// Where it is defined, if the file has a `[ground]` table.
    #[serde(skip)]
    pub span: Option<Span>,
}

/// A segmentation density: segments per wavelength at the highest frequency.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Density {
    /// As written (`"standard"`, `"lambda/40"`).
    pub name: String,
    /// Segments per wavelength.
    pub per_wavelength: f64,
}

/// The `[mesh]` table.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MeshSettings {
    /// The global density.
    pub density: Density,
    /// Per-element overrides: (element id or base id, density).
    pub overrides: Vec<(String, Density)>,
}

/// The kind of analysis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisKind {
    /// A frequency sweep.
    Sweep,
    /// A parameter sweep (v0.2).
    ParamSweep,
    /// An optimization (v0.2).
    Optimize,
    /// A convergence check (M3).
    Convergence,
}

/// A frequency range.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Sweep {
    /// Start, Hz.
    pub from: f64,
    /// End, Hz.
    pub to: f64,
    /// Number of points.
    pub points: u32,
}

/// Far-field sampling.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FarField {
    /// Theta step, radians.
    pub theta_step: f64,
    /// Phi step, radians.
    pub phi_step: f64,
}

/// An analysis.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Analysis {
    /// The id.
    pub id: String,
    /// The kind.
    pub kind: AnalysisKind,
    /// The frequency range, for sweeps.
    pub sweep: Option<Sweep>,
    /// Requested outputs.
    pub outputs: Vec<String>,
    /// Far-field sampling, if requested.
    pub far_field: Option<FarField>,
    /// For a convergence analysis, what it checks.
    pub convergence: Option<ConvergenceSpec>,
    /// Where it is defined.
    #[serde(skip)]
    pub span: Span,
}

/// A convergence analysis: re-solve the sweep `of` on a mesh `factor` times denser.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ConvergenceSpec {
    /// The sweep it checks.
    pub of: String,
    /// The density factor (2 by default).
    pub factor: f64,
    /// Where `of` is written.
    #[serde(skip)]
    pub of_span: Span,
}

/// A goal.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Goal {
    /// The analysis it applies to.
    pub analysis: String,
    /// The metric (for example `"swr"`).
    pub metric: String,
    /// The port, if the metric needs one.
    pub port: Option<String>,
    /// Comparison: `<=`, `>=`, `<`, `>` or `==`.
    pub op: String,
    /// The target, in SI.
    pub value: f64,
    /// Weight for the optimizer.
    pub weight: f64,
    /// A sub-band `[from, to]` in Hz, if given.
    pub band: Option<[f64; 2]>,
    /// How values across the band are combined: `"worst"` (every frequency
    /// must meet the goal) or `"mean"`.
    pub reduce: String,
    /// For `==`: the allowed difference (SI); default 1% of the target.
    pub tolerance: Option<f64>,
    /// Where it is defined.
    #[serde(skip)]
    pub span: Span,
}

/// A reserved feature used by the file.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Reserved {
    /// What it is, for example `"surface"`, `"dielectric"`, `"insulation"`.
    pub feature: String,
    /// The id of the thing using it, if it has one.
    pub id: Option<String>,
    /// Where.
    #[serde(skip)]
    pub span: Span,
}
