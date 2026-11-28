// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Text and JSON output for `check`, `resolve` and `mesh`.
//!
//! Text output is for people and may change. JSON output is a contract:
//! `schema` names its version, spans are byte offsets plus 1-based lines and
//! character columns, and every physical value is in SI units.

use std::collections::HashSet;
use std::fmt::Write;
use std::path::Path;

use serde_json::{Value, json};
use sommerfeld_mesh::{End, Mesh, PlacedKind};
use sommerfeld_model::geom::Vec3;
use sommerfeld_model::model::{GroundKind, GroundModel, LoadValue, Model, Placement, TlineEnd};
use sommerfeld_model::units::{self, Dim, Quantity, Unit, fmt_sig};
use sommerfeld_model::{Diagnostic, LineIndex, Severity, Span};

/// What output needs to know about the file.
pub struct Ctx<'a> {
    pub file: &'a Path,
    pub src: &'a str,
    pub index: LineIndex,
}

fn span_json(ctx: &Ctx<'_>, s: Span) -> Value {
    let a = ctx.index.line_col(ctx.src, s.start);
    let b = ctx.index.line_col(ctx.src, s.end);
    json!({
        "start": s.start, "end": s.end,
        "line": a.line, "column": a.column,
        "end_line": b.line, "end_column": b.column,
    })
}

/// One diagnostic as JSON.
pub fn diagnostic_json(ctx: &Ctx<'_>, d: &Diagnostic) -> Value {
    json!({
        "severity": d.severity,
        "code": d.code,
        "message": d.message,
        "help": d.help,
        "why": d.why(),
        "docs": d.docs(),
        "span": d.span.map(|s| span_json(ctx, s)),
    })
}

fn counts(diags: &[Diagnostic]) -> (usize, usize, usize) {
    let n = |s: Severity| diags.iter().filter(|d| d.severity == s).count();
    (n(Severity::Error), n(Severity::Warning), n(Severity::Info))
}

/// The error, warning and info counts as JSON.
pub fn summary_json(diags: &[Diagnostic]) -> Value {
    let (e, w, i) = counts(diags);
    json!({ "errors": e, "warnings": w, "infos": i })
}

/// One diagnostic as text, in the style of compiler messages. The "why?"
/// explanation is printed the first time each code appears.
pub fn diagnostic_text(
    ctx: &Ctx<'_>,
    d: &Diagnostic,
    explained: &mut HashSet<&'static str>,
) -> String {
    let mut s = format!("{}[{}]: {}\n", d.severity.as_str(), d.code, d.message);
    if let Some(span) = d.span {
        let at = ctx.index.line_col(ctx.src, span.start);
        let line = ctx.index.line_text(ctx.src, at.line);
        let width = at.line.to_string().len();
        let _ = writeln!(
            s,
            "{:width$}--> {}:{}:{}",
            "",
            ctx.file.display(),
            at.line,
            at.column
        );
        let _ = writeln!(s, "{:width$} |", "");
        let _ = writeln!(s, "{} | {line}", at.line);
        // Underline the span on this line (to the end of the line if it continues).
        let end = ctx.index.line_col(ctx.src, span.end);
        let line_chars = line.chars().count();
        let stop = if end.line == at.line {
            end.column
        } else {
            line_chars + 1
        };
        let len = stop.saturating_sub(at.column).max(1);
        let _ = writeln!(
            s,
            "{:width$} | {}{}",
            "",
            " ".repeat(at.column - 1),
            "^".repeat(len)
        );
        if let Some(h) = &d.help {
            let _ = writeln!(s, "{:width$} = help: {h}", "");
        }
        if explained.insert(d.code) {
            let _ = writeln!(s, "{:width$} = why: {}", "", d.why());
        }
    } else {
        if let Some(h) = &d.help {
            let _ = writeln!(s, "  = help: {h}");
        }
        if explained.insert(d.code) {
            let _ = writeln!(s, "  = why: {}", d.why());
        }
    }
    s.push('\n');
    s
}

