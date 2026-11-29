// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Importing NEC-2 card decks (`.nec`) as `.sfd` designs (spec section 10).
//!
//! - `SY` symbol cards (4nec2) become `[params]`, and fields that use them stay
//!   symbolic, so a parametric model stays parametric.
//! - `GW` becomes `[[wire]]` and `GA` becomes `[[arc]]`, with the deck's
//!   segment counts kept as fixed `segments`.
//! - `GH`, and everything moved or copied by `GM`, `GR` or `GX`, is expanded
//!   into explicit straight wires with numeric coordinates (as nec2c itself
//!   generates them), so the geometry is exactly the deck's.
//! - `GS` becomes the design's `units` when it scales by a known unit.
//! - `GN`, `EX` (voltage sources), `LD` (types 0, 1, 4 and 5), `TL`, `FR`
//!   (linear) and `RP` are translated. `CM`/`CE` become the description.
//! - Cards that only affect printing or solver options (`PT`, `PL`, `XQ`,
//!   `KH`, `EK`, `NE`, `NH`, `PQ`, `CP`) are dropped with a warning. Anything
//!   that can't be represented is an error naming the line.

use std::collections::HashMap;
use std::fmt::Write;

use sommerfeld_model::expr::{self, Scope};
use sommerfeld_model::units::{self, Quantity};

/// An import that worked.
#[derive(Clone, Debug)]
pub struct Imported {
    /// The `.sfd` text.
    pub sfd: String,
    /// Things that were dropped or approximated.
    pub warnings: Vec<String>,
}

/// Why an import failed.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportError {
    /// The 1-based line of the deck.
    pub line: usize,
    /// What went wrong.
    pub message: String,
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for ImportError {}

/// A number from the deck: our expression text, its value, and whether it is symbolic.
#[derive(Clone, Debug)]
struct Num {
    text: String,
    value: f64,
}

impl Num {
    fn lit(v: f64) -> Num {
        Num {
            text: lit(v),
            value: v,
        }
    }
    fn is_plain(&self) -> bool {
        self.text.parse::<f64>().is_ok()
    }
}

/// A float as a literal that round-trips exactly.
fn lit(v: f64) -> String {
    let s = format!("{v:?}");
    if s.contains('.') || s.contains('e') || s.contains("inf") || s.contains("NaN") {
        s
    } else {
        format!("{s}.0")
    }
}

type P3 = [f64; 3];

#[derive(Clone, Debug)]
enum Shape {
    /// A symbolic straight wire (coordinates in deck units, before `scale`).
    Wire([Num; 3], [Num; 3]),
    /// A symbolic arc in the xz plane about the origin.
    Arc { rada: Num, a1: Num, a2: Num },
    /// Explicit straight segments in metres (already scaled).
    Chords(Vec<(P3, P3)>),
}

#[derive(Clone, Debug)]
struct El {
    id: String,
    tag: i64,
    segments: u32,
    shape: Shape,
    radius: Num,
    /// The GS factor applied so far to the symbolic values.
    scale: f64,
    /// Finite conductivity (LD 5).
    sigma: Option<f64>,
}

impl El {
    /// The segment end points in metres (NEC's own subdivision).
    fn segments_m(&self) -> Vec<(P3, P3)> {
        match &self.shape {
            Shape::Wire(a, b) => {
                let a = [a[0].value, a[1].value, a[2].value].map(|x| x * self.scale);
                let b = [b[0].value, b[1].value, b[2].value].map(|x| x * self.scale);
                let n = self.segments as usize;
                (0..n)
                    .map(|i| {
                        let p = |k: usize| {
                            [0, 1, 2].map(|c| a[c] + (b[c] - a[c]) * k as f64 / n as f64)
                        };
                        (p(i), p(i + 1))
                    })
                    .collect()
            }
            Shape::Arc { rada, a1, a2 } => {
                let n = self.segments as usize;
                let r = rada.value * self.scale;
                let (t1, t2) = (a1.value.to_radians(), a2.value.to_radians());
                let p = |k: usize| {
                    let t = t1 + (t2 - t1) * k as f64 / n as f64;
                    [r * t.cos(), 0.0, r * t.sin()]
                };
                (0..n).map(|i| (p(i), p(i + 1))).collect()
            }
            Shape::Chords(c) => c.clone(),
        }
    }

