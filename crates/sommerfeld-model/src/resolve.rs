// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Reading a `.sfd` file and resolving it to a [`Model`] (spec sections 2 and 3).
//!
//! The resolver reports every problem it can find rather than stopping at the
//! first, and never reports the same root cause twice: a value that depends on
//! a failed parameter fails silently.

use std::collections::{HashMap, HashSet};

use toml_edit::{Item, TableLike, Value};

use crate::diag::{Diagnostic, has_errors, suggest};
use crate::expr::{self, Expr, ExprError, Node, Scope};
use crate::geom::{self, Affine, Path, Vec3};
use crate::library;
use crate::model::*;
use crate::span::Span;
use crate::units::{self, C0, Dim, Quantity, Unit};

/// The format versions this reader understands: major 0, minor up to 1.
pub const FORMAT_MAJOR: u64 = 0;
/// See [`FORMAT_MAJOR`].
pub const FORMAT_MINOR: u64 = 1;

/// The result of resolving a file.
#[derive(Clone, Debug)]
pub struct Resolved {
    /// The model, present only if there were no errors.
    pub model: Option<Model>,
    /// Every diagnostic, in source order.
    pub diagnostics: Vec<Diagnostic>,
}

/// Parse and resolve the text of a design file.
pub fn resolve(src: &str) -> Resolved {
    let mut r = Resolver {
        src,
        diags: Vec::new(),
        scope: Scope::default(),
        unit: units::unit("m").expect("metre"),
        tline_loss: Vec::new(),
        z0: 50.0,
    };
    let model = match toml_edit::Document::parse(src) {
        Ok(doc) => {
            crate::ascii::check(src, doc.as_item(), &mut r.diags);
            r.document(doc.as_table())
        }
        Err(e) => {
            r.diags.push(
                Diagnostic::error("toml-syntax", e.message().trim().to_string())
                    .at(e.span().map(Span::from)),
            );
            None
        }
    };
    let mut diagnostics = r.diags;
    // A non-ASCII character is reported once, by the ASCII check, not again
    // as an expression error at the same place.
    let non_ascii: Vec<Span> = diagnostics
        .iter()
        .filter(|d| d.code == "non-ascii")
        .filter_map(|d| d.span)
        .collect();
    diagnostics
        .retain(|d| d.code == "non-ascii" || !d.span.is_some_and(|s| non_ascii.contains(&s)));
    diagnostics.sort_by_key(|d| d.span.map_or(0, |s| s.start));
    let model = if has_errors(&diagnostics) {
        None
    } else {
        model
    };
    Resolved { model, diagnostics }
}

const TOP_LEVEL: &[&str] = &[
    "sommerfeld",
    "design",
    "params",
    "points",
    "wire",
    "arc",
    "helix",
    "transform",
    "source",
    "load",
    "tline",
    "ground",
    "mesh",
    "analysis",
    "goal",
    "surface",
    "dielectric",
];

const ARRAY_TABLES: &[&str] = &[
    "wire",
    "arc",
    "helix",
    "transform",
    "source",
    "load",
    "tline",
    "analysis",
    "goal",
    "surface",
    "dielectric",
];

/// What a field's value must be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    Length,
    Frequency,
    Angle,
    Impedance,
    Inductance,
    Capacitance,
    Conductivity,
    Number,
}

impl Want {
    fn dim(self) -> Dim {
        match self {
            Want::Length => Dim::LENGTH,
            Want::Frequency => Dim::FREQUENCY,
            Want::Angle => Dim::ANGLE,
            Want::Impedance => Dim::IMPEDANCE,
            Want::Inductance => Dim::INDUCTANCE,
            Want::Capacitance => Dim::CAPACITANCE,
            Want::Conductivity => Dim::CONDUCTIVITY,
            Want::Number => Dim::NONE,
        }
    }

    fn example(self) -> &'static str {
        match self {
            Want::Length => "`3 mm`",
            Want::Frequency => "`915 MHz`",
            Want::Angle => "`45 deg`",
            Want::Impedance => "`50 ohm`",
            Want::Inductance => "`1 uH`",
            Want::Capacitance => "`2.2 pF`",
            Want::Conductivity => "`5.8e7 S/m`",
            Want::Number => "`2`",
        }
    }
}

/// A parsed expression together with where it sits in the file.
struct Parsed {
    expr: Expr,
    /// Span of the whole TOML value.
    span: Span,
    /// File offset of the expression text, if spans inside it map exactly.
    base: Option<usize>,
}

/// A table being read, with a description for messages.
#[derive(Clone, Copy)]
struct Tbl<'a> {
    t: &'a dyn TableLike,
    span: Option<Span>,
    ctx: &'a str,
}

impl<'a> Tbl<'a> {
    fn get(&self, k: &str) -> Option<&'a Item> {
        self.t.get(k).filter(|i| !i.is_none())
    }

    /// The span of the value at `k`, falling back to the key, then the table.
    fn span(&self, k: &str) -> Option<Span> {
        self.t
            .get_key_value(k)
            .and_then(|(key, item)| item.span().or_else(|| key.span()))
            .map(Span::from)
            .or(self.span)
    }

    fn key_span(&self, k: &str) -> Option<Span> {
        self.t
            .get_key_value(k)
            .and_then(|(key, _)| key.span())
            .map(Span::from)
            .or(self.span)
    }
}

fn item_span(item: &Item) -> Option<Span> {
    item.span().map(Span::from)
}

/// Whether `s` is a valid id. Element ids may also contain `-`.
fn valid_id(s: &str, dash: bool) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || (dash && c == '-'))
}

/// Tables from an array of tables (`[[wire]]`) or an inline array of inline tables.
fn tables(item: &Item) -> Option<Vec<(&dyn TableLike, Option<Span>)>> {
    match item {
        Item::ArrayOfTables(a) => Some(
            a.iter()
                .map(|t| (t as &dyn TableLike, t.span().map(Span::from)))
                .collect(),
        ),
        Item::Value(Value::Array(a)) => a
            .iter()
            .map(|v| {
                v.as_inline_table()
                    .map(|t| (t as &dyn TableLike, v.span().map(Span::from)))
            })
            .collect(),
        _ => None,
    }
}

struct Resolver<'s> {
    src: &'s str,
    diags: Vec<Diagnostic>,
    scope: Scope,
    unit: &'static Unit,
    /// Transmission-line `loss` values seen (a reserved feature).
    tline_loss: Vec<Reserved>,
    /// The design's default port impedance.
    z0: f64,
}

/// Raw geometry before transforms.
struct RawElement {
    element: Element,
    order: usize,
}

impl<'s> Resolver<'s> {
    fn err(
        &mut self,
        code: &'static str,
        msg: impl Into<String>,
        span: Option<Span>,
    ) -> &mut Diagnostic {
        self.diags.push(Diagnostic::error(code, msg).at(span));
        self.diags.last_mut().expect("just pushed")
    }

    fn warn(
        &mut self,
        code: &'static str,
        msg: impl Into<String>,
        span: Option<Span>,
    ) -> &mut Diagnostic {
        self.diags.push(Diagnostic::warning(code, msg).at(span));
        self.diags.last_mut().expect("just pushed")
    }

    fn help(&mut self, help: impl Into<String>) {
        if let Some(d) = self.diags.last_mut() {
            d.help = Some(help.into());
        }
    }

    // ------------------------------------------------------------ table shapes

    /// Report keys of `t` that are not in `allowed`.
    fn keys(&mut self, t: Tbl<'_>, allowed: &[&str]) {
        for (k, _) in t.t.iter() {
            if !allowed.contains(&k) {
                let span = t.key_span(k);
                self.err(
                    "unknown-key",
                    format!("unknown key '{k}' in {}", t.ctx),
                    span,
                );
                if let Some(s) = suggest(k, allowed.iter().copied()) {
                    self.help(format!("did you mean '{s}'?"));
                } else {
                    self.help(format!("{} takes: {}", t.ctx, allowed.join(", ")));
                }
            }
        }
    }

