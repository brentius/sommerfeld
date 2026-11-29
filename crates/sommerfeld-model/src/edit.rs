// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Editing a design through `toml_edit`, and the edit log (spec section 3.4).
//!
//! The file text is the single source of truth. Structured edits from the
//! app (set a parameter, change a wire's radius, add a source) are applied
//! to a `toml_edit` document, so comments, ordering and formatting written by
//! hand survive. A replaced value keeps the old value's surrounding
//! whitespace and trailing comment. The [`History`] records every change as a
//! text snapshot, and works the same for structured edits and for edits made
//! in the text view.

use std::str::FromStr;

use serde::{Deserialize, Serialize};
use toml_edit::{ArrayOfTables, DocumentMut, InlineTable, Item, Table, Value};

/// One change to a design.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Edit {
    /// Replace the whole text (from the text view).
    ReplaceText {
        /// The new text.
        text: String,
    },
    /// Set a parameter's value. For a parameter written as a table
    /// (`{ value = ..., min = ... }`) only `value` changes.
    SetParam {
        /// The parameter name.
        name: String,
        /// The new value, as the user typed it (an expression or a number).
        value: String,
    },
    /// Set a key of a table in an array of tables, found by its `id`
    /// (`[[wire]]`, `[[source]]`, ...).
    SetField {
        /// The array: `wire`, `arc`, `helix`, `source`, `load`, `tline`, `analysis`.
        table: String,
        /// The `id` of the entry.
        id: String,
        /// The key to set.
        key: String,
        /// The new value as TOML source (for example `"0.5 mm"` with quotes, `11` or `[0, 0, "h"]`).
        value: String,
    },
    /// Set a key of a plain table such as `[design]`, `[ground]` or `[mesh]`
    /// (created if missing).
    SetTableField {
        /// The table name.
        table: String,
        /// The key to set.
        key: String,
        /// The new value as TOML source.
        value: String,
    },
    /// Remove a key from an entry of an array of tables.
    RemoveField {
        /// The array.
        table: String,
        /// The entry's `id`.
        id: String,
        /// The key to remove.
        key: String,
    },
    /// Append an entry to an array of tables.
    AddEntry {
        /// The array.
        table: String,
        /// Its keys and values (TOML source), in order. Must include `id`.
        fields: Vec<(String, String)>,
    },
    /// Remove an entry from an array of tables.
    RemoveEntry {
        /// The array.
        table: String,
        /// The entry's `id`.
        id: String,
    },
}

/// Why an edit couldn't be applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditError(pub String);

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for EditError {}

fn fail<T>(msg: impl Into<String>) -> Result<T, EditError> {
    Err(EditError(msg.into()))
}

/// The TOML value for something a user typed in an expression field: a
/// number stays a number, anything else becomes a string.
pub fn user_value(input: &str) -> String {
    let t = input.trim();
    if t.parse::<f64>().is_ok() && !t.contains(['n', 'N', 'i', 'I']) {
        t.to_string()
    } else {
        let mut s = String::from("\"");
        for c in t.chars() {
            match c {
                '"' => s.push_str("\\\""),
                '\\' => s.push_str("\\\\"),
                c => s.push(c),
            }
        }
        s.push('"');
        s
    }
}

fn parse_value(src: &str) -> Result<Value, EditError> {
    Value::from_str(src.trim()).map_err(|e| EditError(format!("'{src}' is not a TOML value: {e}")))
}

/// Replace `slot` with `new`, keeping the old value's decor (whitespace and trailing comment).
fn replace_keeping_decor(slot: &mut Value, mut new: Value) {
    let decor = slot.decor().clone();
    *new.decor_mut() = decor;
    *slot = new;
}

fn set_in_table(t: &mut dyn toml_edit::TableLike, key: &str, value: Value) {
    match t.get_mut(key) {
        Some(Item::Value(v)) => replace_keeping_decor(v, value),
        _ => {
            t.insert(key, Item::Value(value));
        }
    }
}

