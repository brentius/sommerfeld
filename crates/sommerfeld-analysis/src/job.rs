// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Building a [`SolveJob`] from a resolved model, its mesh and one analysis.

use sommerfeld_engine::{
    C64, Excitation, FarFieldRequest, JobGround, JobLoad, JobTline, JobWire, LoadKind,
    OutputRequest, SolveJob,
};
use sommerfeld_mesh::{Mesh, PlacedKind};
use sommerfeld_model::model::{
    Analysis, AnalysisKind, GroundKind, GroundModel, LoadValue, Model, Placement, TlineEnd,
};
use sommerfeld_model::{Diagnostic, Span};

/// A job ready to solve, with what it came from.
#[derive(Clone, Debug)]
pub struct Plan {
    /// The analysis id.
    pub analysis: String,
    /// The job.
    pub job: SolveJob,
    /// Reference impedance of each excitation, ohms, in job order.
    pub z0: Vec<f64>,
}

/// The frequencies of a sweep: `points` evenly spaced values from `from` to `to`.
pub fn sweep_frequencies(from: f64, to: f64, points: u32) -> Vec<f64> {
    if points <= 1 {
        return vec![from];
    }
    let n = points as usize;
    (0..n)
        .map(|i| {
            if i == n - 1 {
                to
            } else {
                from + (to - from) * i as f64 / (n - 1) as f64
            }
        })
        .collect()
}

/// Choose the analysis to run: `requested` by id, or the only sweep, or the
/// first sweep.
pub fn pick_analysis<'m>(
    model: &'m Model,
    requested: Option<&str>,
) -> Result<&'m Analysis, Diagnostic> {
    if let Some(id) = requested {
        return model.analyses.iter().find(|a| a.id == id).ok_or_else(|| {
            let ids: Vec<&str> = model.analyses.iter().map(|a| a.id.as_str()).collect();
            Diagnostic::error("unknown-reference", format!("no analysis with id '{id}'")).help(
                if ids.is_empty() {
                    "the design has no [[analysis]]".to_string()
                } else {
                    format!("analyses in this design: {}", ids.join(", "))
                },
            )
        });
    }
    model
        .analyses
        .iter()
        .find(|a| a.kind == AnalysisKind::Sweep)
        .ok_or_else(|| {
            Diagnostic::error("missing-key", "the design has no sweep to solve")
                .help("add an [[analysis]] with kind = \"sweep\", from, to and points")
        })
}

fn unsupported(msg: impl Into<String>, span: Span) -> Diagnostic {
    Diagnostic::error("unsupported-feature", msg).at(span)
}

fn placed<'m>(
    mesh: &'m Mesh,
    kind: PlacedKind,
    id: &'m str,
) -> impl Iterator<Item = &'m sommerfeld_mesh::Placed> {
    mesh.placements
        .iter()
        .filter(move |p| p.kind == kind && p.id == id)
}

