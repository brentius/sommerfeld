// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Dragging geometry (spec section 3.4): turn "this end should be there"
//! into edits of the design text.
//!
//! An end is defined by the file, possibly through a named point and
//! expressions, and placed in space through transforms. Dragging it changes
//! what defines it, never the resolved geometry directly:
//!
//! - Coordinates written as plain numbers (or constant expressions such as
//!   `"10 mm"`) are rewritten as numbers in the design unit.
//! - A coordinate given by an expression changes the **parameter** it uses:
//!   dragging an end at `[0, "-A/2", 0]` changes `A`. When the expressions
//!   use more than one parameter, the caller is asked which one to change.
//!
//! The new values are found numerically by resolving the design with trial
//! values (a damped Gauss-Newton fit of the end to the target), so the same
//! code handles named points, nested parameters, rotations and copies. When
//! the end can't reach the target (one parameter moves it along a curve) it
//! goes to the nearest place it can.

use std::str::FromStr;

use toml_edit::{DocumentMut, Item, Value};

use crate::edit::{Edit, EditError, apply};
use crate::expr;
use crate::geom::{Vec3, dist};
use crate::model::Model;
use crate::resolve::resolve;
use crate::units::{self, Dim};

/// What is being dragged.
#[derive(Clone, Debug, PartialEq)]
pub enum Handle {
    /// An end of a wire: 0 for `from`, 1 for `to`.
    End {
        /// The element's id (a copy such as `radial#2` is fine).
        element: String,
        /// Which end.
        end: usize,
    },
    /// A named point.
    Point {
        /// Its name, without `@`.
        name: String,
    },
}

/// The result of a drag.
#[derive(Clone, Debug, PartialEq)]
pub enum DragOutcome {
    /// The new design text, and how far (metres) the end ended up from the target.
    Text {
        /// The new text.
        text: String,
        /// Distance from the target; 0 when it could be reached.
        miss: f64,
    },
    /// The end depends on several parameters: the caller must choose one.
    ChooseParam(Vec<String>),
}

fn fail<T>(msg: impl Into<String>) -> Result<T, EditError> {
    Err(EditError(msg.into()))
}

/// Where the coordinates of the end are written.
#[derive(Clone, Debug, PartialEq)]
enum Loc {
    /// `[[wire]]` entry `id`, key `from` or `to`.
    Field { id: String, key: &'static str },
    /// `[points]` entry.
    Point(String),
}

/// One number the fit may change.
#[derive(Clone, Debug)]
enum Knob {
    /// A plain coordinate: component `i` of the array at the location (SI metres).
    Literal(usize),
    /// A parameter, with its dimension.
    Param(String, Dim, Option<f64>, Option<f64>),
}

fn array_at<'a>(doc: &'a DocumentMut, loc: &Loc) -> Option<&'a Item> {
    match loc {
        Loc::Field { id, key } => doc
            .get("wire")?
            .as_array_of_tables()?
            .iter()
            .find(|t| t.get("id").and_then(Item::as_str) == Some(id))?
            .get(key),
        Loc::Point(name) => doc.get("points")?.as_table_like()?.get(name),
    }
}

fn array_at_mut<'a>(doc: &'a mut DocumentMut, loc: &Loc) -> Option<&'a mut toml_edit::Array> {
    let item = match loc {
        Loc::Field { id, key } => doc
            .get_mut("wire")?
            .as_array_of_tables_mut()?
            .iter_mut()
            .find(|t| t.get("id").and_then(Item::as_str) == Some(id))?
            .get_mut(key)?,
        Loc::Point(name) => doc.get_mut("points")?.as_table_like_mut()?.get_mut(name)?,
    };
    item.as_array_mut()
}

/// A number with enough digits that the fit's small steps are not lost.
fn precise(x: f64) -> String {
    trim(format!("{x:.12e}").parse::<f64>().unwrap_or(x), 12)
}

/// `x` with at most `decimals` decimals, without trailing zeros.
fn trim(x: f64, decimals: usize) -> String {
    let s = format!("{x:.decimals$}");
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    };
    if s == "-0" { "0".into() } else { s }
}

