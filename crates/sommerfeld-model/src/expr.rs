// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! The expression language (spec section 3.3): a small Pratt parser and a
//! tree-walking evaluator with dimension checking.
//!
//! Syntax: numbers with an optional unit (`14.2 MHz`, `3 mm`, `1e-3 m`),
//! `+ - * / ^`, parentheses, unary minus, parameter names, point coordinates
//! (`@tip.z`), built-in constants (`pi`, `c`, `lambda`, `f0`) and built-in
//! functions. A unit binds only to the number directly before it. `^` is
//! right-associative and binds tighter than unary minus, so `-2^2` is `-4`.
//!
//! Evaluation is pure: no randomness, no I/O.

use std::collections::HashMap;

use crate::library;
use crate::span::Span;
use crate::units::{self, C0, Dim, Quantity};

/// A parsed expression with its span (relative to the expression text).
#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    /// What kind of expression.
    pub node: Node,
    /// Byte span within the expression text.
    pub span: Span,
}

/// Binary operators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `*`
    Mul,
    /// `/`
    Div,
    /// `^`
    Pow,
}

/// Expression nodes.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    /// A literal, already converted to SI (a bare number has no dimension).
    Literal(Quantity),
    /// A parameter or built-in constant.
    Name(String),
    /// A coordinate of a named point: `@tip.z` is `Coord("tip", 2)`.
    Coord(String, usize),
    /// A whole point, `@tip`. Only valid where a point is expected.
    Point(String),
    /// Unary minus.
    Neg(Box<Expr>),
    /// A binary operation.
    Binary(BinOp, Box<Expr>, Box<Expr>),
    /// A function call.
    Call(String, Vec<Expr>),
}

/// An error from parsing or evaluating an expression.
#[derive(Clone, Debug, PartialEq)]
pub struct ExprError {
    /// The diagnostic code (`expression-syntax`, `unknown-name`, ...).
    pub code: &'static str,
    /// What went wrong.
    pub message: String,
    /// Where, relative to the expression text.
    pub span: Span,
    /// A fix suggestion.
    pub help: Option<String>,
    /// True when the failure comes from an earlier, already reported error
    /// (a parameter this expression uses failed), so it shouldn't be reported again.
    pub silent: bool,
}

impl ExprError {
    fn new(code: &'static str, message: impl Into<String>, span: Span) -> Self {
        ExprError {
            code,
            message: message.into(),
            span,
            help: None,
            silent: false,
        }
    }

    fn help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }
}

/// Built-in constants.
pub const CONSTANTS: &[&str] = &["pi", "c", "lambda", "f0"];

/// Built-in functions.
pub const FUNCTIONS: &[&str] = &[
    "sin", "cos", "tan", "asin", "acos", "atan", "atan2", "sqrt", "abs", "min", "max", "floor",
    "ceil", "round", "deg", "rad", "awg", "swg",
];

/// Whether `name` is reserved (a constant, function or unit) and so can't name a parameter.
pub fn is_reserved(name: &str) -> bool {
    CONSTANTS.contains(&name) || FUNCTIONS.contains(&name) || units::unit(name).is_some()
}

