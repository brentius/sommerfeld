// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! The keyboard-only rule (spec section 3): everything with meaning in a
//! design file is printable ASCII. Only the free-text fields and comments may
//! hold other UTF-8 characters.

use toml_edit::{Item, Value};

use crate::diag::Diagnostic;
use crate::span::Span;

/// Keys whose string values are free text and may hold any UTF-8.
pub const FREE_TEXT_KEYS: &[&str] = &["name", "description", "doc"];

/// The ASCII spelling to suggest for a common non-ASCII character.
pub fn suggestion(c: char) -> Option<&'static str> {
    Some(match c {
        'λ' => "lambda",
        '°' => "deg",
        'Ω' => "ohm",
        'µ' | 'μ' => "u",
        'π' => "pi",
        '×' | '·' => "*",
        '÷' => "/",
        '−' | '–' | '—' => "-",
        '²' => "^2",
        '³' => "^3",
        '≤' => "<=",
        '≥' => ">=",
        '‘' | '’' => "'",
        '“' | '”' => "\"",
        '\u{a0}' => "a normal space",
        _ => return None,
    })
}

/// Report every non-ASCII character in keys and in values outside free-text fields.
pub fn check(src: &str, root: &Item, out: &mut Vec<Diagnostic>) {
    walk_item(src, root, None, out);
}

fn report(src: &str, span: Option<Span>, text: &str, what: &str, out: &mut Vec<Diagnostic>) {
    // Locate the first offending character in the source, if the span covers it exactly.
    let Some(c) = text.chars().find(|c| !c.is_ascii()) else {
        return;
    };
    let mut at = span;
    if let Some(s) = span
        && let Some(raw) = src.get(s.start..s.end)
        && let Some(pos) = raw.find(c)
    {
        at = Some(Span::new(s.start + pos, s.start + pos + c.len_utf8()));
    }
    let mut d = Diagnostic::error(
        "non-ascii",
        format!(
            "found '{}' in {what}; only ASCII is allowed here",
            c.escape_debug()
        ),
    )
    .at(at);
    d = match suggestion(c) {
        Some(s) => d.help(format!("did you mean '{s}'?")),
        None => d.help("only name, description, doc and comments may use other characters"),
    };
    out.push(d);
}

fn walk_item(src: &str, item: &Item, key: Option<&str>, out: &mut Vec<Diagnostic>) {
    match item {
        Item::None => {}
        Item::Value(v) => walk_value(src, v, key, out),
        Item::Table(t) => walk_table(src, t, out),
        Item::ArrayOfTables(a) => {
            for t in a.iter() {
                walk_table(src, t, out);
            }
        }
    }
}

fn walk_table(src: &str, t: &dyn toml_edit::TableLike, out: &mut Vec<Diagnostic>) {
    for (k, item) in t.iter() {
        if let Some((key, _)) = t.get_key_value(k)
            && !k.is_ascii()
        {
            report(src, key.span().map(Span::from), k, "a key", out);
        }
        walk_item(src, item, Some(k), out);
    }
}

fn walk_value(src: &str, v: &Value, key: Option<&str>, out: &mut Vec<Diagnostic>) {
    match v {
        Value::String(s) => {
            let free = key.is_some_and(|k| FREE_TEXT_KEYS.contains(&k));
            if !free {
                report(src, v.span().map(Span::from), s.value(), "a value", out);
            }
        }
        Value::Array(a) => {
            for x in a.iter() {
                walk_value(src, x, key, out);
            }
        }
        Value::InlineTable(t) => walk_table(src, t, out),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diags(src: &str) -> Vec<Diagnostic> {
        let doc = toml_edit::Document::parse(src).unwrap();
        let mut out = Vec::new();
        check(src, doc.as_item(), &mut out);
        out
    }

    #[test]
    fn rejects_non_ascii_values_and_suggests() {
        let src = "[params]\nh = \"0.25*λ\"\n";
        let d = diags(src);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].help.as_deref(), Some("did you mean 'lambda'?"));
        let s = d[0].span.unwrap();
        assert_eq!(&src[s.start..s.end], "λ");
    }

    #[test]
    fn allows_free_text() {
        assert!(diags("[design]\nname = \"Ground plane 915 MHz – λ/4\"\n# comment λ\n").is_empty());
        assert!(diags("[params]\nh = { value = \"1 mm\", doc = \"höhe\" }\n").is_empty());
    }

    #[test]
    fn rejects_non_ascii_keys_and_nested_values() {
        assert_eq!(diags("[params]\n\"λ\" = 1\n").len(), 1);
        assert_eq!(diags("[points]\np = [0, \"1 µm\", 0]\n").len(), 1);
        assert_eq!(diags("[[wire]]\nid = \"a\"\nradius = \"1 µm\"\n").len(), 1);
    }
}