/// Build the job for `analysis`. The model must have passed the model checks.
pub fn build(model: &Model, mesh: &Mesh, analysis: &Analysis) -> Result<Plan, Vec<Diagnostic>> {
    let mut errors = Vec::new();
    let Some(sweep) = &analysis.sweep else {
        return Err(vec![unsupported(
            format!(
                "'{}' is not a sweep; only sweeps can be solved so far",
                analysis.id
            ),
            analysis.span,
        )]);
    };
    if model.sources.is_empty() {
        return Err(vec![
            Diagnostic::error(
                "missing-key",
                "nothing to solve: the design has no [[source]]",
            )
            .help("add a [[source]] with id, wire and at"),
        ]);
    }

    // Geometry: straight elements are one wire; curves are one wire per chord.
    let mut wires = Vec::new();
    for (ei, em) in mesh.elements.iter().enumerate() {
        let tag = ei as u32 + 1;
        let segs = &mesh.segments[em.first_segment..em.first_segment + em.segment_count];
        let e = &model.elements[em.model_index];
        if e.path.is_line() {
            wires.push(JobWire {
                tag,
                start: segs[0].start,
                end: segs[segs.len() - 1].end,
                segments: em.segment_count as u32,
                radius: e.radius,
            });
        } else {
            wires.extend(segs.iter().map(|s| JobWire {
                tag,
                start: s.start,
                end: s.end,
                segments: 1,
                radius: e.radius,
            }));
        }
    }

    let mut loads = Vec::new();
    for em in &mesh.elements {
        if let Some(sigma) = model.elements[em.model_index].material.conductivity {
            loads.push(JobLoad {
                id: em.id.clone(),
                first: em.first_segment,
                last: em.first_segment + em.segment_count - 1,
                kind: LoadKind::Conductivity { sigma },
            });
        }
    }

    let mut excitations = Vec::new();
    let mut z0 = Vec::new();
    for s in &model.sources {
        let Some(p) = placed(mesh, PlacedKind::Source, &s.id).next() else {
            continue;
        };
        excitations.push(Excitation {
            id: s.id.clone(),
            segment: p.first_segment,
            voltage: C64::from_polar(s.amplitude, s.phase),
        });
        z0.push(s.z0);
    }

    for l in &model.loads {
        if l.at == Placement::Distributed {
            errors.push(unsupported(
                format!(
                    "distributed load '{}' can't be solved yet; place it on one segment",
                    l.id
                ),
                l.at_span,
            ));
            continue;
        }
        let Some(p) = placed(mesh, PlacedKind::Load, &l.id).next() else {
            continue;
        };
        let kind = match l.value {
            LoadValue::SeriesRlc { r, l, c } => LoadKind::SeriesRlc { r, l, c },
            LoadValue::ParallelRlc { r, l, c } => LoadKind::ParallelRlc { r, l, c },
            LoadValue::Impedance { r, x } => LoadKind::Impedance { r, x },
        };
        loads.push(JobLoad {
            id: l.id.clone(),
            first: p.first_segment,
            last: p.last_segment,
            kind,
        });
    }

    let mut tlines = Vec::new();
    for t in &model.tlines {
        let mut segment_ends = placed(mesh, PlacedKind::Tline, &t.id).map(|p| p.first_segment);
        let mut end = |e: &TlineEnd| match e {
            TlineEnd::Port { id } => excitations.iter().find(|x| x.id == *id).map(|x| x.segment),
            TlineEnd::Segment { .. } => segment_ends.next(),
        };
        let (Some(a), Some(b)) = (end(&t.from), end(&t.to)) else {
            continue;
        };
        tlines.push(JobTline {
            id: t.id.clone(),
            a,
            b,
            z0: t.z0,
            length: t.length / t.velocity_factor,
            crossed: t.crossed,
        });
    }

    let ground = match model.ground.kind {
        GroundKind::FreeSpace => JobGround::FreeSpace,
        GroundKind::Perfect => JobGround::Perfect,
        GroundKind::Real => JobGround::Real {
            sommerfeld: model.ground.model != Some(GroundModel::Reflection),
            eps_r: model.ground.eps_r.unwrap_or(1.0),
            sigma: model.ground.sigma.unwrap_or(0.0),
        },
    };

    let wants = |o: &str| analysis.outputs.iter().any(|x| x == o);
    let outputs = OutputRequest {
        currents: wants("currents"),
        far_field: wants("far_field").then(|| {
            let deg5 = 5f64.to_radians();
            let ff = analysis.far_field.as_ref();
            FarFieldRequest {
                theta_step: ff.map_or(deg5, |f| f.theta_step),
                phi_step: ff.map_or(deg5, |f| f.phi_step),
                upper_hemisphere: ground != JobGround::FreeSpace,
            }
        }),
    };

    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(Plan {
        analysis: analysis.id.clone(),
        job: SolveJob {
            wires,
            ground,
            excitations,
            loads,
            tlines,
            frequencies: sweep_frequencies(sweep.from, sweep.to, sweep.points),
            outputs,
        },
        z0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sweep_points_hit_both_ends_exactly() {
        let f = sweep_frequencies(902e6, 928e6, 27);
        assert_eq!(f.len(), 27);
        assert_eq!(f[0], 902e6);
        assert_eq!(f[26], 928e6);
        assert!((f[1] - 903e6).abs() < 1e-3);
        assert_eq!(sweep_frequencies(1e6, 2e6, 1), vec![1e6]);
    }
}