    /// Make the geometry explicit (before moving it).
    fn explicit(&mut self) {
        if !matches!(self.shape, Shape::Chords(_)) {
            let segs = self.segments_m();
            // A straight wire stays one wire; only curves become chords.
            if let Shape::Wire(..) = self.shape {
                let (a, b) = (segs[0].0, segs[segs.len() - 1].1);
                let m = |p: P3| [Num::lit(p[0]), Num::lit(p[1]), Num::lit(p[2])];
                self.shape = Shape::Wire(m(a), m(b));
            } else {
                self.shape = Shape::Chords(segs);
            }
            self.radius = Num::lit(self.radius.value * self.scale);
            self.scale = 1.0;
        }
    }

    fn transform(&mut self, f: &dyn Fn(P3) -> P3) {
        self.explicit();
        match &mut self.shape {
            Shape::Wire(a, b) => {
                let pa = f([a[0].value, a[1].value, a[2].value]);
                let pb = f([b[0].value, b[1].value, b[2].value]);
                *a = [Num::lit(pa[0]), Num::lit(pa[1]), Num::lit(pa[2])];
                *b = [Num::lit(pb[0]), Num::lit(pb[1]), Num::lit(pb[2])];
            }
            Shape::Chords(c) => {
                for (p, q) in c.iter_mut() {
                    *p = f(*p);
                    *q = f(*q);
                }
            }
            Shape::Arc { .. } => unreachable!("made explicit"),
        }
    }

    /// The `.sfd` element (or elements, for chords) and, per NEC segment,
    /// the element id and `at` value a source or load there would use.
    fn placements(&self) -> Vec<(String, String)> {
        let n = self.segments as usize;
        match &self.shape {
            Shape::Chords(_) => (0..n)
                .map(|k| (format!("{}_{}", self.id, k + 1), "\"center\"".into()))
                .collect(),
            _ => (0..n)
                .map(|k| {
                    let at = if n % 2 == 1 && k == n / 2 {
                        "\"center\"".to_string()
                    } else if k == 0 {
                        "\"start\"".to_string()
                    } else if k == n - 1 {
                        "\"end\"".to_string()
                    } else {
                        lit((k as f64 + 0.5) / n as f64)
                    };
                    (self.id.clone(), at)
                })
                .collect(),
        }
    }
}

struct Source {
    id: String,
    element: String,
    at: String,
    v: (f64, f64),
}

struct Load {
    id: String,
    element: String,
    at: String,
    body: String,
}

struct Tline {
    id: String,
    from: (String, String),
    to: (String, String),
    z0: f64,
    length: f64,
    crossed: bool,
}

struct Sweep {
    from: Num,
    step: Num,
    points: u32,
    far_field: Option<(f64, f64)>,
}

#[derive(Default)]
struct Deck {
    description: Vec<String>,
    params: Vec<(String, String)>,
    scope: Scope,
    renames: HashMap<String, String>,
    elements: Vec<El>,
    ground: Option<String>,
    sources: Vec<Source>,
    loads: Vec<Load>,
    tlines: Vec<Tline>,
    sweeps: Vec<Sweep>,
    warnings: Vec<String>,
    next_id: HashMap<String, usize>,
}

fn err(line: usize, message: impl Into<String>) -> ImportError {
    ImportError {
        line,
        message: message.into(),
    }
}