fn entries<'a>(doc: &'a mut DocumentMut, table: &str) -> Result<&'a mut ArrayOfTables, EditError> {
    match doc.get_mut(table) {
        Some(Item::ArrayOfTables(a)) => Ok(a),
        Some(_) => fail(format!("'{table}' is not a list of tables in this file")),
        None => fail(format!("the file has no [[{table}]]")),
    }
}

fn entry<'a>(doc: &'a mut DocumentMut, table: &str, id: &str) -> Result<&'a mut Table, EditError> {
    entries(doc, table)?
        .iter_mut()
        .find(|t| t.get("id").and_then(Item::as_str) == Some(id))
        .ok_or_else(|| EditError(format!("no [[{table}]] with id '{id}'")))
}

/// Apply `edit` to the design text `text`, returning the new text.
pub fn apply(text: &str, edit: &Edit) -> Result<String, EditError> {
    if let Edit::ReplaceText { text } = edit {
        return Ok(text.clone());
    }
    let mut doc = DocumentMut::from_str(text).map_err(|e| {
        EditError(format!(
            "the file isn't valid TOML, so it can only be edited as text ({})",
            e.message().trim()
        ))
    })?;
    match edit {
        Edit::ReplaceText { .. } => unreachable!(),
        Edit::SetParam { name, value } => {
            let new = parse_value(&user_value(value))?;
            let params = doc
                .entry("params")
                .or_insert_with(|| Item::Table(Table::new()));
            let Some(params) = params.as_table_like_mut() else {
                return fail("[params] is not a table");
            };
            match params.get_mut(name) {
                Some(Item::Value(Value::InlineTable(t))) => set_in_table(t, "value", new),
                Some(Item::Table(t)) => set_in_table(t, "value", new),
                Some(Item::Value(v)) => replace_keeping_decor(v, new),
                _ => {
                    params.insert(name, Item::Value(new));
                }
            }
        }
        Edit::SetField {
            table,
            id,
            key,
            value,
        } => {
            let new = parse_value(value)?;
            set_in_table(entry(&mut doc, table, id)?, key, new);
        }
        Edit::SetTableField { table, key, value } => {
            let new = parse_value(value)?;
            let t = doc
                .entry(table)
                .or_insert_with(|| Item::Table(Table::new()));
            match t.as_table_like_mut() {
                Some(t) => set_in_table(t, key, new),
                None => return fail(format!("[{table}] is not a table")),
            }
        }
        Edit::RemoveField { table, id, key } => {
            entry(&mut doc, table, id)?.remove(key);
        }
        Edit::AddEntry { table, fields } => {
            let mut t = Table::new();
            for (k, v) in fields {
                t.insert(k, Item::Value(parse_value(v)?));
            }
            if !fields.iter().any(|(k, _)| k == "id") {
                return fail("a new entry needs an id");
            }
            match doc
                .entry(table)
                .or_insert_with(|| Item::ArrayOfTables(ArrayOfTables::new()))
            {
                Item::ArrayOfTables(a) => a.push(t),
                _ => return fail(format!("'{table}' is not a list of tables in this file")),
            }
        }
        Edit::RemoveEntry { table, id } => {
            let a = entries(&mut doc, table)?;
            let Some(i) = a
                .iter()
                .position(|t| t.get("id").and_then(Item::as_str) == Some(id))
            else {
                return fail(format!("no [[{table}]] with id '{id}'"));
            };
            a.remove(i);
            if a.is_empty() {
                doc.remove(table);
            }
        }
    }
    Ok(doc.to_string())
}

/// A design's text with an undo/redo log of text snapshots.
#[derive(Clone, Debug)]
pub struct History {
    current: String,
    undo: Vec<(String, Option<String>)>,
    redo: Vec<String>,
    /// The coalescing group of the most recent change, if any.
    last_group: Option<String>,
    /// The text as last saved.
    saved: String,
}

impl History {
    /// Start a history at `text` (as loaded from disk).
    pub fn new(text: String) -> Self {
        History {
            saved: text.clone(),
            current: text,
            undo: Vec::new(),
            redo: Vec::new(),
            last_group: None,
        }
    }

    /// The current text.
    pub fn text(&self) -> &str {
        &self.current
    }

