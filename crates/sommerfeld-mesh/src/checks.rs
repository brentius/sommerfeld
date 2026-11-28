// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! The model checks (spec section 6.1). Thresholds are in [`Rules`]; they are
//! documented, with the reason for each, in `docs/user/checks.md`.

use std::collections::HashSet;

use sommerfeld_engine::Capabilities;
use sommerfeld_model::geom::{self, Vec3};
use sommerfeld_model::model::{GroundKind, GroundModel, Model, Placement};
use sommerfeld_model::units::fmt_sig;
use sommerfeld_model::{Diagnostic, Span};

use crate::{JUNCTION_TOLERANCE, Mesh, PlacedKind, line_pair};

/// The thresholds the checks use. Lengths are in wavelengths at the highest frequency.
#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    /// A segment longer than this is an error.
    pub segment_error: f64,
    /// A segment longer than this is a warning.
    pub segment_warning: f64,
    /// A segment shorter than this is a warning.
    pub segment_short: f64,
    /// Segment length / radius below this is an error.
    pub thin_wire_error: f64,
    /// Segment length / radius below this is a warning.
    pub thin_wire_warning: f64,
    /// 2 pi radius / wavelength above this is a warning.
    pub thick_wire: f64,
    /// Adjacent segment-length ratio at a junction above this is a warning.
    pub junction_ratio: f64,
    /// Radius ratio at a junction above this is a warning (any mismatch is info).
    pub radius_ratio: f64,
    /// Unjoined ends closer than this are a near miss.
    pub near_miss: f64,
    /// Parallel wires closer than this many radii are a warning.
    pub parallel_radii: f64,
    /// Height above real ground below which Sommerfeld ground is inaccurate.
    pub ground_sommerfeld: f64,
    /// Height above real ground below which reflection-coefficient ground is inaccurate.
    pub ground_reflection: f64,
    /// Source segment / neighbour length ratio above this is a warning.
    pub source_ratio: f64,
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            segment_error: 0.1,
            segment_warning: 0.05,
            segment_short: 0.001,
            thin_wire_error: 2.0,
            thin_wire_warning: 8.0,
            thick_wire: 0.1,
            junction_ratio: 5.0,
            radius_ratio: 10.0,
            near_miss: 0.01,
            parallel_radii: 4.0,
            ground_sommerfeld: 0.001,
            ground_reflection: 0.1,
            source_ratio: 2.0,
        }
    }
}

struct Ctx<'a> {
    model: &'a Model,
    mesh: &'a Mesh,
    rules: &'a Rules,
    lambda: f64,
    out: Vec<Diagnostic>,
}

impl Ctx<'_> {
    /// `wire 'radial#2' (a copy of 'radial')`
    fn name(&self, ei: usize) -> String {
        let e = &self.model.elements[self.mesh.elements[ei].model_index];
        match &e.copy_of {
            Some(orig) => format!("{} '{}' (a copy of '{orig}')", e.kind.as_str(), e.id),
            None => format!("{} '{}'", e.kind.as_str(), e.id),
        }
    }

    fn span(&self, ei: usize) -> Span {
        self.model.elements[self.mesh.elements[ei].model_index].span
    }

    fn segs(&self, ei: usize) -> &[crate::Segment] {
        let em = &self.mesh.elements[ei];
        &self.mesh.segments[em.first_segment..em.first_segment + em.segment_count]
    }

    fn wl(&self, x: f64) -> String {
        format!("{} wavelength", fmt_sig(x / self.lambda, 3))
    }
}

/// Run every model check with the default [`Rules`].
pub fn check(model: &Model, mesh: &Mesh, caps: &Capabilities) -> Vec<Diagnostic> {
    check_with(model, mesh, caps, &Rules::default())
}