/// The closing summary line.
pub fn summary_text(file: &Path, diags: &[Diagnostic], check: bool) -> String {
    let (e, w, i) = counts(diags);
    let plural = |n: usize, word: &str| {
        format!(
            "{n} {word}{}",
            if n == 1 || word == "info" { "" } else { "s" }
        )
    };
    let verdict = match (check, e) {
        (true, 0) => "check passed: ",
        (true, _) => "check failed: ",
        (false, 0) => "",
        (false, _) => "failed: ",
    };
    format!(
        "{}: {verdict}{}, {}, {}\n",
        file.display(),
        plural(e, "error"),
        plural(w, "warning"),
        plural(i, "info")
    )
}

fn q(v: f64, dim: Dim, unit: &Unit) -> String {
    units::display(Quantity::new(v, dim), unit)
}

fn point(p: Vec3, unit: &Unit) -> String {
    let c: Vec<String> = p.iter().map(|x| fmt_sig(x / unit.factor, 6)).collect();
    format!("({}) {}", c.join(", "), unit.name)
}

fn placement(at: &Placement, unit: &Unit) -> String {
    match at {
        Placement::Start => "start".into(),
        Placement::End => "end".into(),
        Placement::Center => "center".into(),
        Placement::Fraction(f) => format!("{} of the way", fmt_sig(*f, 4)),
        Placement::Distance(d) => format!("{} from the start", q(*d, Dim::LENGTH, unit)),
        Placement::Distributed => "every segment".into(),
    }
}