// ---------------------------------------------------------------- lexer

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    At(String, Option<usize>),
    Op(char),
    LParen,
    RParen,
    Comma,
    End,
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn lex(text: &str) -> Result<Vec<(Tok, Span)>, ExprError> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = text[i..].chars().next().expect("in bounds");
        if c.is_whitespace() {
            i += c.len_utf8();
            continue;
        }
        let start = i;
        if c.is_ascii_digit() || (c == '.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            // Exponent, only if digits follow: `1e-3`, but `2 e` is not one.
            if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
                let mut j = i + 1;
                if j < bytes.len() && (bytes[j] == b'+' || bytes[j] == b'-') {
                    j += 1;
                }
                if j < bytes.len() && bytes[j].is_ascii_digit() {
                    i = j;
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let s = &text[start..i];
            let v: f64 = s.parse().map_err(|_| {
                ExprError::new(
                    "expression-syntax",
                    format!("'{s}' is not a number"),
                    Span::new(start, i),
                )
            })?;
            out.push((Tok::Num(v), Span::new(start, i)));
        } else if is_ident_start(c) {
            while i < bytes.len() && is_ident_char(bytes[i] as char) {
                i += 1;
            }
            // The one compound unit: `S/m`.
            if &text[start..i] == "S"
                && text[i..].starts_with("/m")
                && !text[i + 2..].starts_with(is_ident_char)
            {
                i += 2;
            }
            out.push((Tok::Ident(text[start..i].to_string()), Span::new(start, i)));
        } else if c == '@' {
            i += 1;
            let name_start = i;
            while i < bytes.len() && is_ident_char(bytes[i] as char) {
                i += 1;
            }
            if i == name_start {
                return Err(ExprError::new(
                    "expression-syntax",
                    "'@' must be followed by a point name",
                    Span::new(start, i),
                ));
            }
            let name = text[name_start..i].to_string();
            let mut axis = None;
            if bytes.get(i) == Some(&b'.') {
                let a = bytes.get(i + 1).copied();
                let next_is_ident = bytes.get(i + 2).is_some_and(|b| is_ident_char(*b as char));
                axis = match a {
                    Some(b'x') if !next_is_ident => Some(0),
                    Some(b'y') if !next_is_ident => Some(1),
                    Some(b'z') if !next_is_ident => Some(2),
                    _ => {
                        return Err(ExprError::new(
                            "expression-syntax",
                            "a point coordinate is @name.x, @name.y or @name.z",
                            Span::new(start, (i + 2).min(text.len())),
                        ));
                    }
                };
                i += 2;
            }
            out.push((Tok::At(name, axis), Span::new(start, i)));
        } else {
            let tok = match c {
                '+' | '-' | '*' | '/' | '^' => Tok::Op(c),
                '(' => Tok::LParen,
                ')' => Tok::RParen,
                ',' => Tok::Comma,
                _ => {
                    let mut e = ExprError::new(
                        "expression-syntax",
                        format!("unexpected character '{c}'"),
                        Span::new(start, start + c.len_utf8()),
                    );
                    if let Some(s) = crate::ascii::suggestion(c) {
                        e = e.help(format!("write '{s}' instead"));
                    }
                    return Err(e);
                }
            };
            i += c.len_utf8();
            out.push((tok, Span::new(start, i)));
        }
    }
    out.push((Tok::End, Span::new(text.len(), text.len())));
    Ok(out)
}

// ---------------------------------------------------------------- parser

struct Parser {
    toks: Vec<(Tok, Span)>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos].0
    }

    fn span(&self) -> Span {
        self.toks[self.pos].1
    }

    fn next(&mut self) -> (Tok, Span) {
        let t = self.toks[self.pos].clone();
        if self.pos + 1 < self.toks.len() {
            self.pos += 1;
        }
        t
    }

    fn expr(&mut self, min_bp: u8) -> Result<Expr, ExprError> {
        let mut lhs = self.prefix()?;
        loop {
            let (op, lbp, rbp) = match self.peek() {
                Tok::Op('+') => (BinOp::Add, 10, 11),
                Tok::Op('-') => (BinOp::Sub, 10, 11),
                Tok::Op('*') => (BinOp::Mul, 20, 21),
                Tok::Op('/') => (BinOp::Div, 20, 21),
                Tok::Op('^') => (BinOp::Pow, 31, 30),
                _ => break,
            };
            if lbp < min_bp {
                break;
            }
            self.next();
            let rhs = self.expr(rbp)?;
            let span = Span::new(lhs.span.start, rhs.span.end);
            lhs = Expr {
                node: Node::Binary(op, Box::new(lhs), Box::new(rhs)),
                span,
            };
        }
        Ok(lhs)
    }

    fn prefix(&mut self) -> Result<Expr, ExprError> {
        let (tok, span) = self.next();
        match tok {
            Tok::Num(v) => {
                // A unit directly after a number binds to it.
                if let Tok::Ident(name) = self.peek().clone()
                    && let Some(unit) = units::unit(&name)
                {
                    let uspan = self.span();
                    self.next();
                    return Ok(Expr {
                        node: Node::Literal(Quantity::new(v * unit.factor, unit.dim)),
                        span: Span::new(span.start, uspan.end),
                    });
                }
                Ok(Expr {
                    node: Node::Literal(Quantity::number(v)),
                    span,
                })
            }
            Tok::Ident(name) => {
                if *self.peek() == Tok::LParen {
                    self.next();
                    let mut args = Vec::new();
                    if *self.peek() != Tok::RParen {
                        loop {
                            args.push(self.expr(0)?);
                            if *self.peek() == Tok::Comma {
                                self.next();
                            } else {
                                break;
                            }
                        }
                    }
                    let close = self.span();
                    if *self.peek() != Tok::RParen {
                        return Err(ExprError::new(
                            "expression-syntax",
                            format!("expected ')' to close the call to {name}"),
                            close,
                        ));
                    }
                    self.next();
                    return Ok(Expr {
                        node: Node::Call(name, args),
                        span: Span::new(span.start, close.end),
                    });
                }
                Ok(Expr {
                    node: Node::Name(name),
                    span,
                })
            }
            Tok::At(name, axis) => Ok(Expr {
                node: match axis {
                    Some(a) => Node::Coord(name, a),
                    None => Node::Point(name),
                },
                span,
            }),
            Tok::Op('-') => {
                let inner = self.expr(25)?;
                let span = Span::new(span.start, inner.span.end);
                Ok(Expr {
                    node: Node::Neg(Box::new(inner)),
                    span,
                })
            }
            Tok::Op('+') => self.expr(25),
            Tok::LParen => {
                let inner = self.expr(0)?;
                if *self.peek() != Tok::RParen {
                    return Err(ExprError::new(
                        "expression-syntax",
                        "expected ')'",
                        self.span(),
                    ));
                }
                let close = self.next().1;
                Ok(Expr {
                    node: inner.node,
                    span: Span::new(span.start, close.end),
                })
            }
            Tok::End => Err(ExprError::new(
                "expression-syntax",
                "expected a value, found the end of the expression",
                span,
            )),
            other => Err(ExprError::new(
                "expression-syntax",
                format!("expected a value, found {}", describe(&other)),
                span,
            )),
        }
    }
}