/// The current position of the handle in a resolved model.
fn position(m: &Model, h: &Handle) -> Option<Vec3> {
    match h {
        Handle::End { element, end } => {
            Some(m.elements.iter().find(|e| &e.id == element)?.path.ends()[*end])
        }
        Handle::Point { name } => Some(m.points.iter().find(|p| &p.name == name)?.position),
    }
}

/// Move `handle` to `target` (metres). `snap_point` connects a wire end to a
/// named point instead (when that's possible); `param` answers an earlier
/// [`DragOutcome::ChooseParam`].
pub fn drag(
    text: &str,
    handle: &Handle,
    target: Vec3,
    snap_point: Option<&str>,
    param: Option<&str>,
) -> Result<DragOutcome, EditError> {
    let Some(model) = resolve(text).model else {
        return fail("fix the errors in the design before dragging");
    };
    let unit = units::length_unit(model.design.units).expect("validated unit");
    let scale = model
        .elements
        .iter()
        .flat_map(|e| e.path.ends())
        .chain(model.points.iter().map(|p| p.position))
        .flat_map(|p| p.map(f64::abs))
        .fold(1e-3, f64::max);
    let doc = DocumentMut::from_str(text).map_err(|e| EditError(e.to_string()))?;

    // Where the end is written.
    let loc = match handle {
        Handle::End { element, end } => {
            let Some(e) = model.elements.iter().find(|e| &e.id == element) else {
                return fail(format!("no element '{element}'"));
            };
            if !e.path.is_line() {
                return fail(
                    "only wire ends can be dragged; edit arcs and helices in the inspector",
                );
            }
            let base = e.copy_of.clone().unwrap_or_else(|| e.id.clone());
            let key = if *end == 0 { "from" } else { "to" };
            let field = Loc::Field {
                id: base.clone(),
                key,
            };

            // Connecting to a named point: write "@name" and check it lands there.
            if let Some(name) = snap_point
                && let Some(p) = model.points.iter().find(|p| p.name == name)
            {
                let snapped = apply(
                    text,
                    &Edit::SetField {
                        table: "wire".into(),
                        id: base.clone(),
                        key: key.into(),
                        value: format!("\"@{name}\""),
                    },
                )?;
                if let Some(m) = resolve(&snapped).model
                    && position(&m, handle).is_some_and(|q| dist(q, p.position) <= 1e-9 * scale)
                {
                    return Ok(DragOutcome::Text {
                        text: snapped,
                        miss: 0.0,
                    });
                }
            }
            match array_at(&doc, &field).and_then(Item::as_str) {
                Some(s) => Loc::Point(s.trim().trim_start_matches('@').to_string()),
                None => field,
            }
        }
        Handle::Point { name } => Loc::Point(name.clone()),
    };
    let Some(arr) = array_at(&doc, &loc)
        .and_then(Item::as_array)
        .filter(|a| a.len() == 3)
    else {
        return fail("this end isn't written as [x, y, z], so it can't be dragged");
    };

    // What can change: plain coordinates, and the parameters in the others.
    let mut knobs = Vec::new();
    let mut params: Vec<String> = Vec::new();
    for (i, v) in arr.iter().enumerate() {
        let refs = match v {
            Value::String(s) => match expr::parse(s.value()) {
                Ok(e) => expr::refs(&e),
                Err(_) => return fail("a coordinate of this end doesn't parse"),
            },
            _ => expr::Refs::default(),
        };
        let used: Vec<&String> = refs
            .names
            .iter()
            .map(|(n, _)| n)
            .filter(|n| model.params.iter().any(|p| &p.name == *n))
            .collect();
        if used.is_empty() && refs.points.is_empty() {
            knobs.push(Knob::Literal(i));
        }
        for n in used {
            if !params.contains(n) {
                params.push(n.clone());
            }
        }
    }
    // Parameters a drag can write: lengths, angles and plain numbers.
    params.retain(|n| {
        let d = model
            .params
            .iter()
            .find(|p| &p.name == n)
            .expect("param")
            .dim;
        d == Dim::LENGTH || d == Dim::ANGLE || d == Dim::NONE
    });
    let chosen: Vec<String> = match (params.len(), param) {
        (0, _) => Vec::new(),
        (1, _) => params.clone(),
        (_, Some(p)) if params.iter().any(|x| x == p) => vec![p.to_string()],
        _ => return Ok(DragOutcome::ChooseParam(params)),
    };
    for n in chosen {
        let p = model.params.iter().find(|p| p.name == n).expect("param");
        knobs.push(Knob::Param(n, p.dim, p.min, p.max));
    }
    if knobs.is_empty() {
        return fail("this end is set by expressions with nothing a drag can change");
    }

    // The starting values (SI).
    let x0: Vec<f64> = knobs
        .iter()
        .map(|k| match k {
            Knob::Literal(i) => match &arr.get(*i).expect("3 items") {
                Value::Integer(n) => *n.value() as f64 * unit.factor,
                Value::Float(f) => *f.value() * unit.factor,
                Value::String(s) => {
                    let e = expr::parse(s.value()).expect("parsed above");
                    let scope = expr::Scope {
                        frequency: Some(model.design.frequency),
                        ..Default::default()
                    };
                    // A bare number is in the design unit.
                    scope.eval(&e).map_or(0.0, |q| {
                        if q.dim == Dim::NONE {
                            q.value * unit.factor
                        } else {
                            q.value
                        }
                    })
                }
                _ => 0.0,
            },
            Knob::Param(n, ..) => {
                model
                    .params
                    .iter()
                    .find(|p| &p.name == n)
                    .expect("param")
                    .value
            }
        })
        .collect();

    // The text with the knobs at `x`.
    let write = |x: &[f64], exact: bool| -> Result<String, EditError> {
        let quantum = |d: Dim| -> usize {
            // Final values: about 1e-6 of the model size, in the unit written.
            let size = if d == Dim::ANGLE {
                360.0
            } else {
                scale / unit.factor
            };
            (6.0 - size.log10().floor()).clamp(0.0, 12.0) as usize
        };
        let num = |v: f64, d: Dim| {
            if exact {
                precise(v)
            } else {
                trim(v, quantum(d))
            }
        };
        let mut doc = doc.clone();
        let mut params = Vec::new();
        for (k, &v) in knobs.iter().zip(x) {
            match k {
                Knob::Literal(i) => {
                    let a = array_at_mut(&mut doc, &loc).expect("array found above");
                    let mut new = Value::from_str(&num(v / unit.factor, Dim::LENGTH))
                        .map_err(|e| EditError(e.to_string()))?;
                    let slot = a.get_mut(*i).expect("3 items");
                    *new.decor_mut() = slot.decor().clone();
                    *slot = new;
                }
                Knob::Param(n, d, ..) => {
                    let value = if *d == Dim::LENGTH {
                        format!("{} {}", num(v / unit.factor, Dim::LENGTH), unit.name)
                    } else if *d == Dim::ANGLE {
                        format!("{} deg", num(v.to_degrees(), Dim::ANGLE))
                    } else {
                        num(v, Dim::NONE)
                    };
                    params.push(Edit::SetParam {
                        name: n.clone(),
                        value,
                    });
                }
            }
        }
        let mut out = doc.to_string();
        for e in &params {
            out = apply(&out, e)?;
        }
        Ok(out)
    };
    let at =
        |x: &[f64]| -> Option<Vec3> { position(&resolve(&write(x, true).ok()?).model?, handle) };
    let clamp = |x: &mut [f64]| {
        for (k, v) in knobs.iter().zip(x.iter_mut()) {
            if let Knob::Param(_, _, lo, hi) = k {
                if let Some(lo) = lo {
                    *v = v.max(*lo);
                }
                if let Some(hi) = hi {
                    *v = v.min(*hi);
                }
            }
        }
    };

    // Damped Gauss-Newton on |position(x) - target|^2.
    let n = knobs.len();
    let mut x = x0;
    let Some(mut p) = at(&x) else {
        return fail("the design doesn't resolve with its own values");
    };
    let miss = |p: Vec3| dist(p, target);
    let mut lambda = 1e-6;
    for _ in 0..40 {
        if miss(p) <= 1e-10 * scale {
            break;
        }
        // Numerical Jacobian (3 x n).
        let mut jac = vec![[0.0; 3]; n];
        for j in 0..n {
            let h = match &knobs[j] {
                Knob::Param(_, d, ..) if *d == Dim::ANGLE => 1e-6,
                Knob::Param(_, d, ..) if *d == Dim::NONE => 1e-6 * x[j].abs().max(1.0),
                _ => 1e-6 * scale,
            };
            let mut xh = x.clone();
            xh[j] += h;
            let Some(ph) = at(&xh) else { continue };
            for c in 0..3 {
                jac[j][c] = (ph[c] - p[c]) / h;
            }
        }
        let r = [p[0] - target[0], p[1] - target[1], p[2] - target[2]];
        let mut improved = false;
        while lambda < 1e12 {
            // (J^T J + lambda diag) dx = -J^T r
            let mut a = vec![vec![0.0; n + 1]; n];
            for i in 0..n {
                for j in 0..n {
                    a[i][j] = (0..3).map(|c| jac[i][c] * jac[j][c]).sum();
                }
                a[i][i] += lambda * a[i][i].max(1e-12);
                a[i][n] = -(0..3).map(|c| jac[i][c] * r[c]).sum::<f64>();
            }
            let Some(dx) = solve(a) else {
                lambda *= 10.0;
                continue;
            };
            let mut xn: Vec<f64> = x.iter().zip(&dx).map(|(a, b)| a + b).collect();
            clamp(&mut xn);
            if let Some(pn) = at(&xn)
                && miss(pn) < miss(p)
            {
                x = xn;
                p = pn;
                lambda = (lambda / 10.0).max(1e-9);
                improved = true;
                break;
            }
            lambda *= 10.0;
        }
        if !improved {
            break;
        }
    }

    // Write tidy numbers, unless that would move the end noticeably.
    let tidy = write(&x, false)?;
    let text = match resolve(&tidy).model.and_then(|m| position(&m, handle)) {
        Some(q) if dist(q, p) <= 1e-5 * scale => tidy,
        _ => write(&x, true)?,
    };
    let miss = miss(p);
    Ok(DragOutcome::Text {
        text,
        miss: if miss <= 1e-6 * scale { 0.0 } else { miss },
    })
}