    fn table<'a>(&mut self, root: Tbl<'a>, key: &str) -> Option<Tbl<'a>> {
        let item = root.get(key)?;
        match item.as_table_like() {
            Some(t) => Some(Tbl {
                t,
                span: item_span(item).or_else(|| root.key_span(key)),
                ctx: "",
            }),
            None => {
                let span = root.span(key);
                self.err(
                    "wrong-type",
                    format!("'{key}' must be a table, written [{key}]"),
                    span,
                );
                None
            }
        }
    }

    fn require<'a>(&mut self, t: Tbl<'a>, key: &str) -> Option<&'a Item> {
        let item = t.get(key);
        if item.is_none() {
            let span = t.span;
            self.err("missing-key", format!("{} needs '{key}'", t.ctx), span);
        }
        item
    }

    fn string<'a>(&mut self, t: Tbl<'a>, key: &str) -> Option<&'a str> {
        let item = t.get(key)?;
        match item.as_str() {
            Some(s) => Some(s),
            None => {
                let span = t.span(key);
                self.err(
                    "wrong-type",
                    format!("'{key}' in {} must be a string", t.ctx),
                    span,
                );
                None
            }
        }
    }

    fn req_string<'a>(&mut self, t: Tbl<'a>, key: &str) -> Option<&'a str> {
        self.require(t, key)?;
        self.string(t, key)
    }

    fn bool(&mut self, t: Tbl<'_>, key: &str, default: bool) -> bool {
        let Some(item) = t.get(key) else {
            return default;
        };
        match item.as_bool() {
            Some(b) => b,
            None => {
                let span = t.span(key);
                self.err(
                    "wrong-type",
                    format!("'{key}' in {} must be true or false", t.ctx),
                    span,
                );
                default
            }
        }
    }

    fn int(&mut self, t: Tbl<'_>, key: &str, min: i64) -> Option<i64> {
        let item = t.get(key)?;
        let span = t.span(key);
        match item.as_integer() {
            Some(n) if n >= min => Some(n),
            Some(n) => {
                self.err(
                    "invalid-value",
                    format!("'{key}' must be at least {min}, not {n}"),
                    span,
                );
                None
            }
            None => {
                self.err(
                    "wrong-type",
                    format!("'{key}' in {} must be a whole number", t.ctx),
                    span,
                );
                None
            }
        }
    }

    fn enum_str<'a>(&mut self, t: Tbl<'a>, key: &str, options: &[&str]) -> Option<&'a str> {
        let s = self.string(t, key)?;
        if options.contains(&s) {
            return Some(s);
        }
        let span = t.span(key);
        self.err(
            "invalid-value",
            format!(
                "'{s}' is not a valid {key} in {}; expected {}",
                t.ctx,
                options.join(", ")
            ),
            span,
        );
        if let Some(sug) = suggest(s, options.iter().copied()) {
            self.help(format!("did you mean '{sug}'?"));
        }
        None
    }

    fn id(&mut self, t: Tbl<'_>, dash: bool) -> Option<String> {
        let s = self.req_string(t, "id")?;
        if !valid_id(s, dash) {
            let span = t.span("id");
            self.err("invalid-id", format!("'{s}' is not a valid id"), span);
            self.help(if dash {
                "ids start with a letter or _, then letters, digits, _ or -"
            } else {
                "ids start with a letter or _, then letters, digits or _"
            });
            return None;
        }
        Some(s.to_string())
    }

    // ------------------------------------------------------------ expressions

    fn parse_item(&mut self, item: &Item, span: Option<Span>, what: &str) -> Option<Parsed> {
        let span = item_span(item).or(span).unwrap_or_default();
        let literal = |v: f64| Expr {
            node: Node::Literal(Quantity::number(v)),
            span: Span::new(0, 0),
        };
        match item.as_value() {
            Some(Value::Integer(i)) => Some(Parsed {
                expr: literal(*i.value() as f64),
                span,
                base: None,
            }),
            Some(Value::Float(f)) => Some(Parsed {
                expr: literal(*f.value()),
                span,
                base: None,
            }),
            Some(Value::String(s)) => {
                let text = s.value();
                // Spans inside the string map exactly when the raw source between
                // the quotes is the same text (no escapes, single-line quotes).
                let base = self
                    .src
                    .get(span.start + 1..span.end.saturating_sub(1))
                    .filter(|raw| *raw == text)
                    .map(|_| span.start + 1);
                match expr::parse(text) {
                    Ok(expr) => Some(Parsed { expr, span, base }),
                    Err(e) => {
                        self.expr_error(e, span, base);
                        None
                    }
                }
            }
            _ => {
                self.err(
                    "wrong-type",
                    format!("{what} must be a number or an expression string"),
                    Some(span),
                );
                None
            }
        }
    }

    fn expr_error(&mut self, e: ExprError, span: Span, base: Option<usize>) {
        if e.silent {
            return;
        }
        let at = match base {
            Some(b) => Span::new(b + e.span.start, b + e.span.end.max(e.span.start + 1)),
            None => span,
        };
        let mut d = Diagnostic::error(e.code, e.message).at(at);
        if let Some(h) = e.help {
            d = d.help(h);
        }
        self.diags.push(d);
    }

    fn eval(&mut self, p: &Parsed) -> Option<Quantity> {
        match self.scope.eval(&p.expr) {
            Ok(q) => Some(q),
            Err(e) => {
                self.expr_error(e, p.span, p.base);
                None
            }
        }
    }

    /// Coerce to the wanted dimension. Plain numbers become lengths in the default unit.
    fn coerce(&mut self, q: Quantity, want: Want, span: Span, what: &str) -> Option<f64> {
        if q.dim == want.dim() {
            return Some(q.value);
        }
        if want == Want::Length && q.dim == Dim::NONE {
            return Some(q.value * self.unit.factor);
        }
        let wanted = want.dim().name();
        let got = q.dim.name();
        self.err(
            "dimension-mismatch",
            format!(
                "{what} must be {}, not {}",
                with_article(&wanted),
                with_article(&got)
            ),
            Some(span),
        );
        if q.dim == Dim::NONE {
            self.help(format!("add a unit, for example {}", want.example()));
        }
        None
    }

    fn value_item(
        &mut self,
        item: &Item,
        span: Option<Span>,
        want: Want,
        what: &str,
    ) -> Option<f64> {
        let p = self.parse_item(item, span, what)?;
        let q = self.eval(&p)?;
        self.coerce(q, want, p.span, what)
    }

    fn value(&mut self, t: Tbl<'_>, key: &str, want: Want) -> Option<f64> {
        let item = t.get(key)?;
        let what = format!("'{key}' in {}", t.ctx);
        self.value_item(item, t.span(key), want, &what)
    }

    fn req_value(&mut self, t: Tbl<'_>, key: &str, want: Want) -> Option<f64> {
        self.require(t, key)?;
        self.value(t, key, want)
    }

    fn positive(&mut self, t: Tbl<'_>, key: &str, want: Want, required: bool) -> Option<f64> {
        let v = if required {
            self.req_value(t, key, want)
        } else {
            self.value(t, key, want)
        }?;
        if v > 0.0 {
            Some(v)
        } else {
            let span = t.span(key);
            self.err(
                "invalid-value",
                format!("'{key}' in {} must be greater than zero", t.ctx),
                span,
            );
            None
        }
    }

    /// A point: `"@name"` or `[x, y, z]`.
    fn vec3_item(&mut self, item: &Item, span: Option<Span>, what: &str) -> Option<Vec3> {
        let span = item_span(item).or(span);
        if let Some(s) = item.as_str() {
            let name = s.trim().strip_prefix('@').unwrap_or("");
            if valid_id(name, false) {
                return match self.scope.points.get(name) {
                    Some(Some(p)) => Some(*p),
                    Some(None) => None,
                    None => {
                        self.err(
                            "unknown-reference",
                            format!("no point named '{name}' in [points]"),
                            span,
                        );
                        if let Some(sug) =
                            suggest(name, self.scope.points.keys().map(String::as_str))
                        {
                            self.help(format!("did you mean '@{sug}'?"));
                        }
                        None
                    }
                };
            }
        }
        let Some(arr) = item.as_array().filter(|a| a.len() == 3) else {
            self.err(
                "wrong-type",
                format!("{what} must be a named point such as \"@feed\" or [x, y, z]"),
                span,
            );
            return None;
        };
        let mut out = [0.0; 3];
        let mut ok = true;
        for (i, v) in arr.iter().enumerate() {
            let item = Item::Value(v.clone());
            let vs = v.span().map(Span::from);
            // Re-wrap keeps the span only through `vs`.
            match self.value_with_span(
                &item,
                vs,
                Want::Length,
                &format!("{what}, coordinate {}", ["x", "y", "z"][i]),
            ) {
                Some(x) => out[i] = x,
                None => ok = false,
            }
        }
        ok.then_some(out)
    }

    /// Like [`Self::value_item`], for an item whose own span was lost by cloning.
    fn value_with_span(
        &mut self,
        item: &Item,
        span: Option<Span>,
        want: Want,
        what: &str,
    ) -> Option<f64> {
        let mut p = self.parse_item(item, span, what)?;
        if let Some(s) = span {
            p.span = s;
            if item.is_str() {
                p.base = self
                    .src
                    .get(s.start + 1..s.end.saturating_sub(1))
                    .filter(|raw| Some(*raw) == item.as_str())
                    .map(|_| s.start + 1);
            }
        }
        let q = self.eval(&p)?;
        self.coerce(q, want, p.span, what)
    }

    fn vec3(&mut self, t: Tbl<'_>, key: &str) -> Option<Vec3> {
        let item = t.get(key)?;
        let what = format!("'{key}' in {}", t.ctx);
        self.vec3_item(item, t.span(key), &what)
    }

    /// An axis: `"x"`, `"y"`, `"z"` or a direction `[x, y, z]`.
    fn axis(&mut self, t: Tbl<'_>, key: &str, default: Vec3) -> Option<Vec3> {
        let Some(item) = t.get(key) else {
            return Some(default);
        };
        match item.as_str() {
            Some("x") => Some([1.0, 0.0, 0.0]),
            Some("y") => Some([0.0, 1.0, 0.0]),
            Some("z") => Some([0.0, 0.0, 1.0]),
            _ => {
                let v = self.vec3(t, key)?;
                match geom::normalize(v) {
                    Some(v) => Some(v),
                    None => {
                        let span = t.span(key);
                        self.err(
                            "invalid-value",
                            format!("'{key}' in {} has zero length", t.ctx),
                            span,
                        );
                        None
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------ the document

    fn document(&mut self, root: &toml_edit::Table) -> Option<Model> {
        let root = Tbl {
            t: root,
            span: None,
            ctx: "the file",
        };
        for (k, item) in root.t.iter() {
            if !TOP_LEVEL.contains(&k) {
                let span = root.key_span(k);
                self.err("unknown-key", format!("unknown top-level key '{k}'"), span);
                match suggest(k, TOP_LEVEL.iter().copied()) {
                    Some(s) => self.help(format!("did you mean '{s}'?")),
                    None => self.help(format!("the top-level keys are: {}", TOP_LEVEL.join(", "))),
                }
            } else if ARRAY_TABLES.contains(&k) && tables(item).is_none() {
                let span = root.key_span(k);
                self.err(
                    "wrong-type",
                    format!("'{k}' must be a list of tables, written [[{k}]]"),
                    span,
                );
            }
        }

        let version = self.version(root);
        let design = self.design(root);
        if let Some(d) = &design {
            self.scope.frequency = Some(d.frequency);
            self.z0 = d.z0;
        }
        let (params, points) = self.params_and_points(root);
        let mut elements = self.elements(root);
        self.transforms(root, &mut elements);
        let sources = self.sources(root, &elements);
        let loads = self.loads(root, &elements);
        let tlines = self.tlines(root, &elements, &sources);
        let ground = self.ground(root);
        let mesh = self.mesh(root, &elements);
        let analyses = self.analyses(root);
        let goals = self.goals(root, &analyses, &sources);
        let mut reserved = self.reserved(root);
        for e in &elements {
            if e.insulation.is_some() {
                reserved.push(Reserved {
                    feature: "insulation".into(),
                    id: Some(e.id.clone()),
                    span: e.span,
                });
            }
        }
        reserved.append(&mut self.tline_loss);

        Some(Model {
            format_version: version?,
            design: design?,
            params,
            points,
            elements,
            sources,
            loads,
            tlines,
            ground: ground?,
            mesh: mesh?,
            analyses,
            goals,
            reserved,
        })
    }

    fn version(&mut self, root: Tbl<'_>) -> Option<String> {
        let Some(item) = root.get("sommerfeld") else {
            self.err(
                "format-version",
                "the file needs a format version: sommerfeld = \"0.1\"",
                Some(Span::new(0, 0)),
            );
            self.help("add `sommerfeld = \"0.1\"` as the first line");
            return None;
        };
        let span = root.span("sommerfeld");
        let Some(s) = item.as_str() else {
            self.err(
                "format-version",
                "the format version must be a string such as \"0.1\"",
                span,
            );
            return None;
        };
        let parts: Vec<Option<u64>> = s.split('.').map(|p| p.parse().ok()).collect();
        let (major, minor) = match parts.as_slice() {
            [Some(a), Some(b)] | [Some(a), Some(b), Some(_)] => (*a, *b),
            _ => {
                self.err(
                    "format-version",
                    format!("'{s}' is not a format version; expected MAJOR.MINOR such as \"0.1\""),
                    span,
                );
                return None;
            }
        };
        if major > FORMAT_MAJOR {
            self.err(
                "format-version",
                format!("this file uses format {s}, which is newer than this version of Sommerfeld can read ({FORMAT_MAJOR}.{FORMAT_MINOR})"),
                span,
            );
            self.help("update Sommerfeld to open this file");
            return None;
        }
        if major == FORMAT_MAJOR && minor > FORMAT_MINOR {
            self.warn(
                "format-version",
                format!("this file uses format {s}, newer than {FORMAT_MAJOR}.{FORMAT_MINOR}; newer features may be reported as unknown keys"),
                span,
            );
        } else if major == FORMAT_MAJOR && minor < FORMAT_MINOR {
            self.err(
                "format-version",
                format!("format {s} doesn't exist; the first format is 0.1"),
                span,
            );
            return None;
        }
        Some(s.to_string())
    }

    fn design(&mut self, root: Tbl<'_>) -> Option<Design> {
        let Some(mut t) = self.table(root, "design") else {
            if root.get("design").is_none() {
                self.err(
                    "missing-key",
                    "the file needs a [design] table with the design frequency",
                    Some(Span::new(0, 0)),
                );
            }
            return None;
        };
        t.ctx = "[design]";
        self.keys(
            t,
            &["name", "description", "frequency", "units", "z0", "tags"],
        );
        let name = self.string(t, "name").map(str::to_string);
        let description = self.string(t, "description").map(str::to_string);
        if let Some(u) = self.string(t, "units") {
            match units::length_unit(u) {
                Some(unit) => self.unit = unit,
                None => {
                    let span = t.span("units");
                    self.err("invalid-value", format!("'{u}' is not a length unit"), span);
                    self.help("use one of m, cm, mm, um, in, ft");
                }
            }
        }
        let frequency = self.positive(t, "frequency", Want::Frequency, true);
        let z0 = if t.get("z0").is_some() {
            self.positive(t, "z0", Want::Impedance, false)
        } else {
            Some(50.0)
        };
        let mut tags = Vec::new();
        if let Some(item) = t.get("tags") {
            match item.as_array() {
                Some(a) if a.iter().all(|v| v.is_str()) => {
                    tags = a
                        .iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect();
                }
                _ => {
                    let span = t.span("tags");
                    self.err("wrong-type", "tags must be a list of strings", span);
                }
            }
        }
        let frequency = frequency?;
        Some(Design {
            name,
            description,
            frequency,
            lambda: C0 / frequency,
            units: self.unit.name,
            z0: z0?,
            tags,
        })
    }

    // ------------------------------------------------------------ params and points

    fn params_and_points(&mut self, root: Tbl<'_>) -> (Vec<Param>, Vec<Point>) {
        struct NodeDef {
            name: String,
            span: Span,
            point: bool,
            /// value (or x, y, z for points), then min, max, step for params.
            slots: Vec<Option<Parsed>>,
            vary: bool,
            doc: Option<String>,
            failed: bool,
        }
        let mut defs: Vec<NodeDef> = Vec::new();

        if let Some(mut t) = self.table(root, "params") {
            t.ctx = "[params]";
            for (name, item) in t.t.iter() {
                let span = t.key_span(name).unwrap_or_default();
                let mut failed = !self.check_name(name, span, "parameter");
                let mut def = NodeDef {
                    name: name.to_string(),
                    span,
                    point: false,
                    slots: Vec::new(),
                    vary: false,
                    doc: None,
                    failed: false,
                };
                if let Some(pt) = item.as_table_like() {
                    let ctx = format!("parameter '{name}'");
                    let pt = Tbl {
                        t: pt,
                        span: item_span(item).or(Some(span)),
                        ctx: &ctx,
                    };
                    self.keys(pt, &["value", "min", "max", "vary", "step", "doc"]);
                    if self.require(pt, "value").is_none() {
                        failed = true;
                    }
                    for k in ["value", "min", "max", "step"] {
                        let slot = pt.get(k).and_then(|i| {
                            self.parse_item(i, pt.span(k), &format!("'{k}' of {ctx}"))
                        });
                        if pt.get(k).is_some() && slot.is_none() {
                            failed = true;
                        }
                        def.slots.push(slot);
                    }
                    def.vary = self.bool(pt, "vary", false);
                    def.doc = self.string(pt, "doc").map(str::to_string);
                } else {
                    let slot = self.parse_item(item, Some(span), &format!("parameter '{name}'"));
                    failed |= slot.is_none();
                    def.slots = vec![slot, None, None, None];
                }
                def.failed = failed;
                defs.push(def);
            }
        }
        if let Some(mut t) = self.table(root, "points") {
            t.ctx = "[points]";
            for (name, item) in t.t.iter() {
                let span = t.key_span(name).unwrap_or_default();
                let mut failed = !self.check_name(name, span, "point");
                let mut slots = Vec::new();
                match item.as_array().filter(|a| a.len() == 3) {
                    Some(arr) => {
                        for v in arr.iter() {
                            let vs = v.span().map(Span::from);
                            let mut p = self.parse_item(
                                &Item::Value(v.clone()),
                                vs,
                                &format!("point '{name}'"),
                            );
                            if let (Some(p), Some(s)) = (p.as_mut(), vs) {
                                p.span = s;
                                p.base = self
                                    .src
                                    .get(s.start + 1..s.end.saturating_sub(1))
                                    .filter(|raw| Some(*raw) == v.as_str())
                                    .map(|_| s.start + 1);
                            }
                            failed |= p.is_none();
                            slots.push(p);
                        }
                    }
                    None => {
                        let vs = item_span(item).or(Some(span));
                        self.err(
                            "wrong-type",
                            format!("point '{name}' must be [x, y, z]"),
                            vs,
                        );
                        failed = true;
                        slots = vec![None, None, None];
                    }
                }
                defs.push(NodeDef {
                    name: name.to_string(),
                    span,
                    point: true,
                    slots,
                    vary: false,
                    doc: None,
                    failed,
                });
            }
        }

        // Dependency graph over params and points.
        let param_ix: HashMap<&str, usize> = defs
            .iter()
            .enumerate()
            .filter(|(_, d)| !d.point)
            .map(|(i, d)| (d.name.as_str(), i))
            .collect();
        let point_ix: HashMap<&str, usize> = defs
            .iter()
            .enumerate()
            .filter(|(_, d)| d.point)
            .map(|(i, d)| (d.name.as_str(), i))
            .collect();
        let edges: Vec<Vec<usize>> = defs
            .iter()
            .map(|d| {
                let mut out = Vec::new();
                for p in d.slots.iter().flatten() {
                    let r = expr::refs(&p.expr);
                    out.extend(
                        r.names
                            .iter()
                            .filter_map(|(n, _)| param_ix.get(n.as_str()).copied()),
                    );
                    out.extend(
                        r.points
                            .iter()
                            .filter_map(|(n, _)| point_ix.get(n.as_str()).copied()),
                    );
                }
                out
            })
            .collect();

        // Depth-first topological sort; a back edge is a cycle.
        let n = defs.len();
        let mut state = vec![0u8; n]; // 0 new, 1 on stack, 2 done
        let mut order = Vec::with_capacity(n);
        let mut in_cycle = vec![false; n];
        let mut stack: Vec<usize> = Vec::new();
        fn visit(
            i: usize,
            edges: &[Vec<usize>],
            state: &mut [u8],
            order: &mut Vec<usize>,
            stack: &mut Vec<usize>,
            cycles: &mut Vec<Vec<usize>>,
        ) {
            state[i] = 1;
            stack.push(i);
            for &j in &edges[i] {
                if state[j] == 1 {
                    let pos = stack.iter().position(|&s| s == j).expect("on stack");
                    cycles.push(stack[pos..].to_vec());
                } else if state[j] == 0 {
                    visit(j, edges, state, order, stack, cycles);
                }
            }
            stack.pop();
            state[i] = 2;
            order.push(i);
        }
        let mut cycles = Vec::new();
        for i in 0..n {
            if state[i] == 0 {
                visit(i, &edges, &mut state, &mut order, &mut stack, &mut cycles);
            }
        }
        for cycle in cycles {
            let names: Vec<String> = cycle
                .iter()
                .chain(cycle.first())
                .map(|&i| {
                    if defs[i].point {
                        format!("@{}", defs[i].name)
                    } else {
                        defs[i].name.clone()
                    }
                })
                .collect();
            let span = defs[cycle[0]].span;
            self.err(
                "dependency-cycle",
                format!("dependency cycle: {}", names.join(" -> ")),
                Some(span),
            );
            for i in cycle {
                in_cycle[i] = true;
            }
        }

        // Evaluate in dependency order.
        for d in &defs {
            if d.point {
                self.scope.points.insert(d.name.clone(), None);
            } else {
                self.scope.params.insert(d.name.clone(), None);
            }
        }
        let mut params = Vec::new();
        let mut points = Vec::new();
        let mut results: Vec<Option<Result<Param, Point>>> = (0..n).map(|_| None).collect();
        for &i in &order {
            let d = &defs[i];
            if d.failed || in_cycle[i] {
                continue;
            }
            if d.point {
                let mut pos = [0.0; 3];
                let mut ok = true;
                for (k, slot) in d.slots.iter().enumerate() {
                    let p = slot.as_ref().expect("parsed");
                    let what = format!("point '{}', coordinate {}", d.name, ["x", "y", "z"][k]);
                    match self
                        .eval(p)
                        .and_then(|q| self.coerce(q, Want::Length, p.span, &what))
                    {
                        Some(v) => pos[k] = v,
                        None => ok = false,
                    }
                }
                if ok {
                    self.scope.points.insert(d.name.clone(), Some(pos));
                    results[i] = Some(Err(Point {
                        name: d.name.clone(),
                        position: pos,
                        span: d.span,
                    }));
                }
            } else {
                let Some(value) = self.eval(d.slots[0].as_ref().expect("parsed")) else {
                    continue;
                };
                let mut bounds = [None, None, None];
                let mut ok = true;
                for (k, label) in [(1, "min"), (2, "max"), (3, "step")] {
                    if let Some(p) = &d.slots[k] {
                        match self.eval(p) {
                            Some(q) if q.dim == value.dim => bounds[k - 1] = Some(q.value),
                            Some(q) => {
                                self.err(
                                    "dimension-mismatch",
                                    format!(
                                        "{label} of parameter '{}' is {}, but its value is {}",
                                        d.name,
                                        with_article(&q.dim.name()),
                                        with_article(&value.dim.name())
                                    ),
                                    Some(p.span),
                                );
                                ok = false;
                            }
                            None => ok = false,
                        }
                    }
                }
                if !ok {
                    continue;
                }
                let [min, max, step] = bounds;
                if let (Some(lo), Some(hi)) = (min, max)
                    && lo > hi
                {
                    self.err(
                        "invalid-value",
                        format!("parameter '{}' has min greater than max", d.name),
                        Some(d.span),
                    );
                } else if min.is_some_and(|lo| value.value < lo)
                    || max.is_some_and(|hi| value.value > hi)
                {
                    let shown = units::display(value, self.unit);
                    self.warn(
                        "param-out-of-range",
                        format!(
                            "parameter '{}' = {shown} is outside its min/max range",
                            d.name
                        ),
                        Some(d.span),
                    );
                }
                if step.is_some_and(|s| s <= 0.0) {
                    self.err(
                        "invalid-value",
                        format!("the step of parameter '{}' must be positive", d.name),
                        Some(d.span),
                    );
                }
                self.scope.params.insert(d.name.clone(), Some(value));
                results[i] = Some(Ok(Param {
                    name: d.name.clone(),
                    value: value.value,
                    dimension: value.dim.name(),
                    min,
                    max,
                    vary: d.vary,
                    step,
                    doc: d.doc.clone(),
                    span: d.span,
                    dim: value.dim,
                }));
            }
        }
        for r in results.into_iter().flatten() {
            match r {
                Ok(p) => params.push(p),
                Err(p) => points.push(p),
            }
        }
        (params, points)
    }

    fn check_name(&mut self, name: &str, span: Span, what: &str) -> bool {
        if !valid_id(name, false) {
            self.err(
                "invalid-id",
                format!("'{name}' is not a valid {what} name"),
                Some(span),
            );
            self.help("names start with a letter or _, then letters, digits or _");
            return false;
        }
        if expr::is_reserved(name) {
            self.err(
                "invalid-id",
                format!("'{name}' is a built-in name or unit and can't name a {what}"),
                Some(span),
            );
            return false;
        }
        true
    }

    // ------------------------------------------------------------ geometry

    fn element_common(
        &mut self,
        t: Tbl<'_>,
    ) -> (
        Option<f64>,
        Material,
        Option<Option<u32>>,
        Option<Insulation>,
    ) {
        let radius = self.positive(t, "radius", Want::Length, true);
        let material = match t.get("material") {
            None => Material {
                name: "perfect".into(),
                conductivity: None,
            },
            Some(item) if item.is_str() => {
                let name = item.as_str().unwrap_or_default();
                match library::material(name) {
                    Some(c) => Material {
                        name: name.into(),
                        conductivity: c,
                    },
                    None => {
                        let span = t.span("material");
                        self.err("invalid-value", format!("unknown material '{name}'"), span);
                        let names: Vec<&str> = library::MATERIALS.iter().map(|(n, _)| *n).collect();
                        match suggest(name, names.iter().copied()) {
                            Some(s) => self.help(format!("did you mean '{s}'?")),
                            None => self.help(format!(
                                "known materials: {}; or give a conductivity: material = {{ sigma = \"5.8e7 S/m\" }}",
                                names.join(", ")
                            )),
                        }
                        Material {
                            name: name.into(),
                            conductivity: None,
                        }
                    }
                }
            }
            Some(item) => match item.as_table_like() {
                Some(mt) => {
                    let mt = Tbl {
                        t: mt,
                        span: t.span("material"),
                        ctx: "material",
                    };
                    self.keys(mt, &["sigma"]);
                    Material {
                        name: "custom".into(),
                        conductivity: self.positive(mt, "sigma", Want::Conductivity, true),
                    }
                }
                None => {
                    let span = t.span("material");
                    self.err(
                        "wrong-type",
                        "material must be a name or { sigma = ... }",
                        span,
                    );
                    Material {
                        name: "perfect".into(),
                        conductivity: None,
                    }
                }
            },
        };
        let segments = match t.get("segments") {
            None => Some(None),
            Some(item) if item.as_str() == Some("auto") => Some(None),
            Some(item) => match item.as_integer() {
                Some(n) if (1..=100_000).contains(&n) => Some(Some(n as u32)),
                _ => {
                    let span = t.span("segments");
                    self.err(
                        "invalid-value",
                        "segments must be \"auto\" or a whole number from 1",
                        span,
                    );
                    None
                }
            },
        };
        let insulation = match t.get("insulation") {
            None => None,
            Some(item) => match item.as_table_like() {
                Some(it) => {
                    let it = Tbl {
                        t: it,
                        span: t.span("insulation"),
                        ctx: "insulation",
                    };
                    self.keys(it, &["thickness", "eps_r"]);
                    let thickness = self.positive(it, "thickness", Want::Length, true);
                    let eps_r = self.req_value(it, "eps_r", Want::Number);
                    if eps_r.is_some_and(|e| e < 1.0) {
                        let span = it.span("eps_r");
                        self.err(
                            "invalid-value",
                            "eps_r of insulation must be at least 1",
                            span,
                        );
                    }
                    Some(Insulation {
                        thickness: thickness.unwrap_or(0.0),
                        eps_r: eps_r.unwrap_or(1.0),
                    })
                }
                None => {
                    let span = t.span("insulation");
                    self.err(
                        "wrong-type",
                        "insulation must be { thickness = ..., eps_r = ... }",
                        span,
                    );
                    None
                }
            },
        };
        (radius, material, segments, insulation)
    }

    fn elements(&mut self, root: Tbl<'_>) -> Vec<Element> {
        let mut raw: Vec<RawElement> = Vec::new();
        for kind in [ElementKind::Wire, ElementKind::Arc, ElementKind::Helix] {
            let Some(list) = root.get(kind.as_str()).and_then(tables) else {
                continue;
            };
            for (i, (t, span)) in list.into_iter().enumerate() {
                let ctx = format!("[[{}]] #{}", kind.as_str(), i + 1);
                let t = Tbl { t, span, ctx: &ctx };
                let id = self.id(t, true);
                let ctx = match &id {
                    Some(id) => format!("{} '{id}'", kind.as_str()),
                    None => ctx.clone(),
                };
                let t = Tbl { ctx: &ctx, ..t };
                let common = ["id", "radius", "material", "segments", "insulation"];
                let (path, end_spans) = match kind {
                    ElementKind::Wire => {
                        self.keys(t, &[&common[..], &["from", "to"]].concat());
                        self.require(t, "from");
                        self.require(t, "to");
                        let a = self.vec3(t, "from");
                        let b = self.vec3(t, "to");
                        let spans = [
                            t.span("from").unwrap_or_default(),
                            t.span("to").unwrap_or_default(),
                        ];
                        (
                            a.zip(b).map(|(start, end)| Path::Line { start, end }),
                            spans,
                        )
                    }
                    ElementKind::Arc => {
                        self.keys(
                            t,
                            &[&common[..], &["center", "radius_arc", "angles", "plane"]].concat(),
                        );
                        (self.arc(t), [t.span("angles").unwrap_or_default(); 2])
                    }
                    ElementKind::Helix => {
                        self.keys(
                            t,
                            &[
                                &common[..],
                                &[
                                    "base",
                                    "axis",
                                    "turns",
                                    "pitch",
                                    "radius_start",
                                    "radius_end",
                                    "sense",
                                ],
                            ]
                            .concat(),
                        );
                        (
                            self.helix(t),
                            [t.span("base").or(t.span).unwrap_or_default(); 2],
                        )
                    }
                };
                let (radius, material, segments, insulation) = self.element_common(t);
                let (Some(id), Some(path), Some(radius), Some(segments)) =
                    (id, path, radius, segments)
                else {
                    continue;
                };
                let id_span = t.span("id").unwrap_or_default();
                raw.push(RawElement {
                    order: span.map_or(id_span.start, |s| s.start),
                    element: Element {
                        id,
                        kind,
                        path,
                        radius,
                        material,
                        segments,
                        insulation,
                        copy_of: None,
                        span: id_span,
                        end_spans,
                    },
                });
            }
        }
        raw.sort_by_key(|r| r.order);
        let mut seen: HashMap<String, Span> = HashMap::new();
        let mut out = Vec::new();
        for r in raw {
            if seen.contains_key(&r.element.id) {
                self.err(
                    "duplicate-id",
                    format!("the id '{}' is used twice", r.element.id),
                    Some(r.element.span),
                );
                continue;
            }
            seen.insert(r.element.id.clone(), r.element.span);
            out.push(r.element);
        }
        out
    }

    fn arc(&mut self, t: Tbl<'_>) -> Option<Path> {
        self.require(t, "center");
        let center = self.vec3(t, "center");
        let radius = self.positive(t, "radius_arc", Want::Length, true);
        let plane = if t.get("plane").is_some() {
            self.enum_str(t, "plane", &["xy", "xz", "yz"])
        } else {
            Some("xz")
        };
        let angles = match self.require(t, "angles") {
            Some(item) => match item.as_array().filter(|a| a.len() == 2) {
                Some(a) => {
                    let mut out = [0.0; 2];
                    let mut ok = true;
                    for (i, v) in a.iter().enumerate() {
                        let what = format!("{} angle {}", t.ctx, ["start", "end"][i]);
                        match self.value_with_span(
                            &Item::Value(v.clone()),
                            v.span().map(Span::from),
                            Want::Angle,
                            &what,
                        ) {
                            Some(x) => out[i] = x,
                            None => ok = false,
                        }
                    }
                    ok.then_some(out)
                }
                None => {
                    let span = t.span("angles");
                    self.err(
                        "wrong-type",
                        "angles must be [start, end], for example [\"0 deg\", \"180 deg\"]",
                        span,
                    );
                    None
                }
            },
            None => None,
        };
        if let Some([a, b]) = angles
            && a == b
        {
            let span = t.span("angles");
            self.err(
                "invalid-value",
                "the arc's start and end angles are equal",
                span,
            );
            return None;
        }
        let (u, v) = match plane? {
            "xy" => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            "yz" => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
            _ => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        };
        let [start_angle, end_angle] = angles?;
        Some(Path::Arc {
            center: center?,
            radius: radius?,
            u,
            v,
            start_angle,
            end_angle,
        })
    }

    fn helix(&mut self, t: Tbl<'_>) -> Option<Path> {
        let base = if t.get("base").is_some() {
            self.vec3(t, "base")
        } else {
            Some([0.0; 3])
        };
        let axis = self.axis(t, "axis", [0.0, 0.0, 1.0]);
        let turns = self.positive(t, "turns", Want::Number, true);
        let pitch = self.positive(t, "pitch", Want::Length, true);
        let r0 = self.positive(t, "radius_start", Want::Length, true);
        let r1 = if t.get("radius_end").is_some() {
            self.positive(t, "radius_end", Want::Length, false)
        } else {
            r0
        };
        let sense = if t.get("sense").is_some() {
            self.enum_str(t, "sense", &["right", "left"])
        } else {
            Some("right")
        };
        let axis = axis?;
        let u = geom::perpendicular(axis);
        let mut v = geom::cross(axis, u);
        if sense? == "left" {
            v = geom::scale(v, -1.0);
        }
        Some(Path::Helix {
            base: base?,
            axis,
            u,
            v,
            turns: turns?,
            pitch: pitch?,
            radius_start: r0?,
            radius_end: r1?,
        })
    }

    fn transforms(&mut self, root: Tbl<'_>, elements: &mut Vec<Element>) {
        let Some(list) = root.get("transform").and_then(tables) else {
            return;
        };
        let mut next_copy: HashMap<String, usize> = HashMap::new();
        for (i, (t, span)) in list.into_iter().enumerate() {
            let ctx = format!("[[transform]] #{}", i + 1);
            let t = Tbl { t, span, ctx: &ctx };
            let Some(kind) = self.require(t, "kind").and_then(|_| {
                self.enum_str(
                    t,
                    "kind",
                    &[
                        "translate",
                        "rotate",
                        "mirror",
                        "rotate_copy",
                        "linear_copy",
                    ],
                )
            }) else {
                continue;
            };
            let extra: &[&str] = match kind {
                "translate" => &["offset", "copy"],
                "rotate" => &["axis", "angle", "origin", "copy"],
                "mirror" => &["plane", "origin", "copy"],
                "rotate_copy" => &["axis", "angle", "origin", "count"],
                _ => &["offset", "count"],
            };
            self.keys(t, &[&["kind", "wires"][..], extra].concat());

            // Selection: an id selects that element; a base id also selects its copies.
            let mut selected: Vec<usize> = Vec::new();
            match self.require(t, "wires").map(|i| i.as_array()) {
                Some(Some(arr)) => {
                    for v in arr.iter() {
                        let vs = v.span().map(Span::from);
                        let Some(id) = v.as_str() else {
                            self.err("wrong-type", "wires must be a list of ids", vs);
                            continue;
                        };
                        let hits: Vec<usize> = elements
                            .iter()
                            .enumerate()
                            .filter(|(_, e)| e.id == id || (!id.contains('#') && e.base() == id))
                            .map(|(i, _)| i)
                            .collect();
                        if hits.is_empty() {
                            self.err(
                                "unknown-reference",
                                format!("no wire, arc or helix with id '{id}'"),
                                vs,
                            );
                            if let Some(s) = suggest(id, elements.iter().map(|e| e.id.as_str())) {
                                self.help(format!("did you mean '{s}'?"));
                            }
                        }
                        for h in hits {
                            if !selected.contains(&h) {
                                selected.push(h);
                            }
                        }
                    }
                }
                Some(None) => {
                    let span = t.span("wires");
                    self.err(
                        "wrong-type",
                        "wires must be a list of ids, for example [\"radial\"]",
                        span,
                    );
                    continue;
                }
                None => continue,
            }

            let origin = if t.get("origin").is_some() {
                self.vec3(t, "origin")
            } else {
                Some([0.0; 3])
            };
            let count = if kind.ends_with("_copy") {
                self.require(t, "count");
                self.int(t, "count", 2)
            } else {
                Some(1)
            };
            let copy = kind.ends_with("_copy") || self.bool(t, "copy", false);
            // `maps[k]` gives the placement of copy k (k = 1 is the first copy).
            let step: Option<Affine> = match kind {
                "translate" | "linear_copy" => {
                    self.require(t, "offset");
                    self.vec3(t, "offset").map(Affine::translate)
                }
                "rotate" | "rotate_copy" => {
                    let axis = self.axis(t, "axis", [0.0, 0.0, 1.0]);
                    let angle = if kind == "rotate" {
                        self.require(t, "angle");
                        self.value(t, "angle", Want::Angle)
                    } else if t.get("angle").is_some() {
                        self.value(t, "angle", Want::Angle)
                    } else {
                        count.map(|n| std::f64::consts::TAU / n as f64)
                    };
                    match (axis, angle, origin) {
                        (Some(ax), Some(an), Some(o)) => Some(Affine::rotate(ax, an, o)),
                        _ => None,
                    }
                }
                _ => {
                    self.require(t, "plane");
                    let normal = match self.enum_str(t, "plane", &["xy", "xz", "yz"]) {
                        Some("xy") => Some([0.0, 0.0, 1.0]),
                        Some("xz") => Some([0.0, 1.0, 0.0]),
                        Some(_) => Some([1.0, 0.0, 0.0]),
                        None => None,
                    };
                    normal.zip(origin).map(|(n, o)| Affine::mirror(n, o))
                }
            };
            let (Some(step), Some(count)) = (step, count) else {
                continue;
            };
            if !copy {
                for &i in &selected {
                    elements[i].path = elements[i].path.transformed(&step);
                }
                continue;
            }
            let copies = if kind.ends_with("_copy") {
                count as usize - 1
            } else {
                1
            };
            for &i in &selected {
                let mut placed = elements[i].path.clone();
                for _ in 0..copies {
                    placed = placed.transformed(&step);
                    let base = elements[i].base().to_string();
                    let n = next_copy.entry(base.clone()).or_insert(2);
                    let mut id = format!("{base}#{n}");
                    while elements.iter().any(|e| e.id == id) {
                        *n += 1;
                        id = format!("{base}#{n}");
                    }
                    *n += 1;
                    let mut e = elements[i].clone();
                    e.copy_of = Some(elements[i].id.clone());
                    e.id = id;
                    e.path = placed.clone();
                    elements.push(e);
                }
            }
        }
    }

    // ------------------------------------------------------------ ports and loads

    fn element_ref(&mut self, t: Tbl<'_>, key: &str, elements: &[Element]) -> Option<String> {
        let id = self.req_string(t, key)?;
        if elements.iter().any(|e| e.id == id) {
            return Some(id.to_string());
        }
        let span = t.span(key);
        self.err(
            "unknown-reference",
            format!("no wire, arc or helix with id '{id}'"),
            span,
        );
        if let Some(s) = suggest(id, elements.iter().map(|e| e.id.as_str())) {
            self.help(format!("did you mean '{s}'?"));
        }
        None
    }

    fn placement(&mut self, t: Tbl<'_>, key: &str, distributed: bool) -> Option<Placement> {
        let item = self.require(t, key)?;
        match item.as_str() {
            Some("start") => return Some(Placement::Start),
            Some("end") => return Some(Placement::End),
            Some("center") => return Some(Placement::Center),
            Some("distributed") if distributed => return Some(Placement::Distributed),
            _ => {}
        }
        let what = format!("'{key}' in {}", t.ctx);
        let p = self.parse_item(item, t.span(key), &what)?;
        let q = self.eval(&p)?;
        let span = Some(p.span);
        match q.dim {
            Dim::NONE if (0.0..=1.0).contains(&q.value) => Some(Placement::Fraction(q.value)),
            Dim::NONE => {
                self.err(
                    "invalid-value",
                    format!("{what} is a fraction of the wire and must be 0 to 1"),
                    span,
                );
                self.help("for a distance from the start, give a length such as \"123 mm\"");
                None
            }
            Dim::LENGTH if q.value >= 0.0 => Some(Placement::Distance(q.value)),
            Dim::LENGTH => {
                self.err(
                    "invalid-value",
                    format!("{what} must not be negative"),
                    span,
                );
                None
            }
            d => {
                self.err(
                    "dimension-mismatch",
                    format!("{what} must be \"start\", \"end\", \"center\", a fraction or a length, not {}", with_article(&d.name())),
                    span,
                );
                None
            }
        }
    }

    fn unique(
        &mut self,
        seen: &mut HashSet<String>,
        id: &str,
        span: Option<Span>,
        what: &str,
    ) -> bool {
        if seen.insert(id.to_string()) {
            true
        } else {
            self.err(
                "duplicate-id",
                format!("two {what}s have the id '{id}'"),
                span,
            );
            false
        }
    }

    fn sources(&mut self, root: Tbl<'_>, elements: &[Element]) -> Vec<Source> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let Some(list) = root.get("source").and_then(tables) else {
            return out;
        };
        for (i, (t, span)) in list.into_iter().enumerate() {
            let ctx = format!("[[source]] #{}", i + 1);
            let t = Tbl { t, span, ctx: &ctx };
            self.keys(t, &["id", "wire", "at", "kind", "z0", "amplitude", "phase"]);
            let id = self.id(t, false);
            let element = self.element_ref(t, "wire", elements);
            let at = self.placement(t, "at", false);
            let kind = if t.get("kind").is_some() {
                self.enum_str(t, "kind", &["voltage"])
            } else {
                Some("voltage")
            };
            let z0 = if t.get("z0").is_some() {
                self.positive(t, "z0", Want::Impedance, false)
            } else {
                Some(self.z0)
            };
            let amplitude = if t.get("amplitude").is_some() {
                self.value(t, "amplitude", Want::Number)
            } else {
                Some(1.0)
            };
            let phase = if t.get("phase").is_some() {
                self.value(t, "phase", Want::Angle)
            } else {
                Some(0.0)
            };
            let (
                Some(id),
                Some(element),
                Some(at),
                Some(kind),
                Some(z0),
                Some(amplitude),
                Some(phase),
            ) = (id, element, at, kind, z0, amplitude, phase)
            else {
                continue;
            };
            let id_span = t.span("id").unwrap_or_default();
            if !self.unique(&mut seen, &id, Some(id_span), "source") {
                continue;
            }
            out.push(Source {
                id,
                element,
                at,
                kind: kind.into(),
                z0,
                amplitude,
                phase,
                span: id_span,
                at_span: t.span("at").unwrap_or_default(),
            });
        }
        out
    }

    fn loads(&mut self, root: Tbl<'_>, elements: &[Element]) -> Vec<Load> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let Some(list) = root.get("load").and_then(tables) else {
            return out;
        };
        for (i, (t, span)) in list.into_iter().enumerate() {
            let ctx = format!("[[load]] #{}", i + 1);
            let t = Tbl { t, span, ctx: &ctx };
            self.keys(t, &["id", "wire", "at", "kind", "r", "l", "c", "x"]);
            let id = self.id(t, false);
            let element = self.element_ref(t, "wire", elements);
            let at = self.placement(t, "at", true);
            let kind = self.require(t, "kind").and_then(|_| {
                self.enum_str(t, "kind", &["series_rlc", "parallel_rlc", "impedance"])
            });
            let value = match kind {
                Some("impedance") => {
                    if t.get("l").is_some() || t.get("c").is_some() {
                        let span = t.span;
                        self.err(
                            "invalid-value",
                            "an impedance load takes r and x, not l or c",
                            span,
                        );
                    }
                    if t.get("r").is_none() && t.get("x").is_none() {
                        let span = t.span;
                        self.err("missing-key", "an impedance load needs r, x or both", span);
                    }
                    let r = if t.get("r").is_some() {
                        self.value(t, "r", Want::Impedance)
                    } else {
                        Some(0.0)
                    };
                    let x = if t.get("x").is_some() {
                        self.value(t, "x", Want::Impedance)
                    } else {
                        Some(0.0)
                    };
                    r.zip(x).map(|(r, x)| LoadValue::Impedance { r, x })
                }
                Some(k) => {
                    if t.get("x").is_some() {
                        let span = t.span("x");
                        self.err("invalid-value", "x is only for kind = \"impedance\"", span);
                    }
                    if ["r", "l", "c"].iter().all(|k| t.get(k).is_none()) {
                        let span = t.span;
                        self.err(
                            "missing-key",
                            format!("a {k} load needs at least one of r, l and c"),
                            span,
                        );
                    }
                    let r = t.get("r").map(|_| self.value(t, "r", Want::Impedance));
                    let l = t.get("l").map(|_| self.value(t, "l", Want::Inductance));
                    let c = t.get("c").map(|_| self.value(t, "c", Want::Capacitance));
                    let failed = [r, l, c].iter().any(|v| matches!(v, Some(None)));
                    let (r, l, c) = (r.flatten(), l.flatten(), c.flatten());
                    (!failed).then(|| {
                        if k == "series_rlc" {
                            LoadValue::SeriesRlc { r, l, c }
                        } else {
                            LoadValue::ParallelRlc { r, l, c }
                        }
                    })
                }
                None => None,
            };
            let (Some(id), Some(element), Some(at), Some(value)) = (id, element, at, value) else {
                continue;
            };
            let id_span = t.span("id").unwrap_or_default();
            if !self.unique(&mut seen, &id, Some(id_span), "load") {
                continue;
            }
            out.push(Load {
                id,
                element,
                at,
                value,
                span: id_span,
                at_span: t.span("at").unwrap_or_default(),
            });
        }
        out
    }

    fn tline_end(
        &mut self,
        t: Tbl<'_>,
        key: &str,
        elements: &[Element],
        sources: &[Source],
    ) -> Option<TlineEnd> {
        let item = self.require(t, key)?;
        if let Some(id) = item.as_str() {
            if sources.iter().any(|s| s.id == id) {
                return Some(TlineEnd::Port { id: id.into() });
            }
            let span = t.span(key);
            self.err(
                "unknown-reference",
                format!("no source with id '{id}'"),
                span,
            );
            self.help("a transmission line end is a source id or { wire = \"...\", at = ... }");
            return None;
        }
        let Some(et) = item.as_table_like() else {
            let span = t.span(key);
            self.err(
                "wrong-type",
                format!("'{key}' must be a source id or {{ wire = \"...\", at = ... }}"),
                span,
            );
            return None;
        };
        let ctx = format!("'{key}' of {}", t.ctx);
        let et = Tbl {
            t: et,
            span: t.span(key),
            ctx: &ctx,
        };
        self.keys(et, &["wire", "at"]);
        let element = self.element_ref(et, "wire", elements);
        let at = self.placement(et, "at", false);
        Some(TlineEnd::Segment {
            element: element?,
            at: at?,
        })
    }

    fn tlines(&mut self, root: Tbl<'_>, elements: &[Element], sources: &[Source]) -> Vec<Tline> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let Some(list) = root.get("tline").and_then(tables) else {
            return out;
        };
        for (i, (t, span)) in list.into_iter().enumerate() {
            let ctx = format!("[[tline]] #{}", i + 1);
            let t = Tbl { t, span, ctx: &ctx };
            self.keys(
                t,
                &[
                    "id",
                    "from",
                    "to",
                    "z0",
                    "length",
                    "velocity_factor",
                    "loss",
                    "crossed",
                ],
            );
            let id = self.id(t, false);
            let from = self.tline_end(t, "from", elements, sources);
            let to = self.tline_end(t, "to", elements, sources);
            let z0 = self.positive(t, "z0", Want::Impedance, true);
            let length = self.req_value(t, "length", Want::Length);
            let crossed = self.bool(t, "crossed", false);
            if length.is_some_and(|l| l < 0.0) {
                let span = t.span("length");
                self.err(
                    "invalid-value",
                    "a transmission line length can't be negative",
                    span,
                );
            }
            let vf = if t.get("velocity_factor").is_some() {
                self.value(t, "velocity_factor", Want::Number)
            } else {
                Some(1.0)
            };
            if vf.is_some_and(|v| v <= 0.0 || v > 1.0) {
                let span = t.span("velocity_factor");
                self.err(
                    "invalid-value",
                    "velocity_factor must be greater than 0 and at most 1",
                    span,
                );
            }
            if t.get("loss").is_some() {
                self.value(t, "loss", Want::Number);
                self.tline_loss.push(Reserved {
                    feature: "tline loss".into(),
                    id: id.clone(),
                    span: t.span("loss").unwrap_or_default(),
                });
            }
            let (Some(id), Some(from), Some(to), Some(z0), Some(length), Some(velocity_factor)) =
                (id, from, to, z0, length, vf)
            else {
                continue;
            };
            let id_span = t.span("id").unwrap_or_default();
            if !self.unique(&mut seen, &id, Some(id_span), "transmission line") {
                continue;
            }
            out.push(Tline {
                id,
                from,
                to,
                z0,
                length,
                velocity_factor,
                crossed,
                span: id_span,
            });
        }
        out
    }

    // ------------------------------------------------------------ ground, mesh, analyses

    fn ground(&mut self, root: Tbl<'_>) -> Option<Ground> {
        let free = Ground {
            kind: GroundKind::FreeSpace,
            model: None,
            eps_r: None,
            sigma: None,
            preset: None,
            span: None,
        };
        let Some(mut t) = self.table(root, "ground") else {
            return root.get("ground").is_none().then_some(free);
        };
        t.ctx = "[ground]";
        self.keys(t, &["kind", "model", "eps_r", "sigma", "preset"]);
        let preset = self.string(t, "preset");
        let preset_vals = match preset {
            Some(p) => match library::ground(p) {
                Some(v) => Some(v),
                None => {
                    let span = t.span("preset");
                    self.err(
                        "invalid-value",
                        format!("unknown ground preset '{p}'"),
                        span,
                    );
                    let names: Vec<&str> = library::GROUNDS.iter().map(|g| g.0).collect();
                    match suggest(p, names.iter().copied()) {
                        Some(s) => self.help(format!("did you mean '{s}'?")),
                        None => self.help(format!("presets: {}", names.join(", "))),
                    }
                    return None;
                }
            },
            None => None,
        };
        let kind = match t.get("kind") {
            Some(_) => match self.enum_str(t, "kind", &["free_space", "perfect", "real"])? {
                "free_space" => GroundKind::FreeSpace,
                "perfect" => GroundKind::Perfect,
                _ => GroundKind::Real,
            },
            None if preset.is_some() => GroundKind::Real,
            None => {
                let span = t.span;
                self.err(
                    "missing-key",
                    "[ground] needs kind = \"free_space\", \"perfect\" or \"real\"",
                    span,
                );
                return None;
            }
        };
        if kind != GroundKind::Real {
            for k in ["model", "eps_r", "sigma", "preset"] {
                if t.get(k).is_some() {
                    let span = t.key_span(k);
                    self.err(
                        "invalid-value",
                        format!("'{k}' only applies to kind = \"real\""),
                        span,
                    );
                }
            }
            return Some(Ground {
                kind,
                span: t.span,
                ..free
            });
        }
        let model = match t.get("model") {
            Some(_) => match self.enum_str(t, "model", &["sommerfeld", "reflection"])? {
                "sommerfeld" => GroundModel::Sommerfeld,
                _ => GroundModel::Reflection,
            },
            None => GroundModel::Sommerfeld,
        };
        let eps_r = if t.get("eps_r").is_some() {
            self.value(t, "eps_r", Want::Number)
        } else {
            preset_vals.map(|v| v.0)
        };
        let sigma = if t.get("sigma").is_some() {
            self.value(t, "sigma", Want::Conductivity)
        } else {
            preset_vals.map(|v| v.1)
        };
        if eps_r.is_none() || sigma.is_none() {
            if (t.get("eps_r").is_none() || t.get("sigma").is_none()) && preset.is_none() {
                let span = t.span;
                self.err(
                    "missing-key",
                    "real ground needs eps_r and sigma, or a preset",
                    span,
                );
                self.help(
                    "for example preset = \"average\", or eps_r = 13 and sigma = \"0.005 S/m\"",
                );
            }
            return None;
        }
        if eps_r.is_some_and(|e| e < 1.0) {
            let span = t.span("eps_r");
            self.err("invalid-value", "eps_r must be at least 1", span);
        }
        if sigma.is_some_and(|s| s < 0.0) {
            let span = t.span("sigma");
            self.err("invalid-value", "sigma can't be negative", span);
        }
        Some(Ground {
            kind,
            model: Some(model),
            eps_r,
            sigma,
            preset: preset.map(str::to_string),
            span: t.span,
        })
    }

    fn density(&mut self, s: &str, span: Option<Span>) -> Option<Density> {
        let per = match s {
            "coarse" => Some(10.0),
            "standard" => Some(20.0),
            "fine" => Some(40.0),
            _ => s
                .strip_prefix("lambda/")
                .and_then(|n| n.trim().parse::<f64>().ok())
                .filter(|n| n.is_finite() && *n > 0.0),
        };
        match per {
            Some(per_wavelength) => Some(Density {
                name: s.into(),
                per_wavelength,
            }),
            None => {
                self.err(
                    "invalid-value",
                    format!("'{s}' is not a mesh density"),
                    span,
                );
                self.help(
                    "use coarse, standard, fine, or segments per wavelength such as \"lambda/40\"",
                );
                None
            }
        }
    }

    fn mesh(&mut self, root: Tbl<'_>, elements: &[Element]) -> Option<MeshSettings> {
        let standard = Density {
            name: "standard".into(),
            per_wavelength: 20.0,
        };
        let Some(mut t) = self.table(root, "mesh") else {
            return root.get("mesh").is_none().then_some(MeshSettings {
                density: standard,
                overrides: Vec::new(),
            });
        };
        t.ctx = "[mesh]";
        self.keys(t, &["density", "overrides"]);
        let density = match self.string(t, "density") {
            Some(s) => self.density(s, t.span("density"))?,
            None => standard,
        };
        let mut overrides = Vec::new();
        if let Some(item) = t.get("overrides") {
            let Some(ot) = item.as_table_like() else {
                let span = t.span("overrides");
                self.err("wrong-type", "overrides must be a table of id = density, for example { radiator = \"fine\" }", span);
                return None;
            };
            for (id, v) in ot.iter() {
                let span = ot
                    .get_key_value(id)
                    .and_then(|(k, _)| k.span())
                    .map(Span::from);
                if !elements.iter().any(|e| e.id == id || e.base() == id) {
                    self.err(
                        "unknown-reference",
                        format!("no wire, arc or helix with id '{id}'"),
                        span,
                    );
                    continue;
                }
                match v.as_str() {
                    Some(s) => {
                        if let Some(d) = self.density(s, item_span(v)) {
                            overrides.push((id.to_string(), d));
                        }
                    }
                    None => {
                        self.err(
                            "wrong-type",
                            "a mesh override must be a density string",
                            item_span(v),
                        );
                    }
                }
            }
        }
        Some(MeshSettings { density, overrides })
    }

    fn analyses(&mut self, root: Tbl<'_>) -> Vec<Analysis> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let Some(list) = root.get("analysis").and_then(tables) else {
            return out;
        };
        for (i, (t, span)) in list.into_iter().enumerate() {
            let ctx = format!("[[analysis]] #{}", i + 1);
            let t = Tbl { t, span, ctx: &ctx };
            let id = self.id(t, false);
            let Some(kind) = self.require(t, "kind").and_then(|_| {
                self.enum_str(
                    t,
                    "kind",
                    &["sweep", "param_sweep", "optimize", "convergence"],
                )
            }) else {
                continue;
            };
            let kind = match kind {
                "sweep" => AnalysisKind::Sweep,
                "param_sweep" => AnalysisKind::ParamSweep,
                "optimize" => AnalysisKind::Optimize,
                _ => AnalysisKind::Convergence,
            };
            let mut sweep = None;
            let mut outputs = vec!["impedance".to_string()];
            let mut far_field = None;
            let mut convergence = None;
            if kind == AnalysisKind::Sweep {
                self.keys(
                    t,
                    &["id", "kind", "from", "to", "points", "outputs", "far_field"],
                );
                let from = self.positive(t, "from", Want::Frequency, true);
                let to = self.positive(t, "to", Want::Frequency, true);
                self.require(t, "points");
                let points = self.int(t, "points", 1);
                if let (Some(f), Some(tt)) = (from, to)
                    && f > tt
                {
                    let span = t.span("to");
                    self.err(
                        "invalid-value",
                        "the sweep's 'to' frequency is below its 'from' frequency",
                        span,
                    );
                    continue;
                }
                if let Some(item) = t.get("outputs") {
                    const KNOWN: &[&str] = &["impedance", "currents", "far_field"];
                    match item.as_array() {
                        Some(a) => {
                            outputs.clear();
                            for v in a.iter() {
                                match v.as_str() {
                                    Some(s) if KNOWN.contains(&s) => outputs.push(s.into()),
                                    _ => {
                                        self.err(
                                            "invalid-value",
                                            format!(
                                                "unknown output {v}; expected {}",
                                                KNOWN.join(", ")
                                            ),
                                            v.span().map(Span::from),
                                        );
                                    }
                                }
                            }
                        }
                        None => {
                            let span = t.span("outputs");
                            self.err(
                                "wrong-type",
                                "outputs must be a list such as [\"impedance\", \"currents\"]",
                                span,
                            );
                        }
                    }
                }
                if let Some(item) = t.get("far_field") {
                    match item.as_table_like() {
                        Some(ft) => {
                            let ft = Tbl {
                                t: ft,
                                span: t.span("far_field"),
                                ctx: "far_field",
                            };
                            self.keys(ft, &["theta_step", "phi_step"]);
                            let deg5 = 5f64.to_radians();
                            let th = if ft.get("theta_step").is_some() {
                                self.positive(ft, "theta_step", Want::Angle, false)
                            } else {
                                Some(deg5)
                            };
                            let ph = if ft.get("phi_step").is_some() {
                                self.positive(ft, "phi_step", Want::Angle, false)
                            } else {
                                Some(deg5)
                            };
                            if let (Some(theta_step), Some(phi_step)) = (th, ph) {
                                far_field = Some(FarField {
                                    theta_step,
                                    phi_step,
                                });
                            }
                        }
                        None => {
                            let span = t.span("far_field");
                            self.err(
                                "wrong-type",
                                "far_field must be a table such as { theta_step = \"5 deg\" }",
                                span,
                            );
                        }
                    }
                }
                match (from, to, points) {
                    (Some(from), Some(to), Some(points)) => {
                        sweep = Some(Sweep {
                            from,
                            to,
                            points: points.min(u32::MAX as i64) as u32,
                        })
                    }
                    _ => continue,
                }
            } else if kind == AnalysisKind::Convergence {
                self.keys(t, &["id", "kind", "of", "factor"]);
                let of = self.req_string(t, "of").map(str::to_string);
                let factor = if t.get("factor").is_some() {
                    self.value(t, "factor", Want::Number)
                } else {
                    Some(2.0)
                };
                if factor.is_some_and(|f| f <= 1.0) {
                    let span = t.span("factor");
                    self.err(
                        "invalid-value",
                        "the convergence factor must be greater than 1",
                        span,
                    );
                }
                match (of, factor) {
                    (Some(of), Some(factor)) => {
                        convergence = Some(ConvergenceSpec {
                            of,
                            factor,
                            of_span: t.span("of").unwrap_or_default(),
                        })
                    }
                    _ => continue,
                }
            } else {
                let span = t.key_span("kind");
                let when = "v0.2";
                self.diags.push(
                    Diagnostic::info(
                        "not-checked-yet",
                        format!(
                            "{} analyses arrive in {when}; their settings are not checked yet",
                            t.get("kind").and_then(Item::as_str).unwrap_or("")
                        ),
                    )
                    .at(span),
                );
            }
            let Some(id) = id else { continue };
            let id_span = t.span("id").unwrap_or_default();
            if !self.unique(&mut seen, &id, Some(id_span), "analysis") {
                continue;
            }
            out.push(Analysis {
                id,
                kind,
                sweep,
                outputs,
                far_field,
                convergence,
                span: id_span,
            });
        }
        // A convergence analysis must name a sweep.
        let sweeps: Vec<String> = out
            .iter()
            .filter(|a| a.kind == AnalysisKind::Sweep)
            .map(|a| a.id.clone())
            .collect();
        for a in &out {
            if let Some(c) = &a.convergence
                && !sweeps.contains(&c.of)
            {
                self.err(
                    "unknown-reference",
                    format!(
                        "convergence analysis '{}' checks '{}', which is not a sweep",
                        a.id, c.of
                    ),
                    Some(c.of_span),
                );
            }
        }
        out
    }

    fn goals(&mut self, root: Tbl<'_>, analyses: &[Analysis], sources: &[Source]) -> Vec<Goal> {
        const METRICS: &[&str] = &[
            "swr",
            "return_loss",
            "impedance_real",
            "impedance_imag",
            "gain",
            "directivity",
            "front_to_back",
            "efficiency",
            "beamwidth",
            "beamwidth_elevation",
            "takeoff_angle",
            "rhcp_gain",
            "lhcp_gain",
        ];
        const PORT_METRICS: &[&str] = &["swr", "return_loss", "impedance_real", "impedance_imag"];
        let mut out = Vec::new();
        let Some(list) = root.get("goal").and_then(tables) else {
            return out;
        };
        for (i, (t, span)) in list.into_iter().enumerate() {
            let ctx = format!("[[goal]] #{}", i + 1);
            let t = Tbl { t, span, ctx: &ctx };
            self.keys(
                t,
                &[
                    "analysis",
                    "metric",
                    "port",
                    "op",
                    "value",
                    "weight",
                    "band",
                    "reduce",
                    "tolerance",
                ],
            );
            let analysis = self.req_string(t, "analysis").and_then(|a| {
                if analyses.iter().any(|x| x.id == a) {
                    Some(a.to_string())
                } else {
                    let span = t.span("analysis");
                    self.err(
                        "unknown-reference",
                        format!("no analysis with id '{a}'"),
                        span,
                    );
                    if let Some(s) = suggest(a, analyses.iter().map(|x| x.id.as_str())) {
                        self.help(format!("did you mean '{s}'?"));
                    }
                    None
                }
            });
            let metric = self.req_string(t, "metric").map(|m| {
                if !METRICS.contains(&m) {
                    let span = t.span("metric");
                    self.warn(
                        "not-checked-yet",
                        format!("'{m}' is not a known metric yet"),
                        span,
                    );
                    self.help(match suggest(m, METRICS.iter().copied()) {
                        Some(s) => format!("did you mean '{s}'?"),
                        None => format!("known metrics: {}", METRICS.join(", ")),
                    });
                }
                m.to_string()
            });
            let needs_port = metric.as_deref().is_some_and(|m| PORT_METRICS.contains(&m));
            let port = match t.get("port") {
                // With a single source, a port metric uses it.
                None if needs_port && sources.len() == 1 => Some(Some(sources[0].id.clone())),
                None if needs_port => {
                    let span = t.span;
                    self.err(
                        "missing-key",
                        format!(
                            "{} needs 'port': the design has {} sources",
                            t.ctx,
                            sources.len()
                        ),
                        span,
                    );
                    None
                }
                None => Some(None),
                Some(_) => self.string(t, "port").and_then(|p| {
                    if sources.iter().any(|s| s.id == p) {
                        Some(Some(p.to_string()))
                    } else {
                        let span = t.span("port");
                        self.err(
                            "unknown-reference",
                            format!("no source with id '{p}'"),
                            span,
                        );
                        None
                    }
                }),
            };
            let op = self
                .require(t, "op")
                .and_then(|_| self.enum_str(t, "op", &["<=", ">=", "<", ">", "=="]));
            let value = self.require(t, "value").and_then(|item| {
                let p = self.parse_item(item, t.span("value"), "the goal's value")?;
                self.eval(&p).map(|q| q.value)
            });
            let weight = if t.get("weight").is_some() {
                self.positive(t, "weight", Want::Number, false)
            } else {
                Some(1.0)
            };
            let reduce = if t.get("reduce").is_some() {
                self.enum_str(t, "reduce", &["worst", "mean"])
                    .unwrap_or("worst")
            } else {
                "worst"
            };
            let tolerance = match t.get("tolerance") {
                None => None,
                Some(item) => {
                    let p = self.parse_item(item, t.span("tolerance"), "the goal's tolerance");
                    p.and_then(|p| self.eval(&p)).map(|q| q.value.abs())
                }
            };
            let band = match t.get("band") {
                None => Some(None),
                Some(item) => match item.as_array().filter(|a| a.len() == 2) {
                    Some(a) => {
                        let vals: Vec<Option<f64>> = a
                            .iter()
                            .map(|v| {
                                self.value_with_span(
                                    &Item::Value(v.clone()),
                                    v.span().map(Span::from),
                                    Want::Frequency,
                                    "a goal band frequency",
                                )
                            })
                            .collect();
                        match vals.as_slice() {
                            [Some(a), Some(b)] if a <= b => Some(Some([*a, *b])),
                            [Some(_), Some(_)] => {
                                let span = t.span("band");
                                self.err("invalid-value", "a goal band must be [low, high]", span);
                                None
                            }
                            _ => None,
                        }
                    }
                    None => {
                        let span = t.span("band");
                        self.err(
                            "wrong-type",
                            "band must be [from, to], for example [\"902 MHz\", \"928 MHz\"]",
                            span,
                        );
                        None
                    }
                },
            };
            if let (Some(Some([lo, hi])), Some(a)) = (band, analysis.as_ref())
                && let Some(s) = analyses
                    .iter()
                    .find(|x| &x.id == a)
                    .and_then(|x| x.sweep.as_ref())
                && (lo < s.from || hi > s.to)
            {
                let span = t.span("band");
                self.warn(
                    "invalid-value",
                    format!("the goal band is outside analysis '{a}'s frequency range"),
                    span,
                );
            }
            let (
                Some(analysis),
                Some(metric),
                Some(port),
                Some(op),
                Some(value),
                Some(weight),
                Some(band),
            ) = (analysis, metric, port, op, value, weight, band)
            else {
                continue;
            };
            out.push(Goal {
                analysis,
                metric,
                port,
                op: op.into(),
                value,
                weight,
                band,
                reduce: reduce.to_string(),
                tolerance,
                span: t.span.unwrap_or_default(),
            });
        }
        out
    }

    fn reserved(&mut self, root: Tbl<'_>) -> Vec<Reserved> {
        let mut out = Vec::new();
        for feature in ["surface", "dielectric"] {
            let Some(list) = root.get(feature).and_then(tables) else {
                continue;
            };
            for (t, span) in list {
                let ctx = format!("[[{feature}]]");
                let t = Tbl { t, span, ctx: &ctx };
                let id = t.get("id").and_then(Item::as_str).map(str::to_string);
                out.push(Reserved {
                    feature: feature.into(),
                    id,
                    span: t
                        .span("id")
                        .or(span)
                        .or_else(|| root.key_span(feature))
                        .unwrap_or_default(),
                });
            }
        }
        out
    }
}

fn with_article(name: &str) -> String {
    if name.starts_with("a ") {
        name.to_string()
    } else if name.starts_with(['a', 'e', 'i', 'o', 'u']) {
        format!("an {name}")
    } else {
        format!("a {name}")
    }
}