fn describe(t: &Tok) -> String {
    match t {
        Tok::Num(v) => format!("the number {v}"),
        Tok::Ident(s) => format!("'{s}'"),
        Tok::At(s, _) => format!("'@{s}'"),
        Tok::Op(c) => format!("'{c}'"),
        Tok::LParen => "'('".into(),
        Tok::RParen => "')'".into(),
        Tok::Comma => "','".into(),
        Tok::End => "the end of the expression".into(),
    }
}

/// Parse an expression.
pub fn parse(text: &str) -> Result<Expr, ExprError> {
    let toks = lex(text)?;
    let mut p = Parser { toks, pos: 0 };
    let e = p.expr(0)?;
    match p.peek() {
        Tok::End => Ok(e),
        Tok::Ident(name) if units::unit(name).is_some() => Err(ExprError::new(
            "expression-syntax",
            format!("unit '{name}' must follow a number directly"),
            p.span(),
        )
        .help(format!("write for example `2*h + 1 {name}`"))),
        other => {
            let msg = format!("unexpected {} after a complete value", describe(other));
            Err(ExprError::new("expression-syntax", msg, p.span())
                .help("put an operator such as * between values"))
        }
    }
}

// ---------------------------------------------------------------- references

/// The names an expression refers to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Refs {
    /// Parameter (or constant) names, with their spans.
    pub names: Vec<(String, Span)>,
    /// Point names (from `@name.x` or `@name`), with their spans.
    pub points: Vec<(String, Span)>,
}

/// Collect the references of an expression.
pub fn refs(e: &Expr) -> Refs {
    fn walk(e: &Expr, r: &mut Refs) {
        match &e.node {
            Node::Literal(_) => {}
            Node::Name(n) => r.names.push((n.clone(), e.span)),
            Node::Coord(n, _) | Node::Point(n) => r.points.push((n.clone(), e.span)),
            Node::Neg(a) => walk(a, r),
            Node::Binary(_, a, b) => {
                walk(a, r);
                walk(b, r);
            }
            Node::Call(_, args) => args.iter().for_each(|a| walk(a, r)),
        }
    }
    let mut r = Refs::default();
    walk(e, &mut r);
    r
}

// ---------------------------------------------------------------- evaluation

/// Values an expression can refer to. `None` marks a value whose own
/// evaluation failed (its error was already reported).
#[derive(Clone, Debug, Default)]
pub struct Scope {
    /// Parameters.
    pub params: HashMap<String, Option<Quantity>>,
    /// Named points, in metres.
    pub points: HashMap<String, Option<[f64; 3]>>,
    /// The design frequency in Hz, which defines `lambda` and `f0`.
    pub frequency: Option<f64>,
}