impl Deck {
    /// Translate a deck expression to ours, and evaluate it.
    fn num(&self, text: &str, line: usize) -> Result<Num, ImportError> {
        let mut out = String::new();
        let chars: Vec<char> = text.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c.is_ascii_alphabetic() || c == '_' {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                let name: String = chars[start..i].iter().collect();
                let lower = name.to_ascii_lowercase();
                // An exponent inside a number, like 1.5E-3, is handled below.
                if let Some(r) = self.renames.get(&name) {
                    out += r;
                } else if lower == "sqr" || lower == "sqrt" {
                    out += "sqrt";
                } else if lower == "abs" {
                    out += "abs";
                } else if lower == "pi" {
                    out += "pi";
                } else {
                    return Err(err(
                        line,
                        format!(
                            "'{name}' is not a symbol defined by an SY card, or a function the importer can translate (sqr, sqrt, abs)"
                        ),
                    ));
                }
            } else if c.is_ascii_digit() || c == '.' {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                    i += 1;
                }
                if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                    i += 1;
                    if i < chars.len() && (chars[i] == '+' || chars[i] == '-') {
                        i += 1;
                    }
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                let s: String = chars[start..i].iter().collect();
                let v: f64 = s
                    .parse()
                    .map_err(|_| err(line, format!("'{s}' is not a number")))?;
                out += &lit(v);
            } else if "+-*/^(),".contains(c) {
                out.push(c);
                i += 1;
            } else if c.is_whitespace() {
                i += 1;
            } else {
                return Err(err(line, format!("unexpected character '{c}' in '{text}'")));
            }
        }
        let e = expr::parse(&out)
            .map_err(|e| err(line, format!("can't read '{text}': {}", e.message)))?;
        let q: Quantity = self
            .scope
            .eval(&e)
            .map_err(|e| err(line, format!("can't evaluate '{text}': {}", e.message)))?;
        Ok(Num {
            text: out,
            value: q.value,
        })
    }

    fn fresh_id(&mut self, base: String) -> String {
        let n = self.next_id.entry(base.clone()).or_insert(0);
        *n += 1;
        if *n == 1 { base } else { format!("{base}_{n}") }
    }

    /// The (element index, local segment) of NEC segment `seg` (1-based) of
    /// tag `tag`; tag 0 means absolute numbering.
    fn find(&self, tag: i64, seg: i64, line: usize) -> Result<(usize, usize), ImportError> {
        if seg < 1 {
            return Err(err(line, format!("segment {seg} doesn't exist")));
        }
        let mut count = 0;
        for (i, e) in self.elements.iter().enumerate() {
            if tag != 0 && e.tag != tag {
                continue;
            }
            let n = e.segments as i64;
            if seg <= count + n {
                return Ok((i, (seg - count - 1) as usize));
            }
            count += n;
        }
        Err(err(line, format!("no segment {seg} with tag {tag}")))
    }

    fn place(&self, tag: i64, seg: i64, line: usize) -> Result<(String, String), ImportError> {
        let (i, k) = self.find(tag, seg, line)?;
        Ok(self.elements[i].placements()[k].clone())
    }

    /// Element indices from the first segment with tag `its` to the end (as GM does).
    fn starting_at_tag(&self, its: i64) -> Vec<usize> {
        if its == 0 {
            return (0..self.elements.len()).collect();
        }
        match self.elements.iter().position(|e| e.tag == its) {
            Some(first) => (first..self.elements.len()).collect(),
            None => (0..self.elements.len()).collect(),
        }
    }

    fn copy(&mut self, i: usize, tag_step: i64, f: &dyn Fn(P3) -> P3) -> usize {
        let mut e = self.elements[i].clone();
        let tag = if e.tag != 0 { e.tag + tag_step } else { 0 };
        e.tag = tag;
        let prefix = match &e.shape {
            Shape::Arc { .. } => "a",
            Shape::Chords(_) if e.id.starts_with('h') => "h",
            _ => "w",
        };
        e.id = self.fresh_id(format!("{prefix}{tag}"));
        e.transform(f);
        self.elements.push(e);
        self.elements.len() - 1
    }
}

fn int(f: &[&str], i: usize) -> i64 {
    f.get(i)
        .and_then(|s| s.parse::<f64>().ok())
        .map_or(0, |v| v as i64)
}

fn rot(rx: f64, ry: f64, rz: f64) -> impl Fn(P3) -> P3 {
    // nec2c's move(): R = Rz Ry Rx.
    let (sps, cps) = rx.sin_cos();
    let (sth, cth) = ry.sin_cos();
    let (sph, cph) = rz.sin_cos();
    let m = [
        [
            cph * cth,
            cph * sth * sps - sph * cps,
            cph * sth * cps + sph * sps,
        ],
        [
            sph * cth,
            sph * sth * sps + cph * cps,
            sph * sth * cps - cph * sps,
        ],
        [-sth, cth * sps, cth * cps],
    ];
    move |p: P3| [0, 1, 2].map(|r| m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2])
}

