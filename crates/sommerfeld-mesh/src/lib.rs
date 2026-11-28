// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Segmentation, junction detection and the model checks (spec sections 5 and 6.1).
//!
//! [`mesh`] turns a resolved [`Model`] into straight segments:
//! - The target segment length is wavelength / k at the highest analysis
//!   frequency, with k = 10, 20 or 40 for coarse, standard and fine.
//! - Wires with a centre source get an odd segment count.
//! - Segment counts at a junction are raised until adjacent lengths differ by
//!   at most a factor of 5.
//! - Parallel wires of equal length within 0.1 wavelength get the same count,
//!   so their segments line up.
//! - Element ends within 1e-6 wavelength are joined, and snapped to exactly
//!   the same coordinates.
//!
//! Every segment records which element it came from, so diagnostics can point
//! back to the file. [`check`] then runs the model checks on the result.

mod checks;

use serde::Serialize;
use sommerfeld_model::geom::{self, Vec3};
use sommerfeld_model::model::{Model, Placement, TlineEnd};
use sommerfeld_model::{Diagnostic, Span};

pub use checks::{Rules, check};

/// Elements whose ends are closer than this many wavelengths are joined.
pub const JUNCTION_TOLERANCE: f64 = 1e-6;
/// The largest allowed segment-length ratio across a junction.
pub const MAX_JUNCTION_RATIO: f64 = 5.0;
/// Parallel wires closer than this many wavelengths get lined-up segments.
pub const PARALLEL_ALIGN_DISTANCE: f64 = 0.1;

/// A segmented design.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Mesh {
    /// The frequency segmentation is based on, Hz.
    pub f_max: f64,
    /// The wavelength at `f_max`, metres.
    pub lambda_min: f64,
    /// The segmented elements, in model order (elements of zero length are left out).
    pub elements: Vec<ElementMesh>,
    /// All segments, element by element.
    pub segments: Vec<Segment>,
    /// Points where two or more element ends meet.
    pub junctions: Vec<Junction>,
    /// Where each source, load and transmission-line end sits.
    pub placements: Vec<Placed>,
    /// The number of distinct segment end points.
    pub node_count: usize,
}

/// One element's share of the mesh.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ElementMesh {
    /// The element id.
    pub id: String,
    /// Its index in `Model::elements`.
    pub model_index: usize,
    /// Index of its first segment in `Mesh::segments`.
    pub first_segment: usize,
    /// How many segments.
    pub segment_count: usize,
    /// Whether the count was chosen automatically (not fixed by `segments`).
    pub automatic: bool,
    /// Length along the element, metres.
    pub length: f64,
    /// Segments per wavelength that applied to it.
    pub per_wavelength: f64,
    /// The node at its start.
    pub start_node: usize,
    /// The node at its end.
    pub end_node: usize,
}

/// A straight segment.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Segment {
    /// Index into `Mesh::elements`.
    pub element: usize,
    /// First end, metres.
    pub start: Vec3,
    /// Second end, metres.
    pub end: Vec3,
    /// Wire radius, metres.
    pub radius: f64,
    /// Node numbers of the two ends.
    pub nodes: [usize; 2],
}

impl Segment {
    /// The segment's length.
    pub fn length(&self) -> f64 {
        geom::dist(self.start, self.end)
    }

    /// The segment's midpoint.
    pub fn center(&self) -> Vec3 {
        geom::scale(geom::add(self.start, self.end), 0.5)
    }
}

/// Which end of an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    /// Its start.
    Start,
    /// Its end.
    End,
}

/// A junction: two or more element ends at one point.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Junction {
    /// The node number.
    pub node: usize,
    /// Its position, metres.
    pub position: Vec3,
    /// The element ends meeting here: (index into `Mesh::elements`, which end).
    pub ends: Vec<(usize, End)>,
}

/// What is placed on a segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlacedKind {
    /// A source (port).
    Source,
    /// A load.
    Load,
    /// One end of a transmission line.
    Tline,
}