impl Scope {
    /// Evaluate `e` in this scope.
    pub fn eval(&self, e: &Expr) -> Result<Quantity, ExprError> {
        let q = self.eval_inner(e)?;
        if !q.value.is_finite() {
            return Err(ExprError::new(
                "math-error",
                "the expression has no finite value",
                e.span,
            ));
        }
        Ok(q)
    }

    fn eval_inner(&self, e: &Expr) -> Result<Quantity, ExprError> {
        let span = e.span;
        match &e.node {
            Node::Literal(q) => Ok(*q),
            Node::Name(n) => self.name(n, span),
            Node::Coord(n, axis) => match self.points.get(n) {
                Some(Some(p)) => Ok(Quantity::new(p[*axis], Dim::LENGTH)),
                Some(None) => Err(silent(span)),
                None => Err(ExprError::new(
                    "unknown-reference",
                    format!("no point named '{n}' in [points]"),
                    span,
                )),
            },
            Node::Point(n) => Err(ExprError::new(
                "dimension-mismatch",
                format!("'@{n}' is a whole point, not a number"),
                span,
            )
            .help(format!("use one coordinate: @{n}.x, @{n}.y or @{n}.z"))),
            Node::Neg(a) => {
                let q = self.eval_inner(a)?;
                Ok(Quantity::new(-q.value, q.dim))
            }
            Node::Binary(op, a, b) => {
                let x = self.eval_inner(a)?;
                let y = self.eval_inner(b)?;
                binary(*op, x, y, a.span, b.span, span)
            }
            Node::Call(name, args) => {
                let vals = args
                    .iter()
                    .map(|a| self.eval_inner(a))
                    .collect::<Result<Vec<_>, _>>()?;
                let spans: Vec<Span> = args.iter().map(|a| a.span).collect();
                call(name, &vals, &spans, span)
            }
        }
    }

    fn name(&self, n: &str, span: Span) -> Result<Quantity, ExprError> {
        if let Some(v) = self.params.get(n) {
            return v.ok_or_else(|| silent(span));
        }
        match n {
            "pi" => Ok(Quantity::number(std::f64::consts::PI)),
            "c" => Ok(Quantity::new(C0, Dim::VELOCITY)),
            "lambda" | "f0" => match self.frequency {
                Some(f) if n == "f0" => Ok(Quantity::new(f, Dim::FREQUENCY)),
                Some(f) => Ok(Quantity::new(C0 / f, Dim::LENGTH)),
                None => Err(ExprError::new(
                    "unknown-name",
                    format!("'{n}' needs the design frequency"),
                    span,
                )
                .help("set frequency in [design], for example frequency = \"915 MHz\"")),
            },
            _ => {
                let mut err = ExprError::new("unknown-name", format!("unknown name '{n}'"), span);
                if units::unit(n).is_some() {
                    err = err.help(format!(
                        "'{n}' is a unit; units follow a number directly, as in `1 {n}`"
                    ));
                } else if let Some(s) = crate::diag::suggest(
                    n,
                    self.params
                        .keys()
                        .map(String::as_str)
                        .chain(CONSTANTS.iter().copied()),
                ) {
                    err = err.help(format!("did you mean '{s}'?"));
                } else if !self.params.contains_key(n) {
                    err = err.help("parameters are defined in [params]");
                }
                Err(err)
            }
        }
    }
}

fn silent(span: Span) -> ExprError {
    ExprError {
        code: "unknown-reference",
        message: String::new(),
        span,
        help: None,
        silent: true,
    }
}

fn mismatch(what: &str, x: Dim, y: Dim, span: Span) -> ExprError {
    ExprError::new(
        "dimension-mismatch",
        format!("can't {what} {} and {}", article(x), article(y)),
        span,
    )
}

fn article(d: Dim) -> String {
    let n = d.name();
    if n.starts_with("a ") {
        n
    } else if n.starts_with(['a', 'e', 'i', 'o', 'u']) {
        format!("an {n}")
    } else {
        format!("a {n}")
    }
}