/// Run every model check with the given rules.
pub fn check_with(
    model: &Model,
    mesh: &Mesh,
    caps: &Capabilities,
    rules: &Rules,
) -> Vec<Diagnostic> {
    let mut c = Ctx {
        model,
        mesh,
        rules,
        lambda: mesh.lambda_min,
        out: Vec::new(),
    };
    segment_lengths(&mut c);
    junctions(&mut c);
    near_misses(&mut c);
    crossings_and_parallels(&mut c);
    ground(&mut c, caps);
    unsupported(&mut c, caps);
    sources(&mut c);
    let mut out = c.out;
    out.sort_by_key(|d| d.span.map_or(0, |s| s.start));
    out
}

fn segment_lengths(c: &mut Ctx<'_>) {
    let r = c.rules.clone();
    for ei in 0..c.mesh.elements.len() {
        let segs = c.segs(ei);
        let longest = segs.iter().map(|s| s.length()).fold(0.0, f64::max);
        let shortest = segs
            .iter()
            .map(|s| s.length())
            .fold(f64::INFINITY, f64::min);
        let radius = segs[0].radius;
        let (name, span, wl_long, wl_short) =
            (c.name(ei), c.span(ei), c.wl(longest), c.wl(shortest));
        let em = &c.mesh.elements[ei];
        let fix = if em.automatic {
            "use a finer [mesh] density".to_string()
        } else {
            format!("increase its segments (now {})", em.segment_count)
        };
        if longest > r.segment_error * c.lambda {
            c.out.push(
                Diagnostic::error(
                    "segment-too-long",
                    format!("{name} has segments of {wl_long}; the limit is 0.1"),
                )
                .at(span)
                .help(fix),
            );
        } else if longest > r.segment_warning * c.lambda {
            c.out.push(
                Diagnostic::warning(
                    "segment-too-long",
                    format!("{name} has segments of {wl_long}; above 0.05 accuracy suffers"),
                )
                .at(span)
                .help(fix),
            );
        }
        if shortest < r.segment_short * c.lambda {
            c.out.push(
                Diagnostic::warning(
                    "segment-too-short",
                    format!("{name} has segments of only {wl_short}"),
                )
                .at(span)
                .help("use fewer segments, or a coarser density for this wire"),
            );
        }
        let ratio = shortest / radius;
        if ratio < r.thin_wire_error {
            c.out.push(
                Diagnostic::error(
                    "thin-wire",
                    format!("{name}: segment length is only {} times the wire radius; NEC-2 needs at least 2", fmt_sig(ratio, 3)),
                )
                .at(span)
                .help("use fewer, longer segments, or a thinner wire"),
            );
        } else if ratio < r.thin_wire_warning {
            c.out.push(
                Diagnostic::warning(
                    "thin-wire",
                    format!("{name}: segment length is only {} times the wire radius; below 8 accuracy suffers", fmt_sig(ratio, 3)),
                )
                .at(span),
            );
        }
        let circumference = std::f64::consts::TAU * radius / c.lambda;
        if circumference > r.thick_wire {
            c.out.push(
                Diagnostic::warning(
                    "thin-wire",
                    format!(
                        "{name} is too thick for the thin-wire model: 2*pi*radius is {}",
                        c.wl(std::f64::consts::TAU * radius)
                    ),
                )
                .at(span),
            );
        }
    }
}