/// `sommerfeld resolve` as text.
pub fn model_text(m: &Model) -> String {
    let unit = units::length_unit(m.design.units).expect("validated unit");
    let mut s = String::new();
    let d = &m.design;
    let _ = writeln!(s, "design     {}", d.name.as_deref().unwrap_or("(unnamed)"));
    let _ = writeln!(
        s,
        "           frequency {}, lambda {}, units {}, z0 {}",
        q(d.frequency, Dim::FREQUENCY, unit),
        q(d.lambda, Dim::LENGTH, unit),
        d.units,
        q(d.z0, Dim::IMPEDANCE, unit)
    );
    if !m.params.is_empty() {
        let _ = writeln!(s, "params");
        let w = m.params.iter().map(|p| p.name.len()).max().unwrap_or(0);
        for p in &m.params {
            let mut line = format!("  {:w$}  {}", p.name, q(p.value, p.dim, unit));
            if let Some(lo) = p.min {
                let _ = write!(line, "   min {}", q(lo, p.dim, unit));
            }
            if let Some(hi) = p.max {
                let _ = write!(line, "   max {}", q(hi, p.dim, unit));
            }
            if p.vary {
                line += "   vary";
            }
            let _ = writeln!(s, "{line}");
        }
    }
    if !m.points.is_empty() {
        let _ = writeln!(s, "points");
        let w = m.points.iter().map(|p| p.name.len()).max().unwrap_or(0);
        for p in &m.points {
            let _ = writeln!(s, "  @{:w$}  {}", p.name, point(p.position, unit));
        }
    }
    let _ = writeln!(s, "elements ({})", m.elements.len());
    let w = m.elements.iter().map(|e| e.id.len()).max().unwrap_or(0);
    for e in &m.elements {
        let [a, b] = e.path.ends();
        let shape = match e.kind.as_str() {
            "wire" => format!("{} -> {}", point(a, unit), point(b, unit)),
            k => format!(
                "{k}, length {}, from {} to {}",
                q(e.path.length(), Dim::LENGTH, unit),
                point(a, unit),
                point(b, unit)
            ),
        };
        let mut line = format!(
            "  {:w$}  {:5}  {shape}   radius {}   {}",
            e.id,
            e.kind.as_str(),
            q(e.radius, Dim::LENGTH, unit),
            e.material.name
        );
        if let Some(n) = e.segments {
            let _ = write!(line, "   {n} segments");
        }
        if let Some(c) = &e.copy_of {
            let _ = write!(line, "   (copy of {c})");
        }
        let _ = writeln!(s, "{line}");
    }
    if !m.sources.is_empty() {
        let _ = writeln!(s, "sources");
        for src in &m.sources {
            let _ = writeln!(
                s,
                "  {}  on {} at {}   z0 {}",
                src.id,
                src.element,
                placement(&src.at, unit),
                q(src.z0, Dim::IMPEDANCE, unit)
            );
        }
    }
    if !m.loads.is_empty() {
        let _ = writeln!(s, "loads");
        for load in &m.loads {
            let opt = |v: Option<f64>, dim: Dim| v.map(|v| q(v, dim, unit));
            let value = match &load.value {
                LoadValue::SeriesRlc { r, l, c } | LoadValue::ParallelRlc { r, l, c } => {
                    let parts: Vec<String> = [
                        opt(*r, Dim::IMPEDANCE).map(|v| format!("R {v}")),
                        opt(*l, Dim::INDUCTANCE).map(|v| format!("L {v}")),
                        opt(*c, Dim::CAPACITANCE).map(|v| format!("C {v}")),
                    ]
                    .into_iter()
                    .flatten()
                    .collect();
                    let kind = if matches!(load.value, LoadValue::SeriesRlc { .. }) {
                        "series"
                    } else {
                        "parallel"
                    };
                    format!("{kind} {}", parts.join(", "))
                }
                LoadValue::Impedance { r, x } => format!(
                    "{} + j{}",
                    q(*r, Dim::IMPEDANCE, unit),
                    q(*x, Dim::IMPEDANCE, unit)
                ),
            };
            let _ = writeln!(
                s,
                "  {}  on {} at {}   {value}",
                load.id,
                load.element,
                placement(&load.at, unit)
            );
        }
    }
    if !m.tlines.is_empty() {
        let _ = writeln!(s, "transmission lines");
        let end = |e: &TlineEnd| match e {
            TlineEnd::Port { id } => format!("port {id}"),
            TlineEnd::Segment { element, at } => format!("{element} at {}", placement(at, unit)),
        };
        for t in &m.tlines {
            let _ = writeln!(
                s,
                "  {}  {} to {}   z0 {}, length {}, velocity factor {}",
                t.id,
                end(&t.from),
                end(&t.to),
                q(t.z0, Dim::IMPEDANCE, unit),
                q(t.length, Dim::LENGTH, unit),
                fmt_sig(t.velocity_factor, 4)
            );
        }
    }
    let g = &m.ground;
    let ground = match g.kind {
        GroundKind::FreeSpace => "free space".to_string(),
        GroundKind::Perfect => "perfect".to_string(),
        GroundKind::Real => format!(
            "real, {} model, eps_r {}, sigma {} S/m{}",
            if g.model == Some(GroundModel::Reflection) {
                "reflection-coefficient"
            } else {
                "Sommerfeld"
            },
            fmt_sig(g.eps_r.unwrap_or(0.0), 4),
            fmt_sig(g.sigma.unwrap_or(0.0), 4),
            g.preset
                .as_deref()
                .map(|p| format!(" (preset {p})"))
                .unwrap_or_default()
        ),
    };
    let _ = writeln!(s, "ground     {ground}");
    let _ = writeln!(
        s,
        "mesh       {} (lambda/{}){}",
        m.mesh.density.name,
        fmt_sig(m.mesh.density.per_wavelength, 4),
        if m.mesh.overrides.is_empty() {
            String::new()
        } else {
            format!(
                ", overrides: {}",
                m.mesh
                    .overrides
                    .iter()
                    .map(|(id, d)| format!("{id} {}", d.name))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
    );
    if !m.analyses.is_empty() {
        let _ = writeln!(s, "analyses");
        for a in &m.analyses {
            let detail = match &a.sweep {
                Some(sw) => format!(
                    "sweep {} to {}, {} points; {}",
                    q(sw.from, Dim::FREQUENCY, unit),
                    q(sw.to, Dim::FREQUENCY, unit),
                    sw.points,
                    a.outputs.join(", ")
                ),
                None => format!("{:?}", a.kind).to_lowercase(),
            };
            let _ = writeln!(s, "  {}  {detail}", a.id);
        }
    }
    if !m.goals.is_empty() {
        let _ = writeln!(s, "goals");
        for g in &m.goals {
            let port = g
                .port
                .as_deref()
                .map(|p| format!(" at {p}"))
                .unwrap_or_default();
            let _ = writeln!(
                s,
                "  {}: {}{port} {} {}",
                g.analysis,
                g.metric,
                g.op,
                fmt_sig(g.value, 6)
            );
        }
    }
    if !m.reserved.is_empty() {
        let _ = writeln!(s, "reserved features");
        for r in &m.reserved {
            let _ = writeln!(
                s,
                "  {}{}",
                r.feature,
                r.id.as_deref()
                    .map(|i| format!(" ({i})"))
                    .unwrap_or_default()
            );
        }
    }
    s
}

/// `sommerfeld mesh` as text. Segment numbers are 1-based here, as in NEC
/// decks; JSON indices are 0-based.
pub fn mesh_text(m: &Model, me: &Mesh) -> String {
    let unit = units::length_unit(m.design.units).expect("validated unit");
    let mut s = String::new();
    let _ = writeln!(
        s,
        "segmented at {} (wavelength {})",
        q(me.f_max, Dim::FREQUENCY, unit),
        q(me.lambda_min, Dim::LENGTH, unit)
    );
    let w = me
        .elements
        .iter()
        .map(|e| e.id.len())
        .max()
        .unwrap_or(0)
        .max(7);
    let _ = writeln!(
        s,
        "  {:w$}  {:>14}  {:>12}  {:>12}  density",
        "element", "segments", "length", "segment"
    );
    for e in &me.elements {
        let count = format!(
            "{} {}",
            e.segment_count,
            if e.automatic { "auto" } else { "fixed" }
        );
        let _ = writeln!(
            s,
            "  {:w$}  {:>14}  {:>12}  {:>12}  lambda/{}",
            e.id,
            count,
            q(e.length, Dim::LENGTH, unit),
            q(e.length / e.segment_count as f64, Dim::LENGTH, unit),
            fmt_sig(e.per_wavelength, 4)
        );
    }
    let _ = writeln!(
        s,
        "  total {} segments, {} junction{}",
        me.segments.len(),
        me.junctions.len(),
        if me.junctions.len() == 1 { "" } else { "s" }
    );
    if !me.junctions.is_empty() {
        let _ = writeln!(s, "junctions");
        for j in &me.junctions {
            let ends: Vec<String> = j
                .ends
                .iter()
                .map(|(ei, end)| {
                    format!(
                        "{} {}",
                        me.elements[*ei].id,
                        if *end == End::Start { "start" } else { "end" }
                    )
                })
                .collect();
            let _ = writeln!(s, "  {}: {}", point(j.position, unit), ends.join(", "));
        }
    }
    if !me.placements.is_empty() {
        let _ = writeln!(s, "placements");
        for p in &me.placements {
            let em = &me.elements[p.element];
            let kind = match p.kind {
                PlacedKind::Source => "source",
                PlacedKind::Load => "load",
                PlacedKind::Tline => "tline end",
            };
            let local = p.first_segment - em.first_segment + 1;
            let range = if p.last_segment == p.first_segment {
                format!("segment {local} of {}", em.segment_count)
            } else {
                format!(
                    "segments {local}-{} of {}",
                    p.last_segment - em.first_segment + 1,
                    em.segment_count
                )
            };
            let _ = writeln!(s, "  {kind} {}  on {} {range}", p.id, em.id);
        }
    }
    s
}