fn binary(
    op: BinOp,
    x: Quantity,
    y: Quantity,
    xs: Span,
    ys: Span,
    span: Span,
) -> Result<Quantity, ExprError> {
    let overflow = || ExprError::new("dimension-mismatch", "dimension exponents too large", span);
    match op {
        BinOp::Add | BinOp::Sub => {
            if x.dim != y.dim {
                let verb = if op == BinOp::Add { "add" } else { "subtract" };
                let mut e = mismatch(verb, x.dim, y.dim, span);
                if x.dim == Dim::NONE || y.dim == Dim::NONE {
                    e = e.help("give the plain number a unit, for example `3 mm`");
                }
                return Err(e);
            }
            let v = if op == BinOp::Add {
                x.value + y.value
            } else {
                x.value - y.value
            };
            Ok(Quantity::new(v, x.dim))
        }
        BinOp::Mul => Ok(Quantity::new(
            x.value * y.value,
            x.dim.times(y.dim).ok_or_else(overflow)?,
        )),
        BinOp::Div => {
            if y.value == 0.0 {
                return Err(ExprError::new("math-error", "division by zero", ys));
            }
            Ok(Quantity::new(
                x.value / y.value,
                x.dim.per(y.dim).ok_or_else(overflow)?,
            ))
        }
        BinOp::Pow => {
            if y.dim != Dim::NONE {
                return Err(ExprError::new(
                    "dimension-mismatch",
                    format!("an exponent must be a plain number, not {}", article(y.dim)),
                    ys,
                ));
            }
            if x.dim == Dim::NONE {
                return Ok(Quantity::number(x.value.powf(y.value)));
            }
            let n = y.value.round();
            if (y.value - n).abs() > 1e-9 || n.abs() > 8.0 {
                return Err(ExprError::new(
                    "dimension-mismatch",
                    format!(
                        "{} can only be raised to a small whole power",
                        article(x.dim)
                    ),
                    xs,
                )
                .help("use sqrt() for square roots"));
            }
            let dim = x.dim.powi(n as i8).ok_or_else(overflow)?;
            Ok(Quantity::new(x.value.powi(n as i32), dim))
        }
    }
}