/// Import the NEC deck `text`; `name` names the design.
pub fn import(text: &str, name: &str) -> Result<Imported, ImportError> {
    let mut d = Deck::default();
    for (ln0, raw) in text.lines().enumerate() {
        let line = ln0 + 1;
        let raw = raw.trim_end();
        if raw.trim().is_empty() {
            continue;
        }
        let trimmed = raw.trim_start();
        let card: String = trimmed
            .chars()
            .take(2)
            .collect::<String>()
            .to_ascii_uppercase();
        let rest = trimmed.get(2..).unwrap_or("");
        // 4nec2 comments start with a quote.
        let rest = rest.split('\'').next().unwrap_or("");
        let f: Vec<&str> = rest
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|s| !s.is_empty())
            .collect();
        let num = |d: &Deck, i: usize| -> Result<Num, ImportError> {
            match f.get(i) {
                Some(s) => d.num(s, line),
                None => Ok(Num::lit(0.0)),
            }
        };
        match card.as_str() {
            "CM" | "CE" => {
                let t = rest.trim();
                if !t.is_empty() {
                    d.description.push(t.to_string());
                }
            }
            "SY" => {
                for def in rest.split(',') {
                    let def = def.trim();
                    if def.is_empty() {
                        continue;
                    }
                    let (n, e) = def.split_once('=').ok_or_else(|| err(line, format!("'{def}' is not name=value")))?;
                    let n = n.trim();
                    if !n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || !n.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
                        return Err(err(line, format!("'{n}' can't be a parameter name")));
                    }
                    // Names that clash with built-ins or units get a trailing underscore.
                    let mut ours = n.to_string();
                    while expr::is_reserved(&ours) {
                        ours.push('_');
                    }
                    let v = d.num(e.trim(), line)?;
                    d.renames.insert(n.to_string(), ours.clone());
                    d.scope.params.insert(ours.clone(), Some(Quantity::number(v.value)));
                    if let Some(p) = d.params.iter_mut().find(|(p, _)| *p == ours) {
                        p.1 = v.text;
                    } else {
                        d.params.push((ours, v.text));
                    }
                }
            }
            "GW" => {
                let tag = int(&f, 0);
                let ns = int(&f, 1);
                if ns < 1 {
                    return Err(err(line, "a GW card needs at least one segment"));
                }
                let radius = num(&d, 8)?;
                if radius.value <= 0.0 {
                    return Err(err(line, "a tapered wire (GW radius 0 with a GC card) can't be imported"));
                }
                let c: Vec<Num> = (2..8).map(|i| num(&d, i)).collect::<Result<_, _>>()?;
                let id = d.fresh_id(format!("w{tag}"));
                d.elements.push(El {
                    id,
                    tag,
                    segments: ns as u32,
                    shape: Shape::Wire([c[0].clone(), c[1].clone(), c[2].clone()], [c[3].clone(), c[4].clone(), c[5].clone()]),
                    radius,
                    scale: 1.0,
                    sigma: None,
                });
            }
            "GA" => {
                let tag = int(&f, 0);
                let ns = int(&f, 1).max(1) as u32;
                let (rada, a1, a2, radius) = (num(&d, 2)?, num(&d, 3)?, num(&d, 4)?, num(&d, 5)?);
                let id = d.fresh_id(format!("a{tag}"));
                d.elements.push(El {
                    id,
                    tag,
                    segments: ns,
                    shape: Shape::Arc { rada, a1, a2 },
                    radius,
                    scale: 1.0,
                    sigma: None,
                });
            }
            "GH" => {
                let tag = int(&f, 0);
                let ns = int(&f, 1).max(1) as usize;
                let v: Vec<f64> = (2..9).map(|i| num(&d, i).map(|n| n.value)).collect::<Result<_, _>>()?;
                let (s, hl, a1, b1, a2, b2, rad) = (v[0], v[1], v[2], v[3], v[4], v[5], v[6]);
                if s == 0.0 {
                    return Err(err(line, "a GH card needs a non-zero turn spacing"));
                }
                // nec2c's helix(): z from 0 to |hl|, radius linear in z; a
                // negative length gives a left-handed helix (x and y swapped).
                // B1 defaults to A1 for a constant radius, B2 to A2 for a tapered one.
                let b1 = if a2 == a1 && b1 == 0.0 { a1 } else { b1 };
                let b2 = if a2 != a1 && b2 == 0.0 { a2 } else { b2 };
                let zinc = (hl / ns as f64).abs();
                let pt = |z: f64| -> P3 {
                    let t = 2.0 * std::f64::consts::PI * z / s;
                    let (x, y) = if a2 == a1 {
                        (a1 * t.cos(), b1 * t.sin())
                    } else {
                        let k = z / hl.abs();
                        ((a1 + (a2 - a1) * k) * t.cos(), (b1 + (b2 - b1) * k) * t.sin())
                    };
                    if hl > 0.0 { [x, y, z] } else { [y, x, z] }
                };
                let chords = (0..ns).map(|i| (pt(zinc * i as f64), pt(zinc * (i + 1) as f64))).collect();
                let id = d.fresh_id(format!("h{tag}"));
                d.elements.push(El {
                    id,
                    tag,
                    segments: ns as u32,
                    shape: Shape::Chords(chords),
                    radius: Num::lit(rad),
                    scale: 1.0,
                    sigma: None,
                });
            }
            "GM" => {
                let itgi = int(&f, 0);
                let nrpt = int(&f, 1);
                let v: Vec<f64> = (2..9).map(|i| num(&d, i).map(|n| n.value)).collect::<Result<_, _>>()?;
                let its = v[6] as i64;
                let r = rot(v[0].to_radians(), v[1].to_radians(), v[2].to_radians());
                let t = [v[3], v[4], v[5]];
                let f = move |p: P3| {
                    let q = r(p);
                    [q[0] + t[0], q[1] + t[1], q[2] + t[2]]
                };
                let mut sel = d.starting_at_tag(its);
                if nrpt == 0 {
                    for &i in &sel {
                        d.elements[i].transform(&f);
                    }
                } else {
                    for _ in 0..nrpt {
                        sel = sel.iter().map(|&i| d.copy(i, itgi, &f)).collect();
                    }
                }
            }
            "GR" => {
                let itgi = int(&f, 0);
                let n = int(&f, 1);
                let a = 2.0 * std::f64::consts::PI / n.max(1) as f64;
                let r = rot(0.0, 0.0, a);
                let orig: Vec<usize> = (0..d.elements.len()).collect();
                let mut prev = orig;
                for _ in 1..n {
                    prev = prev.iter().map(|&i| d.copy(i, itgi, &r)).collect();
                }
            }
            "GX" => {
                let itgi = int(&f, 0);
                let ixyz = int(&f, 1);
                let (ix, iy, iz) = (ixyz / 100 % 10 != 0, ixyz / 10 % 10 != 0, ixyz % 10 != 0);
                let mut step = itgi;
                // nec2c reflects in z first, then y, then x, doubling the tag step.
                for (on, axis) in [(iz, 2usize), (iy, 1), (ix, 0)] {
                    if !on {
                        continue;
                    }
                    let n = d.elements.len();
                    let refl = move |p: P3| {
                        let mut q = p;
                        q[axis] = -q[axis];
                        q
                    };
                    for i in 0..n {
                        d.copy(i, step, &refl);
                    }
                    step *= 2;
                }
            }
            "GS" => {
                let s = num(&d, 2)?.value;
                for e in &mut d.elements {
                    match &mut e.shape {
                        Shape::Chords(c) => {
                            for (p, q) in c.iter_mut() {
                                *p = p.map(|x| x * s);
                                *q = q.map(|x| x * s);
                            }
                            e.radius = Num::lit(e.radius.value * s);
                        }
                        _ => e.scale *= s,
                    }
                }
            }
            "GE" => {}
            "GN" => {
                let iperf = int(&f, 0);
                if int(&f, 1) > 0 {
                    return Err(err(line, "a radial-wire ground screen (GN with NRADL > 0) can't be imported"));
                }
                let (eps, sig) = (num(&d, 4)?.value, num(&d, 5)?.value);
                if (iperf == 0 || iperf == 2) && eps < 1.0 {
                    return Err(err(
                        line,
                        format!("ground relative permittivity {eps} is below 1; check the GN fields (IPERF NRADL I3 I4 EPSE SIG)"),
                    ));
                }
                d.ground = match iperf {
                    -1 => None,
                    1 => Some("kind = \"perfect\"\n".into()),
                    0 | 2 => Some(format!(
                        "kind = \"real\"\nmodel = \"{}\"\neps_r = {}\nsigma = \"{} S/m\"\n",
                        if iperf == 2 { "sommerfeld" } else { "reflection" },
                        lit(eps),
                        lit(sig)
                    )),
                    _ => return Err(err(line, format!("GN type {iperf} is not supported"))),
                };
            }
            "EX" => {
                let kind = int(&f, 0);
                if kind != 0 {
                    return Err(err(line, format!("EX type {kind} (only voltage sources, type 0, can be imported)")));
                }
                let (tag, seg) = (int(&f, 1), int(&f, 2));
                let (element, at) = d.place(tag, seg, line)?;
                let v = (num(&d, 4)?.value, num(&d, 5)?.value);
                let id = format!("ex{}", d.sources.len() + 1);
                d.sources.push(Source { id, element, at, v });
            }
            "LD" => {
                let kind = int(&f, 0);
                let (tag, from, to) = (int(&f, 1), int(&f, 2), int(&f, 3));
                let (z1, z2, z3) = (num(&d, 4)?.value, num(&d, 5)?.value, num(&d, 6)?.value);
                // The segments it covers.
                let mut targets: Vec<(usize, usize)> = Vec::new();
                if from == 0 && to == 0 {
                    for (i, e) in d.elements.iter().enumerate() {
                        if tag == 0 || e.tag == tag {
                            targets.extend((0..e.segments as usize).map(|k| (i, k)));
                        }
                    }
                } else {
                    let to = if to == 0 { from } else { to };
                    for s in from..=to {
                        targets.push(d.find(tag, s, line)?);
                    }
                }
                if targets.is_empty() {
                    return Err(err(line, "the LD card covers no segments"));
                }
                match kind {
                    5 => {
                        // Conductivity must cover whole elements.
                        let mut by_el: HashMap<usize, usize> = HashMap::new();
                        for (i, _) in &targets {
                            *by_el.entry(*i).or_default() += 1;
                        }
                        for (i, n) in by_el {
                            if n != d.elements[i].segments as usize {
                                return Err(err(line, "wire conductivity (LD 5) on part of a wire can't be imported"));
                            }
                            d.elements[i].sigma = Some(z1);
                        }
                    }
                    0 | 1 | 4 => {
                        let opt = |v: f64, unit: &str, key: &str| if v != 0.0 { format!("{key} = \"{} {unit}\"\n", lit(v)) } else { String::new() };
                        let body = match kind {
                            0 => format!("kind = \"series_rlc\"\n{}{}{}", opt(z1, "ohm", "r"), opt(z2, "H", "l"), opt(z3, "F", "c")),
                            1 => format!("kind = \"parallel_rlc\"\n{}{}{}", opt(z1, "ohm", "r"), opt(z2, "H", "l"), opt(z3, "F", "c")),
                            _ => format!("kind = \"impedance\"\nr = \"{} ohm\"\nx = \"{} ohm\"\n", lit(z1), lit(z2)),
                        };
                        if (kind == 0 || kind == 1) && z1 == 0.0 && z2 == 0.0 && z3 == 0.0 {
                            if kind == 0 {
                                // A series load of nothing is a short: no load.
                                d.warnings.push(format!("line {line}: an empty series load was dropped"));
                                continue;
                            }
                            return Err(err(line, "a parallel load with no R, L or C is an open circuit"));
                        }
                        let n0 = d.loads.len();
                        for (k, (i, s)) in targets.iter().enumerate() {
                            let (element, at) = d.elements[*i].placements()[*s].clone();
                            d.loads.push(Load {
                                id: format!("ld{}_{}", n0 + 1, k + 1),
                                element,
                                at,
                                body: body.clone(),
                            });
                        }
                    }
                    k => return Err(err(line, format!("LD type {k} (distributed loads) can't be imported yet"))),
                }
            }
            "TL" => {
                let (t1, s1, t2, s2) = (int(&f, 0), int(&f, 1), int(&f, 2), int(&f, 3));
                let z0 = num(&d, 4)?.value;
                let mut len = num(&d, 5)?.value;
                let shunt: f64 = (6..10).map(|i| num(&d, i).map(|n| n.value.abs())).sum::<Result<f64, _>>()?;
                if shunt != 0.0 {
                    return Err(err(line, "transmission lines with shunt admittances can't be imported"));
                }
                // A negative Z0 marks a crossed line.
                let crossed = z0 < 0.0;
                let z0 = z0.abs();
                if z0 == 0.0 {
                    return Err(err(line, "a transmission line needs a characteristic impedance"));
                }
                if len == 0.0 {
                    // NEC uses the straight-line distance between the segment centres.
                    let c = |t, s| -> Result<P3, ImportError> {
                        let (i, k) = d.find(t, s, line)?;
                        let (p, q) = d.elements[i].segments_m()[k];
                        Ok([0, 1, 2].map(|j| (p[j] + q[j]) / 2.0))
                    };
                    let (a, b) = (c(t1, s1)?, c(t2, s2)?);
                    len = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
                }
                let from = d.place(t1, s1, line)?;
                let to = d.place(t2, s2, line)?;
                let id = format!("tl{}", d.tlines.len() + 1);
                d.tlines.push(Tline {
                    id,
                    from,
                    to,
                    z0,
                    length: len,
                    crossed,
                });
            }
            "FR" => {
                if int(&f, 0) != 0 {
                    return Err(err(line, "logarithmic frequency steps (FR type 1) can't be imported"));
                }
                let n = int(&f, 1).max(1) as u32;
                d.sweeps.push(Sweep {
                    from: num(&d, 4)?,
                    step: num(&d, 5)?,
                    points: n,
                    far_field: None,
                });
            }
            "RP" => {
                if int(&f, 0) != 0 {
                    d.warnings.push(format!(
                        "line {line}: only normal-mode radiation patterns (RP type 0) are imported; this one was dropped"
                    ));
                    continue;
                }
                let (dth, dph) = (num(&d, 6)?.value, num(&d, 7)?.value);
                if d.sweeps.is_empty() {
                    // NEC's default frequency.
                    d.sweeps.push(Sweep {
                        from: Num::lit(299.8),
                        step: Num::lit(0.0),
                        points: 1,
                        far_field: None,
                    });
                }
                let s = d.sweeps.last_mut().expect("non-empty");
                let step = |x: f64| if x > 0.0 { x } else { 5.0 };
                s.far_field = Some((step(dth), step(dph)));
            }
            "EN" | "NX" => break,
            "PT" | "PL" | "XQ" | "KH" | "NE" | "NH" | "PQ" | "CP" | "WG" => {
                d.warnings.push(format!("line {line}: {card} only affects printing or solver options and was dropped"));
            }
            "EK" => d.warnings.push(format!(
                "line {line}: EK (the extended thin-wire kernel) is not used by Sommerfeld; results for thick wires may differ"
            )),
            other => return Err(err(line, format!("the {other} card can't be imported"))),
        }
    }
    if d.elements.is_empty() {
        return Err(err(1, "the deck has no geometry"));
    }
    Ok(Imported {
        sfd: write_sfd(&d, name),
        warnings: d.warnings,
    })
}