    /// Apply `edit`. Consecutive edits with the same `group` (for example
    /// every step of one slider drag) form a single undo step.
    pub fn apply(&mut self, edit: &Edit, group: Option<&str>) -> Result<(), EditError> {
        let new = apply(&self.current, edit)?;
        if new == self.current {
            return Ok(());
        }
        let coalesce =
            group.is_some() && self.last_group.as_deref() == group && !self.undo.is_empty();
        if !coalesce {
            self.undo
                .push((self.current.clone(), group.map(str::to_string)));
        }
        self.current = new;
        self.redo.clear();
        self.last_group = group.map(str::to_string);
        Ok(())
    }

    /// End the current coalescing group, so the next edit is a new undo step.
    pub fn end_group(&mut self) {
        self.last_group = None;
    }

    /// Undo the last change. Returns false if there is nothing to undo.
    pub fn undo(&mut self) -> bool {
        match self.undo.pop() {
            Some((text, _)) => {
                self.redo.push(std::mem::replace(&mut self.current, text));
                self.last_group = None;
                true
            }
            None => false,
        }
    }

    /// Redo the last undone change. Returns false if there is nothing to redo.
    pub fn redo(&mut self) -> bool {
        match self.redo.pop() {
            Some(text) => {
                self.undo
                    .push((std::mem::replace(&mut self.current, text), None));
                self.last_group = None;
                true
            }
            None => false,
        }
    }

    /// Whether [`History::undo`] would do something.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether [`History::redo`] would do something.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Whether the text differs from the last saved text.
    pub fn dirty(&self) -> bool {
        self.current != self.saved
    }

    /// Record that the current text was saved.
    pub fn mark_saved(&mut self) {
        self.saved = self.current.clone();
    }

    /// The text as last saved (or loaded): the base of a three-way merge.
    pub fn saved(&self) -> &str {
        &self.saved
    }

    /// Record that the file on disk now holds `text` (after merging a change
    /// made outside the app), so `dirty` compares against it.
    pub fn set_saved(&mut self, text: String) {
        self.saved = text;
    }

    /// The file changed on disk to `text`. If there are no unsaved changes
    /// it is taken as an ordinary (undoable) change; otherwise the caller
    /// must ask the user (the three-way merge prompt of spec section 3.4).
    pub fn external_change(&mut self, text: String) -> Result<(), String> {
        if self.dirty() {
            return Err(text);
        }
        if text != self.current {
            self.undo
                .push((std::mem::replace(&mut self.current, text.clone()), None));
            self.redo.clear();
        }
        self.saved = text;
        self.last_group = None;
        Ok(())
    }
}