/// A source, load or transmission-line end placed on segments.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Placed {
    /// What it is.
    pub kind: PlacedKind,
    /// Its id.
    pub id: String,
    /// Index into `Mesh::elements`.
    pub element: usize,
    /// First segment it covers (index into `Mesh::segments`).
    pub first_segment: usize,
    /// Last segment it covers (the same as `first_segment` except for distributed loads).
    pub last_segment: usize,
    /// Where it is defined in the file.
    #[serde(skip)]
    pub span: Span,
}

struct Work {
    model_index: usize,
    ends: [Vec3; 2],
    length: f64,
    count: usize,
    automatic: bool,
    odd: bool,
    per_wavelength: f64,
    nodes: [usize; 2],
}

/// Segment `model`. Returns the mesh and any meshing diagnostics
/// (zero-length elements and impossible placements).
pub fn mesh(model: &Model) -> (Mesh, Vec<Diagnostic>) {
    let mut diags = Vec::new();
    let f_max = model.f_max();
    let lambda = model.lambda_min();
    let tol = JUNCTION_TOLERANCE * lambda;

    let center_fed: Vec<&str> = model
        .sources
        .iter()
        .filter(|s| s.at == Placement::Center)
        .map(|s| s.element.as_str())
        .collect();

    // 1. Elements with their lengths and densities.
    let mut work: Vec<Work> = Vec::new();
    for (mi, e) in model.elements.iter().enumerate() {
        let length = e.path.length();
        if length <= tol {
            diags.push(
                Diagnostic::error(
                    "zero-length",
                    format!("{} '{}' has zero length", e.kind.as_str(), e.id),
                )
                .at(e.span)
                .help("give its two ends different positions"),
            );
            continue;
        }
        let density = model
            .mesh
            .overrides
            .iter()
            .rev()
            .find(|(id, _)| *id == e.id)
            .or_else(|| {
                model
                    .mesh
                    .overrides
                    .iter()
                    .rev()
                    .find(|(id, _)| id == e.base())
            })
            .map_or(&model.mesh.density, |(_, d)| d);
        work.push(Work {
            model_index: mi,
            ends: e.path.ends(),
            length,
            count: 0,
            automatic: e.segments.is_none(),
            odd: center_fed.contains(&e.id.as_str()),
            per_wavelength: density.per_wavelength,
            nodes: [0; 2],
        });
    }

    // 2. Join ends within the tolerance (union-find over all element ends).
    let n_ends = work.len() * 2;
    let end_pos: Vec<Vec3> = work.iter().flat_map(|w| w.ends).collect();
    let pos = |k: usize| end_pos[k];
    let mut parent: Vec<usize> = (0..n_ends).collect();
    fn find(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    for a in 0..n_ends {
        for b in a + 1..n_ends {
            if geom::dist(pos(a), pos(b)) <= tol {
                let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
                if ra != rb {
                    parent[ra.max(rb)] = ra.min(rb);
                }
            }
        }
    }
    // Number the clusters in order of first appearance; snap to the first member.
    let mut cluster_node = vec![usize::MAX; n_ends];
    let mut node_pos: Vec<Vec3> = Vec::new();
    for k in 0..n_ends {
        let root = find(&mut parent, k);
        if cluster_node[root] == usize::MAX {
            cluster_node[root] = node_pos.len();
            node_pos.push(pos(root));
        }
        let node = cluster_node[root];
        work[k / 2].nodes[k % 2] = node;
    }
    for w in &mut work {
        w.ends = [node_pos[w.nodes[0]], node_pos[w.nodes[1]]];
    }

    // 3. Initial counts.
    for w in &mut work {
        let e = &model.elements[w.model_index];
        w.count = match e.segments {
            Some(n) => n as usize,
            None => {
                let n = (w.length * w.per_wavelength / lambda - 1e-9)
                    .ceil()
                    .max(1.0) as usize;
                if w.odd && n.is_multiple_of(2) {
                    n + 1
                } else {
                    n
                }
            }
        };
    }

    // 4. Line up close parallel wires and limit junction steps, until stable.
    let parallel_pairs = parallel_pairs(model, &work, lambda);
    for _ in 0..100 {
        let mut changed = false;
        for &(i, j) in &parallel_pairs {
            let n = work[i].count.max(work[j].count);
            for k in [i, j] {
                if work[k].count != n {
                    work[k].count = n;
                    changed = true;
                }
            }
            let need_odd = work[i].odd || work[j].odd;
            if need_odd && n.is_multiple_of(2) {
                work[i].count = n + 1;
                work[j].count = n + 1;
                changed = true;
            }
        }
        for node in 0..node_pos.len() {
            let attached: Vec<usize> = (0..work.len())
                .filter(|&k| work[k].nodes.contains(&node))
                .collect();
            if attached.len() < 2 {
                continue;
            }
            let seg = |w: &Work| w.length / w.count as f64;
            let shortest = attached
                .iter()
                .map(|&k| seg(&work[k]))
                .fold(f64::INFINITY, f64::min);
            for &k in &attached {
                if work[k].automatic && seg(&work[k]) > MAX_JUNCTION_RATIO * shortest * (1.0 + 1e-9)
                {
                    let mut n = (work[k].length / (MAX_JUNCTION_RATIO * shortest)).ceil() as usize;
                    if work[k].odd && n.is_multiple_of(2) {
                        n += 1;
                    }
                    if n > work[k].count {
                        work[k].count = n;
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }

    // 5. Generate segments.
    let mut node_count = node_pos.len();
    let mut elements = Vec::new();
    let mut segments = Vec::new();
    for (ei, w) in work.iter().enumerate() {
        let e = &model.elements[w.model_index];
        let first = segments.len();
        let mut prev_point = w.ends[0];
        let mut prev_node = w.nodes[0];
        for k in 1..=w.count {
            let (point, node) = if k == w.count {
                (w.ends[1], w.nodes[1])
            } else {
                node_count += 1;
                (e.path.point(k as f64 / w.count as f64), node_count - 1)
            };
            segments.push(Segment {
                element: ei,
                start: prev_point,
                end: point,
                radius: e.radius,
                nodes: [prev_node, node],
            });
            prev_point = point;
            prev_node = node;
        }
        elements.push(ElementMesh {
            id: e.id.clone(),
            model_index: w.model_index,
            first_segment: first,
            segment_count: w.count,
            automatic: w.automatic,
            length: w.length,
            per_wavelength: w.per_wavelength,
            start_node: w.nodes[0],
            end_node: w.nodes[1],
        });
    }

    // 6. Junctions.
    let mut junctions = Vec::new();
    for (node, &position) in node_pos.iter().enumerate() {
        let ends: Vec<(usize, End)> = elements
            .iter()
            .enumerate()
            .flat_map(|(ei, em)| {
                let mut v = Vec::new();
                if em.start_node == node {
                    v.push((ei, End::Start));
                }
                if em.end_node == node {
                    v.push((ei, End::End));
                }
                v
            })
            .collect();
        if ends.len() >= 2 {
            junctions.push(Junction {
                node,
                position,
                ends,
            });
        }
    }

    // 7. Placements.
    let mut placements = Vec::new();
    let mut place = |kind: PlacedKind,
                     id: &str,
                     element: &str,
                     at: Placement,
                     span: Span,
                     diags: &mut Vec<Diagnostic>| {
        let Some(ei) = elements.iter().position(|em| em.id == element) else {
            return; // a zero-length element, already reported
        };
        let em = &elements[ei];
        let n = em.segment_count;
        let index = |frac: f64| ((frac * n as f64).floor() as usize).min(n - 1);
        let (first, last) = match at {
            Placement::Start => (0, 0),
            Placement::End => (n - 1, n - 1),
            Placement::Center => (n / 2, n / 2),
            Placement::Fraction(f) => (index(f), index(f)),
            Placement::Distance(d) => {
                if d > em.length * (1.0 + 1e-9) {
                    diags.push(
                        Diagnostic::error(
                            "bad-placement",
                            format!(
                                "'{id}' is placed {:.4} m along '{element}', which is only {:.4} m long",
                                d, em.length
                            ),
                        )
                        .at(span),
                    );
                    return;
                }
                (index(d / em.length), index(d / em.length))
            }
            Placement::Distributed => (0, n - 1),
        };
        placements.push(Placed {
            kind,
            id: id.to_string(),
            element: ei,
            first_segment: em.first_segment + first,
            last_segment: em.first_segment + last,
            span,
        });
    };
    for s in &model.sources {
        place(
            PlacedKind::Source,
            &s.id,
            &s.element,
            s.at,
            s.at_span,
            &mut diags,
        );
    }
    for l in &model.loads {
        place(
            PlacedKind::Load,
            &l.id,
            &l.element,
            l.at,
            l.at_span,
            &mut diags,
        );
    }
    for t in &model.tlines {
        for end in [&t.from, &t.to] {
            if let TlineEnd::Segment { element, at } = end {
                place(PlacedKind::Tline, &t.id, element, *at, t.span, &mut diags);
            }
        }
    }

    (
        Mesh {
            f_max,
            lambda_min: lambda,
            elements,
            segments,
            junctions,
            placements,
            node_count,
        },
        diags,
    )
}

/// Pairs of automatic straight wires that are parallel, of equal length,
/// side by side with aligned ends, and within [`PARALLEL_ALIGN_DISTANCE`].
fn parallel_pairs(model: &Model, work: &[Work], lambda: f64) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for i in 0..work.len() {
        for j in i + 1..work.len() {
            let (a, b) = (&work[i], &work[j]);
            if !a.automatic || !b.automatic {
                continue;
            }
            if !model.elements[a.model_index].path.is_line()
                || !model.elements[b.model_index].path.is_line()
            {
                continue;
            }
            if let Some(s) = line_pair(a.ends, b.ends)
                && s.parallel
                && s.aligned
                && s.spacing < PARALLEL_ALIGN_DISTANCE * lambda
            {
                out.push((i, j));
            }
        }
    }
    out
}

/// How two straight wires lie relative to each other.
pub(crate) struct LinePair {
    /// Within about 1 degree of parallel.
    pub parallel: bool,
    /// Distance between the two lines (meaningful when parallel).
    pub spacing: f64,
    /// Equal length, with ends side by side.
    pub aligned: bool,
    /// Length of the overlap of their projections onto the first wire.
    pub overlap: f64,
}

pub(crate) fn line_pair(a: [Vec3; 2], b: [Vec3; 2]) -> Option<LinePair> {
    let la = geom::dist(a[0], a[1]);
    let lb = geom::dist(b[0], b[1]);
    let da = geom::normalize(geom::sub(a[1], a[0]))?;
    let db = geom::normalize(geom::sub(b[1], b[0]))?;
    let parallel = geom::dot(da, db).abs() > 0.9998;
    let off = geom::sub(b[0], a[0]);
    let spacing = geom::norm(geom::cross(off, da));
    let t0 = geom::dot(geom::sub(b[0], a[0]), da);
    let t1 = geom::dot(geom::sub(b[1], a[0]), da);
    let (lo, hi) = (t0.min(t1), t0.max(t1));
    let overlap = (hi.min(la) - lo.max(0.0)).max(0.0);
    let eps = 1e-6 * la.max(lb);
    let aligned = parallel && (la - lb).abs() <= eps && lo.abs() <= eps && (hi - la).abs() <= eps;
    Some(LinePair {
        parallel,
        spacing,
        aligned,
        overlap,
    })
}