fn toml_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out += "\\\"",
            '\\' => out += "\\\\",
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn write_sfd(d: &Deck, name: &str) -> String {
    // The default unit: the most common GS scale among symbolic elements, if it is a unit.
    let mut counts: Vec<(f64, usize)> = Vec::new();
    for e in d
        .elements
        .iter()
        .filter(|e| !matches!(e.shape, Shape::Chords(_)))
    {
        match counts
            .iter_mut()
            .find(|(s, _)| (*s - e.scale).abs() < 1e-12 * s.abs())
        {
            Some(c) => c.1 += 1,
            None => counts.push((e.scale, 1)),
        }
    }
    let common = counts.iter().max_by_key(|c| c.1).map_or(1.0, |c| c.0);
    let unit = ["m", "cm", "mm", "um", "in", "ft"]
        .into_iter()
        .find(|u| units::unit(u).is_some_and(|u| (u.factor - common).abs() < 1e-12 * common))
        .unwrap_or("m");
    let factor = units::unit(unit).expect("unit").factor;

    // A length: bare in the default unit when its scale matches it, else in metres.
    let len = |n: &Num, scale: f64| -> String {
        if (scale - factor).abs() < 1e-12 * factor {
            if n.is_plain() {
                n.text.clone()
            } else {
                toml_str(&n.text)
            }
        } else if n.is_plain() {
            toml_str(&format!("{} m", lit(n.value * scale)))
        } else {
            toml_str(&format!("({})*{} m", n.text, lit(scale)))
        }
    };
    let metres = |v: f64| toml_str(&format!("{} m", lit(v)));

    let mut s = String::new();
    let _ = writeln!(
        s,
        "# Imported from {name} by Sommerfeld {}.",
        sommerfeld_model::VERSION
    );
    for w in &d.warnings {
        let _ = writeln!(s, "# Note: {w}");
    }
    let _ = writeln!(s, "\nsommerfeld = \"0.1\"\n\n[design]");
    let _ = writeln!(s, "name = {}", toml_str(name));
    if !d.description.is_empty() {
        let desc = d
            .description
            .join("\n")
            .replace('\\', "\\\\")
            .replace("\"\"\"", "\\\"\\\"\\\"");
        let _ = writeln!(s, "description = \"\"\"\n{desc}\n\"\"\"");
    }
    // The design frequency is evaluated before [params] (it defines lambda),
    // so it is always written as a number.
    let f0 = d.sweeps.first().map_or("299.8 MHz".to_string(), |sw| {
        format!("{} MHz", lit(sw.from.value))
    });
    let _ = writeln!(s, "frequency = {}", toml_str(&f0));
    let _ = writeln!(s, "units = \"{unit}\"");

    if !d.params.is_empty() {
        let _ = writeln!(s, "\n[params]");
        for (n, e) in &d.params {
            let _ = writeln!(s, "{n} = {}", toml_str(e));
        }
    }

    for e in &d.elements {
        let material = e
            .sigma
            .map(|sg| format!("material = {{ sigma = \"{} S/m\" }}\n", lit(sg)))
            .unwrap_or_default();
        match &e.shape {
            Shape::Wire(a, b) => {
                let p = |v: &[Num; 3]| {
                    format!(
                        "[{}, {}, {}]",
                        len(&v[0], e.scale),
                        len(&v[1], e.scale),
                        len(&v[2], e.scale)
                    )
                };
                let _ = write!(
                    s,
                    "\n[[wire]]\nid = \"{}\"\nfrom = {}\nto = {}\nradius = {}\nsegments = {}\n{material}",
                    e.id,
                    p(a),
                    p(b),
                    len(&e.radius, e.scale),
                    e.segments
                );
            }
            Shape::Arc { rada, a1, a2 } => {
                let ang = |n: &Num| {
                    if n.is_plain() {
                        toml_str(&format!("{} deg", n.text))
                    } else {
                        toml_str(&format!("deg({})", n.text))
                    }
                };
                let _ = write!(
                    s,
                    "\n[[arc]]\nid = \"{}\"\ncenter = [0, 0, 0]\nradius_arc = {}\nangles = [{}, {}]\nplane = \"xz\"\nradius = {}\nsegments = {}\n{material}",
                    e.id,
                    len(rada, e.scale),
                    ang(a1),
                    ang(a2),
                    len(&e.radius, e.scale),
                    e.segments
                );
            }
            Shape::Chords(c) => {
                for (k, (p, q)) in c.iter().enumerate() {
                    let pt =
                        |v: &P3| format!("[{}, {}, {}]", metres(v[0]), metres(v[1]), metres(v[2]));
                    let _ = write!(
                        s,
                        "\n[[wire]]\nid = \"{}_{}\"\nfrom = {}\nto = {}\nradius = {}\nsegments = 1\n{material}",
                        e.id,
                        k + 1,
                        pt(p),
                        pt(q),
                        metres(e.radius.value * e.scale)
                    );
                }
            }
        }
    }

    for src in &d.sources {
        let (re, im) = src.v;
        let _ = write!(
            s,
            "\n[[source]]\nid = \"{}\"\nwire = \"{}\"\nat = {}\n",
            src.id, src.element, src.at
        );
        let amp = re.hypot(im);
        if (amp - 1.0).abs() > 1e-15 || im != 0.0 {
            let _ = writeln!(s, "amplitude = {}", lit(amp));
        }
        if im != 0.0 || re < 0.0 {
            let _ = writeln!(s, "phase = \"{} deg\"", lit(im.atan2(re).to_degrees()));
        }
    }
    for l in &d.loads {
        let _ = write!(
            s,
            "\n[[load]]\nid = \"{}\"\nwire = \"{}\"\nat = {}\n{}",
            l.id, l.element, l.at, l.body
        );
    }
    for t in &d.tlines {
        let _ = write!(
            s,
            "\n[[tline]]\nid = \"{}\"\nfrom = {{ wire = \"{}\", at = {} }}\nto = {{ wire = \"{}\", at = {} }}\nz0 = \"{} ohm\"\nlength = {}\n{}",
            t.id,
            t.from.0,
            t.from.1,
            t.to.0,
            t.to.1,
            lit(t.z0),
            metres(t.length),
            if t.crossed { "crossed = true\n" } else { "" }
        );
    }
    if let Some(g) = &d.ground {
        let _ = write!(s, "\n[ground]\n{g}");
    }
    for (i, sw) in d.sweeps.iter().enumerate() {
        let mhz = |n: &Num| {
            if n.is_plain() {
                format!("{} MHz", n.text)
            } else {
                format!("({})*1 MHz", n.text)
            }
        };
        let to = if sw.points <= 1 || sw.step.value == 0.0 {
            mhz(&sw.from)
        } else if sw.from.is_plain() && sw.step.is_plain() {
            format!(
                "{} MHz",
                lit(sw.from.value + sw.step.value * (sw.points - 1) as f64)
            )
        } else {
            format!(
                "({} + {}*({}))*1 MHz",
                sw.from.text,
                sw.points - 1,
                sw.step.text
            )
        };
        let points = if sw.step.value == 0.0 { 1 } else { sw.points };
        let _ = write!(
            s,
            "\n[[analysis]]\nid = \"fr{}\"\nkind = \"sweep\"\nfrom = {}\nto = {}\npoints = {points}\n",
            i + 1,
            toml_str(&mhz(&sw.from)),
            toml_str(&to)
        );
        if let Some((dth, dph)) = sw.far_field {
            let _ = writeln!(
                s,
                "outputs = [\"impedance\", \"far_field\"]\nfar_field = {{ theta_step = \"{} deg\", phi_step = \"{} deg\" }}",
                lit(dth),
                lit(dph)
            );
        }
    }
    s
}