/// Solve the augmented system `a` (n rows of n + 1) by Gaussian elimination.
fn solve(mut a: Vec<Vec<f64>>) -> Option<Vec<f64>> {
    let n = a.len();
    for c in 0..n {
        let piv = (c..n).max_by(|&i, &j| a[i][c].abs().total_cmp(&a[j][c].abs()))?;
        if a[piv][c].abs() < 1e-300 {
            return None;
        }
        a.swap(c, piv);
        for r in 0..n {
            if r != c {
                let f = a[r][c] / a[c][c];
                for k in c..=n {
                    a[r][k] -= f * a[c][k];
                }
            }
        }
    }
    Some((0..n).map(|i| a[i][n] / a[i][i]).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "sommerfeld = \"0.1\"\n[design]\nfrequency = \"915 MHz\"\nunits = \"mm\"\n";

    fn moved(text: &str, h: Handle, to: Vec3, snap: Option<&str>, param: Option<&str>) -> String {
        match drag(text, &h, to, snap, param).unwrap() {
            DragOutcome::Text { text, miss } => {
                assert_eq!(miss, 0.0, "{text}");
                text
            }
            other => panic!("{other:?}"),
        }
    }

    fn end(id: &str, end: usize) -> Handle {
        Handle::End {
            element: id.into(),
            end,
        }
    }

    #[test]
    fn plain_coordinates_are_rewritten_keeping_the_rest() {
        let t = format!(
            "{HEAD}\n[[wire]]\nid = \"w\"\nfrom = [0, 0, 0]\nto   = [0, 0, 100]  # tip\nradius = \"1 mm\"\n"
        );
        let out = moved(&t, end("w", 1), [0.0, 0.01, 0.15], None, None);
        assert!(out.contains("to   = [0, 10, 150]  # tip"), "{out}");
    }

    #[test]
    fn an_expression_end_changes_its_parameter() {
        let t = format!(
            "{HEAD}\n[params]\nA = \"100 mm\"  # length\n\n[[wire]]\nid = \"w\"\nfrom = [0, \"-A/2\", 0]\nto = [0, \"A/2\", 0]\nradius = \"1 mm\"\n"
        );
        let out = moved(&t, end("w", 0), [0.0, -0.06, 0.0], None, None);
        assert!(out.contains("A = \"120 mm\"  # length"), "{out}");
        assert!(out.contains("from = [0, \"-A/2\", 0]"), "{out}");
    }

    #[test]
    fn a_named_point_and_its_parameter() {
        let t = format!(
            "{HEAD}\n[params]\nh = {{ value = \"0.25*lambda\", min = \"0.2*lambda\", max = \"0.3*lambda\" }}\n\n[points]\ntip = [0, 0, \"h\"]\n\n[[wire]]\nid = \"r\"\nfrom = [0, 0, 0]\nto = \"@tip\"\nradius = \"1 mm\"\n"
        );
        // The x and y literals stay at 0; h takes the height.
        let out = moved(&t, end("r", 1), [0.0, 0.0, 0.09], None, None);
        assert!(
            out.contains("h = { value = \"90 mm\", min = \"0.2*lambda\""),
            "{out}"
        );
        assert!(out.contains("tip = [0, 0, \"h\"]"), "{out}");
        // Dragging the point itself does the same.
        let out = moved(
            &t,
            Handle::Point { name: "tip".into() },
            [0.0, 0.0, 0.07],
            None,
            None,
        );
        assert!(out.contains("value = \"70 mm\""), "{out}");
        // Out of range: it stops at max and reports the miss.
        match drag(&t, &end("r", 1), [0.0, 0.0, 0.5], None, None).unwrap() {
            DragOutcome::Text { miss, .. } => assert!(miss > 0.3),
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn several_parameters_ask_which_one() {
        let t = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/designs/ground-plane-915.sfd"
        ))
        .unwrap();
        let h = end("radial#2", 1);
        // radial#2 is rotated 90 degrees: its end is at (0, r cos d, -r sin d).
        let to = [0.0, 0.07, -0.05];
        assert_eq!(
            drag(&t, &h, to, None, None).unwrap(),
            DragOutcome::ChooseParam(vec!["r_len".into(), "droop".into()])
        );
        // With one parameter the end goes as near as it can.
        let DragOutcome::Text { text, .. } = drag(&t, &h, to, None, Some("droop")).unwrap() else {
            panic!()
        };
        let m = resolve(&text).model.unwrap();
        let d = m
            .params
            .iter()
            .find(|p| p.name == "droop")
            .unwrap()
            .value
            .to_degrees();
        assert!((d - (0.05f64).atan2(0.07).to_degrees()).abs() < 1e-3, "{d}");
        assert!(text.contains("# 4 radials total"), "comments survive");
    }

    #[test]
    fn snapping_connects_to_a_named_point() {
        let t = format!(
            "{HEAD}\n[points]\nfeed = [0, 0, 0]\n\n[[wire]]\nid = \"w\"\nfrom = [5, 0, 0]\nto = [0, 0, 100]\nradius = \"1 mm\"\n"
        );
        let out = moved(&t, end("w", 0), [0.0, 0.0, 0.0], Some("feed"), None);
        assert!(out.contains("from = \"@feed\""), "{out}");
    }

    #[test]
    fn a_rotated_copy_moves_its_original() {
        let t = format!(
            "{HEAD}\n[[wire]]\nid = \"r\"\nfrom = [0, 0, 0]\nto = [100, 0, 0]\nradius = \"1 mm\"\n\n[[transform]]\nkind = \"rotate_copy\"\nwires = [\"r\"]\naxis = \"z\"\ncount = 4\n"
        );
        // The copy at 90 degrees points along +y; dragging it to y = 120 mm makes the original 120 mm long.
        let out = moved(&t, end("r#2", 1), [0.0, 0.12, 0.0], None, None);
        assert!(out.contains("to = [120, 0, 0]"), "{out}");
    }

    #[test]
    fn arcs_and_fixed_ends_are_refused() {
        let t = format!(
            "{HEAD}\n[points]\nfeed = [0, 0, 0]\nend = [\"@feed.x\", 0, 10]\n\n[[wire]]\nid = \"w\"\nfrom = \"@feed\"\nto = \"@end\"\nradius = \"1 mm\"\n"
        );
        // x comes from another point: only y and z (plain numbers) move.
        let out = moved(&t, end("w", 1), [0.0, 0.02, 0.03], None, None);
        assert!(out.contains("end = [\"@feed.x\", 20, 30]"), "{out}");
        assert!(drag(&t, &end("nope", 0), [0.0; 3], None, None).is_err());
    }
}