fn junctions(c: &mut Ctx<'_>) {
    for j in &c.mesh.junctions {
        // The segment of each element that touches this junction.
        let touching: Vec<(usize, f64, f64)> = j
            .ends
            .iter()
            .map(|&(ei, end)| {
                let segs = c.segs(ei);
                let s = match end {
                    crate::End::Start => &segs[0],
                    crate::End::End => &segs[segs.len() - 1],
                };
                (ei, s.length(), s.radius)
            })
            .collect();
        let (lmin, lmax) = touching.iter().fold((f64::INFINITY, 0.0f64), |(a, b), t| {
            (a.min(t.1), b.max(t.1))
        });
        let first = touching[0].0;
        let names = || {
            let mut seen = Vec::new();
            for t in &touching {
                if !seen.contains(&t.0) {
                    seen.push(t.0);
                }
            }
            seen.iter()
                .map(|&ei| format!("'{}'", c.mesh.elements[ei].id))
                .collect::<Vec<_>>()
                .join(", ")
        };
        if lmax > c.rules.junction_ratio * lmin * (1.0 + 1e-9) {
            let d = Diagnostic::warning(
                "junction-step",
                format!("segment lengths at the junction of {} differ by a factor of {}", names(), fmt_sig(lmax / lmin, 3)),
            )
            .at(c.span(first))
            .help("let segmentation be automatic, or change the fixed segment counts so lengths are within 5x");
            c.out.push(d);
        }
        let (rmin, rmax) = touching.iter().fold((f64::INFINITY, 0.0f64), |(a, b), t| {
            (a.min(t.2), b.max(t.2))
        });
        if rmax > rmin * (1.0 + 1e-9) {
            let ratio = rmax / rmin;
            let msg = format!(
                "wires of different radius join at the junction of {} (ratio {})",
                names(),
                fmt_sig(ratio, 3)
            );
            let d = if ratio > c.rules.radius_ratio {
                Diagnostic::warning("junction-radius", msg)
            } else {
                Diagnostic::info("junction-radius", msg)
            };
            c.out.push(d.at(c.span(first)));
        }
    }
}

fn near_misses(c: &mut Ctx<'_>) {
    let tol = JUNCTION_TOLERANCE * c.lambda;
    // Every element end node, with one element that ends there.
    let mut nodes: Vec<(usize, Vec3, usize)> = Vec::new();
    let mut directly_joined: HashSet<(usize, usize)> = HashSet::new();
    for (ei, em) in c.mesh.elements.iter().enumerate() {
        let segs = c.segs(ei);
        for (node, p) in [
            (em.start_node, segs[0].start),
            (em.end_node, segs[segs.len() - 1].end),
        ] {
            if !nodes.iter().any(|n| n.0 == node) {
                nodes.push((node, p, ei));
            }
        }
        let (a, b) = (
            em.start_node.min(em.end_node),
            em.start_node.max(em.end_node),
        );
        directly_joined.insert((a, b));
    }
    for i in 0..nodes.len() {
        for j in i + 1..nodes.len() {
            let (na, pa, ea) = nodes[i];
            let (nb, pb, eb) = nodes[j];
            if directly_joined.contains(&(na.min(nb), na.max(nb))) {
                continue;
            }
            let d = geom::dist(pa, pb);
            if d > tol && d <= c.rules.near_miss * c.lambda {
                let msg = format!(
                    "ends of '{}' and '{}' are {} apart but not joined",
                    c.mesh.elements[ea].id,
                    c.mesh.elements[eb].id,
                    c.wl(d)
                );
                let span = c.span(eb);
                c.out.push(
                    Diagnostic::warning("near-miss", msg)
                        .at(span)
                        .help("if they should connect, make both ends the same named point, such as \"@feed\""),
                );
            }
        }
    }
}