fn call(name: &str, args: &[Quantity], spans: &[Span], span: Span) -> Result<Quantity, ExprError> {
    let arity = |n: usize| -> Result<(), ExprError> {
        if args.len() == n {
            Ok(())
        } else {
            Err(ExprError::new(
                "expression-syntax",
                format!(
                    "{name}() takes {n} argument{}, not {}",
                    if n == 1 { "" } else { "s" },
                    args.len()
                ),
                span,
            ))
        }
    };
    let want = |i: usize, dims: &[Dim], what: &str| -> Result<(), ExprError> {
        if dims.contains(&args[i].dim) {
            Ok(())
        } else {
            Err(ExprError::new(
                "dimension-mismatch",
                format!("{name}() needs {what}, not {}", article(args[i].dim)),
                spans[i],
            ))
        }
    };
    let num = Quantity::number;
    let angle = |v: f64| Quantity::new(v, Dim::ANGLE);
    let domain = |ok: bool| -> Result<(), ExprError> {
        if ok {
            Ok(())
        } else {
            Err(ExprError::new(
                "math-error",
                format!("{name}() is not defined for this value"),
                span,
            ))
        }
    };
    match name {
        "sin" | "cos" | "tan" => {
            arity(1)?;
            want(0, &[Dim::ANGLE, Dim::NONE], "an angle")?;
            let a = args[0].value;
            Ok(num(match name {
                "sin" => a.sin(),
                "cos" => a.cos(),
                _ => a.tan(),
            }))
        }
        "asin" | "acos" => {
            arity(1)?;
            want(0, &[Dim::NONE], "a plain number")?;
            domain(args[0].value.abs() <= 1.0)?;
            Ok(angle(if name == "asin" {
                args[0].value.asin()
            } else {
                args[0].value.acos()
            }))
        }
        "atan" => {
            arity(1)?;
            want(0, &[Dim::NONE], "a plain number")?;
            Ok(angle(args[0].value.atan()))
        }
        "atan2" => {
            arity(2)?;
            if args[0].dim != args[1].dim {
                return Err(mismatch("compare", args[0].dim, args[1].dim, span));
            }
            Ok(angle(args[0].value.atan2(args[1].value)))
        }
        "sqrt" => {
            arity(1)?;
            domain(args[0].value >= 0.0)?;
            let dim = args[0].dim.sqrt().ok_or_else(|| {
                ExprError::new(
                    "dimension-mismatch",
                    format!(
                        "the square root of {} has no dimension",
                        article(args[0].dim)
                    ),
                    spans[0],
                )
            })?;
            Ok(Quantity::new(args[0].value.sqrt(), dim))
        }
        "abs" => {
            arity(1)?;
            Ok(Quantity::new(args[0].value.abs(), args[0].dim))
        }
        "min" | "max" => {
            if args.is_empty() {
                return Err(ExprError::new(
                    "expression-syntax",
                    format!("{name}() needs at least one argument"),
                    span,
                ));
            }
            let dim = args[0].dim;
            if let Some(i) = args.iter().position(|a| a.dim != dim) {
                return Err(mismatch("compare", dim, args[i].dim, spans[i]));
            }
            let it = args.iter().map(|a| a.value);
            let v = if name == "min" {
                it.fold(f64::INFINITY, f64::min)
            } else {
                it.fold(f64::NEG_INFINITY, f64::max)
            };
            Ok(Quantity::new(v, dim))
        }
        "floor" | "ceil" | "round" => {
            arity(1)?;
            want(0, &[Dim::NONE], "a plain number")?;
            let v = args[0].value;
            Ok(num(match name {
                "floor" => v.floor(),
                "ceil" => v.ceil(),
                _ => v.round(),
            }))
        }
        "deg" | "rad" => {
            arity(1)?;
            want(0, &[Dim::NONE], "a plain number")?;
            let v = args[0].value;
            Ok(angle(if name == "deg" { v.to_radians() } else { v }))
        }
        "awg" | "swg" => {
            arity(1)?;
            want(0, &[Dim::NONE], "a gauge number")?;
            let r = if name == "awg" {
                library::awg_radius(args[0].value)
            } else {
                library::swg_radius(args[0].value)
            };
            r.map(|r| Quantity::new(r, Dim::LENGTH)).ok_or_else(|| {
                ExprError::new(
                    "math-error",
                    format!("{name}({}) is not a gauge in the table", args[0].value),
                    spans[0],
                )
                .help(if name == "awg" {
                    "AWG gauges run from -3 (0000) to 40"
                } else {
                    "SWG gauges run from -6 (7/0) to 50, in whole numbers"
                })
            })
        }
        _ => {
            let mut e = ExprError::new("unknown-name", format!("unknown function '{name}'"), span);
            if let Some(s) = crate::diag::suggest(name, FUNCTIONS.iter().copied()) {
                e = e.help(format!("did you mean '{s}'?"));
            }
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope() -> Scope {
        let mut s = Scope {
            frequency: Some(C0 / 2.0), // lambda = 2 m
            ..Scope::default()
        };
        s.params
            .insert("h".into(), Some(Quantity::new(0.5, Dim::LENGTH)));
        s.params.insert(
            "droop".into(),
            Some(Quantity::new(std::f64::consts::FRAC_PI_4, Dim::ANGLE)),
        );
        s.params.insert("bad".into(), None);
        s.points.insert("tip".into(), Some([0.0, 0.0, 1.5]));
        s
    }

    fn ev(text: &str) -> Result<Quantity, ExprError> {
        scope().eval(&parse(text)?)
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-12 * b.abs().max(1.0)
    }

    #[test]
    fn numbers_and_units() {
        let q = ev("14.2 MHz").unwrap();
        assert!(close(q.value, 14.2e6) && q.dim == Dim::FREQUENCY);
        let q = ev("3mm").unwrap();
        assert!(close(q.value, 3e-3) && q.dim == Dim::LENGTH);
        assert!(close(ev("1e-3 m").unwrap().value, 1e-3));
        assert!(close(ev(".5").unwrap().value, 0.5));
        let q = ev("5.8e7 S/m").unwrap();
        assert_eq!(q.dim, Dim::CONDUCTIVITY);
        assert!(close(ev("2.2 pF").unwrap().value, 2.2e-12));
        assert!(close(
            ev("45 deg").unwrap().value,
            std::f64::consts::FRAC_PI_4
        ));
    }

    #[test]
    fn precedence_and_associativity() {
        assert!(close(ev("1 + 2 * 3").unwrap().value, 7.0));
        assert!(close(ev("(1 + 2) * 3").unwrap().value, 9.0));
        assert!(close(ev("-2^2").unwrap().value, -4.0));
        assert!(close(ev("2^3^2").unwrap().value, 512.0));
        assert!(close(ev("2^-1 * 4").unwrap().value, 2.0));
        assert!(close(ev("8 / 2 / 2").unwrap().value, 2.0));
        assert!(close(ev("1 - 2 - 3").unwrap().value, -4.0));
    }

    #[test]
    fn names_constants_and_points() {
        let q = ev("0.25*lambda").unwrap();
        assert!(close(q.value, 0.5) && q.dim == Dim::LENGTH);
        assert_eq!(ev("f0").unwrap().dim, Dim::FREQUENCY);
        assert_eq!(ev("c/f0").unwrap().dim, Dim::LENGTH);
        let q = ev("h*cos(droop)").unwrap();
        assert!(close(q.value, 0.5 * std::f64::consts::FRAC_1_SQRT_2));
        let q = ev("@tip.z - h").unwrap();
        assert!(close(q.value, 1.0) && q.dim == Dim::LENGTH);
    }

    #[test]
    fn functions() {
        assert!(close(ev("sqrt(4 mm * 1 mm)").unwrap().value, 2e-3));
        assert_eq!(ev("atan2(1 mm, 1 mm)").unwrap().dim, Dim::ANGLE);
        assert!(close(ev("max(1 mm, 2 mm, 0.5 mm)").unwrap().value, 2e-3));
        assert!(close(
            ev("deg(90)").unwrap().value,
            std::f64::consts::FRAC_PI_2
        ));
        assert!(close(ev("sin(pi/2)").unwrap().value, 1.0));
        assert!(close(ev("round(2.6)").unwrap().value, 3.0));
        // 12 AWG is 2.053 mm in diameter (literature-derived).
        let r = ev("awg(12)").unwrap().value;
        assert!((r * 2.0 - 2.0525e-3).abs() < 1e-6, "{r}");
    }

    #[test]
    fn dimension_errors() {
        let e = ev("0.25*lambda + 3 MHz").unwrap_err();
        assert_eq!(e.code, "dimension-mismatch");
        assert_eq!(e.message, "can't add a length and a frequency");
        assert_eq!(e.span, Span::new(0, 19));
        assert_eq!(ev("h + 3").unwrap_err().code, "dimension-mismatch");
        assert_eq!(ev("sin(h)").unwrap_err().code, "dimension-mismatch");
        assert_eq!(ev("h^0.5").unwrap_err().code, "dimension-mismatch");
        assert_eq!(ev("sqrt(h)").unwrap_err().code, "dimension-mismatch");
        assert_eq!(ev("@tip").unwrap_err().code, "dimension-mismatch");
    }

    #[test]
    fn syntax_and_name_errors() {
        assert_eq!(parse("2 *").unwrap_err().code, "expression-syntax");
        assert_eq!(parse("(1 + 2").unwrap_err().code, "expression-syntax");
        assert_eq!(parse("2 h").unwrap_err().code, "expression-syntax");
        let e = parse("2*h mm").unwrap_err();
        assert!(e.message.contains("must follow a number"), "{}", e.message);
        let e = parse("0.25*λ").unwrap_err();
        assert_eq!(e.help.as_deref(), Some("write 'lambda' instead"));
        let e = ev("hh").unwrap_err();
        assert_eq!(e.code, "unknown-name");
        assert_eq!(e.help.as_deref(), Some("did you mean 'h'?"));
        let e = ev("2*mm").unwrap_err();
        assert!(e.help.unwrap().contains("is a unit"));
        assert_eq!(ev("@nope.x").unwrap_err().code, "unknown-reference");
        assert_eq!(ev("1/0").unwrap_err().code, "math-error");
        assert_eq!(
            ev("sinn(1)").unwrap_err().help.as_deref(),
            Some("did you mean 'sin'?")
        );
    }

    #[test]
    fn failed_dependencies_are_silent() {
        assert!(ev("bad * 2").unwrap_err().silent);
    }

    #[test]
    fn refs_are_collected() {
        let r = refs(&parse("a + @p.x * max(b, @q.z)").unwrap());
        let names: Vec<_> = r.names.iter().map(|(n, _)| n.as_str()).collect();
        let points: Vec<_> = r.points.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["a", "b"]);
        assert_eq!(points, ["p", "q"]);
    }
}