/// Make an inline table value from (key, TOML source) pairs.
pub fn inline_table(fields: &[(&str, &str)]) -> Result<String, EditError> {
    let mut t = InlineTable::new();
    for (k, v) in fields {
        t.insert(*k, parse_value(v)?);
    }
    Ok(Value::InlineTable(t).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"sommerfeld = "0.1"   # version

[design]
frequency = "915 MHz"   # the design frequency

[params]
h      = { value = "0.25*lambda", min = "0.2*lambda" }   # height
wire_r = "1 mm"   # radius

# The radiator.
[[wire]]
id     = "radiator"
from   = [0, 0, 0]
to     = [0, 0, "h"]
radius = "wire_r"   # keep this comment
"#;

    #[test]
    fn set_param_keeps_comments_and_layout() {
        let out = apply(
            SRC,
            &Edit::SetParam {
                name: "wire_r".into(),
                value: "1.5 mm".into(),
            },
        )
        .unwrap();
        assert!(out.contains("wire_r = \"1.5 mm\"   # radius"), "{out}");
        let out = apply(
            &out,
            &Edit::SetParam {
                name: "h".into(),
                value: "0.24*lambda".into(),
            },
        )
        .unwrap();
        assert!(
            out.contains("h      = { value = \"0.24*lambda\", min = \"0.2*lambda\" }   # height"),
            "{out}"
        );
        // Everything else is byte-for-byte unchanged.
        let back = apply(
            &out,
            &Edit::SetParam {
                name: "h".into(),
                value: "0.25*lambda".into(),
            },
        )
        .unwrap();
        let back = apply(
            &back,
            &Edit::SetParam {
                name: "wire_r".into(),
                value: "1 mm".into(),
            },
        )
        .unwrap();
        assert_eq!(back, SRC);
    }

    #[test]
    fn set_field_by_id() {
        let out = apply(
            SRC,
            &Edit::SetField {
                table: "wire".into(),
                id: "radiator".into(),
                key: "radius".into(),
                value: user_value("2 mm"),
            },
        )
        .unwrap();
        assert!(
            out.contains("radius = \"2 mm\"   # keep this comment"),
            "{out}"
        );
        assert!(out.contains("# The radiator."));
        let out = apply(
            &out,
            &Edit::SetField {
                table: "wire".into(),
                id: "radiator".into(),
                key: "segments".into(),
                value: "11".into(),
            },
        )
        .unwrap();
        assert!(crate::resolve(&out).model.unwrap().elements[0].segments == Some(11));
    }

    #[test]
    fn add_and_remove_entries() {
        let out = apply(
            SRC,
            &Edit::AddEntry {
                table: "source".into(),
                fields: vec![
                    ("id".into(), "\"port1\"".into()),
                    ("wire".into(), "\"radiator\"".into()),
                    ("at".into(), "\"start\"".into()),
                ],
            },
        )
        .unwrap();
        let m = crate::resolve(&out).model.unwrap();
        assert_eq!(m.sources[0].id, "port1");
        let out = apply(
            &out,
            &Edit::RemoveEntry {
                table: "source".into(),
                id: "port1".into(),
            },
        )
        .unwrap();
        assert!(!out.contains("[[source]]"), "{out}");
        assert!(
            apply(
                SRC,
                &Edit::RemoveEntry {
                    table: "wire".into(),
                    id: "nope".into()
                }
            )
            .is_err()
        );
    }

    #[test]
    fn user_values() {
        assert_eq!(user_value("3"), "3");
        assert_eq!(user_value(" 1e-3 "), "1e-3");
        assert_eq!(user_value("0.25*lambda"), "\"0.25*lambda\"");
        assert_eq!(user_value("inf"), "\"inf\"");
    }

    #[test]
    fn history_undo_redo_and_groups() {
        let mut h = History::new(SRC.to_string());
        assert!(!h.dirty() && !h.can_undo());
        // A drag: three steps in one group are one undo step.
        for v in ["1.1 mm", "1.2 mm", "1.3 mm"] {
            h.apply(
                &Edit::SetParam {
                    name: "wire_r".into(),
                    value: v.into(),
                },
                Some("drag"),
            )
            .unwrap();
        }
        h.end_group();
        h.apply(
            &Edit::SetParam {
                name: "h".into(),
                value: "0.3*lambda".into(),
            },
            None,
        )
        .unwrap();
        assert!(h.dirty());
        assert!(h.undo());
        assert!(h.text().contains("\"1.3 mm\"") && h.text().contains("0.25*lambda"));
        assert!(h.undo());
        assert_eq!(h.text(), SRC);
        assert!(!h.undo());
        assert!(h.redo());
        assert!(h.text().contains("\"1.3 mm\""));
        // A text edit is undoable the same way.
        h.apply(
            &Edit::ReplaceText {
                text: "sommerfeld = \"0.1\"\n".into(),
            },
            None,
        )
        .unwrap();
        assert!(!h.can_redo());
        h.undo();
        assert!(h.text().contains("\"1.3 mm\""));
    }

    #[test]
    fn external_changes() {
        let mut h = History::new(SRC.to_string());
        assert!(h.external_change("x = 1\n".into()).is_ok());
        assert_eq!(h.text(), "x = 1\n");
        assert!(!h.dirty());
        h.undo();
        assert_eq!(h.text(), SRC);
        // With unsaved changes the caller has to ask.
        assert!(h.dirty());
        assert!(h.external_change("y = 2\n".into()).is_err());
    }
}