/// The closest distance between segments `p1-q1` and `p2-q2`, with the
/// parameters (0 to 1) of the closest points on each.
fn segment_distance(p1: Vec3, q1: Vec3, p2: Vec3, q2: Vec3) -> (f64, f64, f64) {
    let d1 = geom::sub(q1, p1);
    let d2 = geom::sub(q2, p2);
    let r = geom::sub(p1, p2);
    let a = geom::dot(d1, d1);
    let e = geom::dot(d2, d2);
    let f = geom::dot(d2, r);
    let (s, t);
    if a <= 1e-300 && e <= 1e-300 {
        return (geom::norm(r), 0.0, 0.0);
    }
    if a <= 1e-300 {
        s = 0.0;
        t = (f / e).clamp(0.0, 1.0);
    } else {
        let cc = geom::dot(d1, r);
        if e <= 1e-300 {
            t = 0.0;
            s = (-cc / a).clamp(0.0, 1.0);
        } else {
            let b = geom::dot(d1, d2);
            let denom = a * e - b * b;
            let mut s0 = if denom > 1e-12 * a * e {
                ((b * f - cc * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut t0 = (b * s0 + f) / e;
            if t0 < 0.0 {
                t0 = 0.0;
                s0 = (-cc / a).clamp(0.0, 1.0);
            } else if t0 > 1.0 {
                t0 = 1.0;
                s0 = ((b - cc) / a).clamp(0.0, 1.0);
            }
            s = s0;
            t = t0;
        }
    }
    let c1 = geom::add(p1, geom::scale(d1, s));
    let c2 = geom::add(p2, geom::scale(d2, t));
    (geom::dist(c1, c2), s, t)
}

fn crossings_and_parallels(c: &mut Ctx<'_>) {
    let segs = &c.mesh.segments;
    let mut reported: HashSet<(usize, usize)> = HashSet::new();
    // Bounding boxes, grown by the radius.
    let boxes: Vec<([f64; 3], [f64; 3])> = segs
        .iter()
        .map(|s| {
            let lo = [0, 1, 2].map(|k| s.start[k].min(s.end[k]) - s.radius);
            let hi = [0, 1, 2].map(|k| s.start[k].max(s.end[k]) + s.radius);
            (lo, hi)
        })
        .collect();
    for i in 0..segs.len() {
        for j in i + 1..segs.len() {
            let (a, b) = (&segs[i], &segs[j]);
            if a.element == b.element && j - i <= 2 {
                continue;
            }
            if a.nodes.iter().any(|n| b.nodes.contains(n)) {
                continue;
            }
            let pair = (a.element.min(b.element), a.element.max(b.element));
            if reported.contains(&pair) {
                continue;
            }
            let (bl, bh) = boxes[i];
            let (cl, ch) = boxes[j];
            if (0..3).any(|k| bh[k] < cl[k] || ch[k] < bl[k]) {
                continue;
            }
            let (d, s, t) = segment_distance(a.start, a.end, b.start, b.end);
            if d >= a.radius + b.radius {
                continue;
            }
            reported.insert(pair);
            let (na, nb) = (c.name(a.element), c.name(b.element));
            let da = geom::normalize(geom::sub(a.end, a.start)).unwrap_or([0.0; 3]);
            let db = geom::normalize(geom::sub(b.end, b.start)).unwrap_or([0.0; 3]);
            let span = c.span(b.element);
            if geom::dot(da, db).abs() > 0.9998 {
                c.out.push(
                    Diagnostic::error("overlapping-wires", format!("{na} and {nb} overlap"))
                        .at(span)
                        .help("remove one of them, or move them apart by more than their radii"),
                );
                continue;
            }
            let em_a = &c.mesh.elements[a.element];
            let em_b = &c.mesh.elements[b.element];
            let at_end = |em: &crate::ElementMesh, seg: &crate::Segment, param: f64| {
                (param <= 1e-9 && seg.nodes[0] == em.start_node)
                    || (param >= 1.0 - 1e-9 && seg.nodes[1] == em.end_node)
            };
            let msg = if at_end(em_a, a, s) && !at_end(em_b, b, t) {
                format!("{na} ends on {nb} part-way along it, without a junction")
            } else if at_end(em_b, b, t) && !at_end(em_a, a, s) {
                format!("{nb} ends on {na} part-way along it, without a junction")
            } else {
                format!("{na} and {nb} cross without a junction")
            };
            c.out.push(
                Diagnostic::error("intersecting-wires", msg)
                    .at(span)
                    .help("NEC-2 joins wires only at their ends: split the wire at that point with a shared named point"),
            );
        }
    }

    // Close parallel straight wires.
    let n = c.mesh.elements.len();
    for i in 0..n {
        for j in i + 1..n {
            if reported.contains(&(i, j)) {
                continue;
            }
            let (ei, ej) = (&c.mesh.elements[i], &c.mesh.elements[j]);
            let (pi, pj) = (
                &c.model.elements[ei.model_index].path,
                &c.model.elements[ej.model_index].path,
            );
            if !pi.is_line() || !pj.is_line() {
                continue;
            }
            let (si, sj) = (c.segs(i), c.segs(j));
            let ends_i = [si[0].start, si[si.len() - 1].end];
            let ends_j = [sj[0].start, sj[sj.len() - 1].end];
            let Some(lp) = line_pair(ends_i, ends_j) else {
                continue;
            };
            if !lp.parallel || lp.overlap <= 0.0 {
                continue;
            }
            let rmax = si[0].radius.max(sj[0].radius);
            let (na, nb) = (c.name(i), c.name(j));
            let span = c.span(j);
            if lp.spacing < c.rules.parallel_radii * rmax {
                c.out.push(
                    Diagnostic::warning(
                        "close-parallel",
                        format!(
                            "{na} and {nb} are parallel and only {} radii apart",
                            fmt_sig(lp.spacing / rmax, 3)
                        ),
                    )
                    .at(span),
                );
                continue;
            }
            let seg_len = si[0].length().max(sj[0].length());
            if lp.spacing < seg_len && !segments_aligned(si, sj) {
                c.out.push(
                    Diagnostic::warning(
                        "close-parallel",
                        format!("{na} and {nb} are parallel and closer than a segment length, but their segments don't line up"),
                    )
                    .at(span)
                    .help("give both the same length and end positions along the wire, and the same segment count"),
                );
            }
        }
    }
}

/// Whether every segment boundary of one parallel wire lines up with one of the other's.
fn segments_aligned(a: &[crate::Segment], b: &[crate::Segment]) -> bool {
    let origin = a[0].start;
    let Some(dir) = geom::normalize(geom::sub(a[a.len() - 1].end, origin)) else {
        return true;
    };
    let proj = |segs: &[crate::Segment]| -> Vec<f64> {
        let mut v: Vec<f64> = segs
            .iter()
            .map(|s| geom::dot(geom::sub(s.start, origin), dir))
            .collect();
        v.push(geom::dot(geom::sub(segs[segs.len() - 1].end, origin), dir));
        v
    };
    let (pa, pb) = (proj(a), proj(b));
    let tol = 0.01 * a[0].length().min(b[0].length());
    let (lo, hi) = (pa[0].min(pa[pa.len() - 1]), pa[0].max(pa[pa.len() - 1]));
    pb.iter()
        .filter(|x| **x > lo + tol && **x < hi - tol)
        .all(|x| pa.iter().any(|y| (x - y).abs() <= tol))
}

fn ground(c: &mut Ctx<'_>, caps: &Capabilities) {
    let g = &c.model.ground;
    if g.kind == GroundKind::FreeSpace {
        return;
    }
    let tol = JUNCTION_TOLERANCE * c.lambda;
    for ei in 0..c.mesh.elements.len() {
        let segs = c.segs(ei);
        let lowest = segs
            .iter()
            .flat_map(|s| [s.start[2], s.end[2]])
            .fold(f64::INFINITY, f64::min);
        let (name, span) = (c.name(ei), c.span(ei));
        if lowest < -tol {
            match g.kind {
                GroundKind::Perfect => c.out.push(
                    Diagnostic::error("below-ground", format!("{name} goes below the perfect ground at z = 0"))
                        .at(span)
                        .help("keep every wire at z >= 0, or use free space"),
                ),
                _ if !caps.buried_wires => c.out.push(
                    Diagnostic::error(
                        "unsupported-feature",
                        format!("{name} goes below the real ground; the {} engine can't model buried wires", caps.name),
                    )
                    .at(span),
                ),
                _ => {}
            }
            continue;
        }
        if g.kind != GroundKind::Real {
            continue;
        }
        let (limit, model) = match g.model {
            Some(GroundModel::Reflection) => (c.rules.ground_reflection, "reflection-coefficient"),
            _ => (c.rules.ground_sommerfeld, "Sommerfeld"),
        };
        let low = segs
            .iter()
            .map(|s| s.center()[2])
            .fold(f64::INFINITY, f64::min);
        if low < limit * c.lambda {
            let mut d = Diagnostic::warning(
                "near-ground",
                format!("{name} comes within {} of the ground, where the {model} ground model is inaccurate", c.wl(low)),
            )
            .at(span);
            if g.model == Some(GroundModel::Reflection) {
                d = d.help("use model = \"sommerfeld\" in [ground] for wires this low");
            }
            c.out.push(d);
        }
    }
}

fn unsupported(c: &mut Ctx<'_>, caps: &Capabilities) {
    for r in &c.model.reserved {
        if caps.supports(&r.feature) {
            continue;
        }
        let what = match r.feature.as_str() {
            "surface" => "surfaces ([[surface]])".to_string(),
            "dielectric" => "dielectrics ([[dielectric]])".to_string(),
            "insulation" => "insulated wires".to_string(),
            "tline loss" => "lossy transmission lines".to_string(),
            f => f.to_string(),
        };
        let id =
            r.id.as_deref()
                .map(|i| format!(" ('{i}')"))
                .unwrap_or_default();
        c.out.push(
            Diagnostic::error(
                "unsupported-feature",
                format!("the {} engine can't model {what}{id}", caps.name),
            )
            .at(r.span)
            .help("the format accepts this for future engines; remove it to solve with this one"),
        );
    }
}

fn sources(c: &mut Ctx<'_>) {
    for p in &c.mesh.placements {
        if p.kind != PlacedKind::Source {
            continue;
        }
        let seg = &c.mesh.segments[p.first_segment];
        let em = &c.mesh.elements[p.element];
        let src = c.model.sources.iter().find(|s| s.id == p.id);
        if src.is_some_and(|s| s.at == Placement::Center) && em.segment_count.is_multiple_of(2) {
            c.out.push(
                Diagnostic::warning(
                    "source-placement",
                    format!(
                        "centre source '{}' is on '{}', which has an even number of segments ({}), so it is off centre by half a segment",
                        p.id, em.id, em.segment_count
                    ),
                )
                .at(p.span)
                .help("use an odd segment count, or automatic segmentation"),
            );
        }
        let len = seg.length();
        let worst = c
            .mesh
            .segments
            .iter()
            .enumerate()
            .filter(|(k, s)| *k != p.first_segment && s.nodes.iter().any(|n| seg.nodes.contains(n)))
            .map(|(_, s)| {
                let l = s.length();
                (len / l).max(l / len)
            })
            .fold(1.0, f64::max);
        if worst > c.rules.source_ratio {
            c.out.push(
                Diagnostic::warning(
                    "source-placement",
                    format!("source '{}' is on a segment whose length differs from its neighbour's by a factor of {}", p.id, fmt_sig(worst, 3)),
                )
                .at(p.span)
                .help("the segments next to a source should be about the same length"),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::segment_distance;

    #[test]
    fn segment_distance_cases() {
        // Crossing at right angles, 1 apart.
        let (d, s, t) = segment_distance(
            [-1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, -1.0, 1.0],
            [0.0, 1.0, 1.0],
        );
        assert!((d - 1.0).abs() < 1e-12 && (s - 0.5).abs() < 1e-12 && (t - 0.5).abs() < 1e-12);
        // Parallel, offset along the axis: closest at the ends.
        let (d, ..) = segment_distance([0.0; 3], [1.0, 0.0, 0.0], [2.0, 1.0, 0.0], [3.0, 1.0, 0.0]);
        assert!((d - 2f64.sqrt()).abs() < 1e-12);
        // T: an end touching the middle of another.
        let (d, _, t) =
            segment_distance([0.0; 3], [2.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]);
        assert!(d < 1e-12 && t.abs() < 1e-12);
    }
}
