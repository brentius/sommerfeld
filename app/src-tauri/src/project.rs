// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! The open design: its text and edit history, and everything derived from it.
//!
//! The core owns the document (spec section 9.1): every change, from the UI,
//! the text view or the file on disk, goes through [`sommerfeld_model::edit`],
//! and the view is recomputed from the new text.

use std::path::{Path, PathBuf};
use std::str::FromStr;

use sommerfeld_model::drag;
use sommerfeld_model::edit::{Edit, History};
use sommerfeld_model::model::{GroundKind, GroundModel, Model};
use sommerfeld_model::units::{self, Dim, Quantity};
use sommerfeld_model::{Diagnostic, LineIndex, resolve};

use crate::view::*;

/// A new, unsaved design.
pub const UNTITLED: &str = r#"# A new Sommerfeld design: a half-wave dipole for 433 MHz.
sommerfeld = "0.1"

[design]
name      = "Untitled"
frequency = "433 MHz"
units     = "mm"

[params]
len    = "0.48*lambda"
wire_r = "1 mm"

[[wire]]
id     = "dipole"
from   = [0, "-len/2", 0]
to     = [0, "len/2", 0]
radius = "wire_r"

[[source]]
id   = "feed"
wire = "dipole"
at   = "center"

[[analysis]]
id     = "band"
kind   = "sweep"
from   = "420 MHz"
to     = "450 MHz"
points = 31
"#;

/// The open design.
pub struct Project {
    /// The file, once saved.
    pub path: Option<PathBuf>,
    /// The text and its undo log.
    pub history: History,
    /// The file changed on disk while there were unsaved changes; holds the new text.
    pub pending_external: Option<String>,
    /// The text we last wrote, so the watcher can ignore our own saves.
    pub last_written: Option<String>,
}

impl Project {
    /// A new untitled design.
    pub fn untitled() -> Self {
        Project {
            path: None,
            history: History::new(UNTITLED.to_string()),
            pending_external: None,
            last_written: None,
        }
    }

    /// Open `path`.
    pub fn open(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("can't read {}: {e}", path.display()))?;
        Ok(Project {
            path: Some(path.to_path_buf()),
            history: History::new(text),
            pending_external: None,
            last_written: None,
        })
    }

    /// Save to `path` (or the current path).
    pub fn save(&mut self, path: Option<&Path>) -> Result<(), String> {
        let path = match path {
            Some(p) => p.to_path_buf(),
            None => self
                .path
                .clone()
                .ok_or("the design has no file yet; use Save As")?,
        };
        // Write atomically: a temporary file next to it, then rename.
        let tmp = path.with_extension("sfd.tmp");
        std::fs::write(&tmp, self.history.text())
            .map_err(|e| format!("can't write {}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &path).map_err(|e| format!("can't write {}: {e}", path.display()))?;
        self.last_written = Some(self.history.text().to_string());
        self.history.mark_saved();
        self.path = Some(path);
        Ok(())
    }

    /// Apply a UI edit.
    pub fn edit(&mut self, req: EditRequest, group: Option<&str>) -> Result<(), String> {
        let edit = match req {
            EditRequest::ReplaceText { text } => Edit::ReplaceText { text },
            EditRequest::SetParam { name, value } => Edit::SetParam { name, value },
            EditRequest::SetField {
                table,
                id,
                key,
                value,
            } => Edit::SetField {
                table,
                id,
                key,
                value,
            },
            EditRequest::SetTableField { table, key, value } => {
                Edit::SetTableField { table, key, value }
            }
            EditRequest::RemoveField { table, id, key } => Edit::RemoveField { table, id, key },
            EditRequest::AddEntry { table, fields } => Edit::AddEntry { table, fields },
            EditRequest::RemoveEntry { table, id } => Edit::RemoveEntry { table, id },
        };
        self.history.apply(&edit, group).map_err(|e| e.to_string())
    }

    /// The file on disk changed to `text`.
    pub fn on_disk_change(&mut self, text: String) {
        if self.last_written.as_deref() == Some(text.as_str()) || text == self.history.text() {
            return; // our own save, or nothing changed
        }
        if text.is_empty() && !self.history.text().is_empty() {
            return; // most likely caught mid-write; the next event has the content
        }
        if let Err(theirs) = self.history.external_change(text) {
            self.pending_external = Some(theirs);
        }
    }

    /// The three-way merge of the last saved text, ours and the file on disk,
    /// if the changes don't overlap (spec section 3.4).
    pub fn merged_external(&self) -> Option<String> {
        let theirs = self.pending_external.as_ref()?;
        diffy::merge(self.history.saved(), self.history.text(), theirs).ok()
    }

    /// Resolve the external-change prompt.
    pub fn resolve_external(&mut self, choice: ExternalChoice) {
        let merged = self.merged_external();
        let Some(disk) = self.pending_external.take() else {
            return;
        };
        match choice {
            // Nothing to do: the next save overwrites the file.
            ExternalChoice::Mine => {}
            ExternalChoice::Disk => {
                let _ = self.history.apply(&Edit::ReplaceText { text: disk }, None);
                self.history.mark_saved();
            }
            ExternalChoice::Merge => match merged {
                // The result is unsaved (it holds our changes), and the file
                // on disk becomes the new base.
                Some(text) => {
                    let _ = self.history.apply(&Edit::ReplaceText { text }, None);
                    self.history.set_saved(disk);
                }
                None => self.pending_external = Some(disk),
            },
        }
    }

    /// Drag a wire end or a named point to `to` (metres), as one undo step.
    /// Returns the parameters to choose from, if the drag needs that, and
    /// how far from `to` the end stopped.
    pub fn drag(
        &mut self,
        handle: &DragHandle,
        to: [f64; 3],
        snap: Option<&str>,
        param: Option<&str>,
    ) -> Result<(Vec<String>, f64), String> {
        let h = match handle {
            DragHandle::End { element, end } => drag::Handle::End {
                element: element.clone(),
                end: (*end).min(1) as usize,
            },
            DragHandle::Point { name } => drag::Handle::Point { name: name.clone() },
        };
        match drag::drag(self.history.text(), &h, to, snap, param).map_err(|e| e.to_string())? {
            drag::DragOutcome::ChooseParam(names) => Ok((names, 0.0)),
            drag::DragOutcome::Text { text, miss } => {
                self.history
                    .apply(&Edit::ReplaceText { text }, None)
                    .map_err(|e| e.to_string())?;
                Ok((Vec::new(), miss))
            }
        }
    }

    /// The view of the current text.
    pub fn view(&self, engine: Option<String>) -> ProjectView {
        view_of(self, engine)
    }
}

fn diag_view(d: &Diagnostic, src: &str, index: &LineIndex) -> DiagnosticView {
    DiagnosticView {
        severity: d.severity.as_str().into(),
        code: d.code.into(),
        message: d.message.clone(),
        help: d.help.clone(),
        why: d.why().into(),
        span: d.span.map(|s| {
            let lc = index.line_col(src, s.start);
            SpanView {
                start: s.start as u32,
                end: s.end as u32,
                line: lc.line as u32,
                column: lc.column as u32,
            }
        }),
    }
}

/// The source text of each key of each `[[table]]` entry, by id.
fn written_fields(text: &str) -> Vec<(String, String, Vec<FieldView>)> {
    let Ok(doc) = toml_edit::DocumentMut::from_str(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for table in [
        "wire", "arc", "helix", "source", "load", "tline", "analysis",
    ] {
        let Some(toml_edit::Item::ArrayOfTables(a)) = doc.get(table) else {
            continue;
        };
        for t in a.iter() {
            let Some(id) = t.get("id").and_then(toml_edit::Item::as_str) else {
                continue;
            };
            let fields = t
                .iter()
                .filter(|(k, _)| *k != "id")
                .filter_map(|(k, v)| {
                    let mut v = v.as_value()?.clone();
                    v.decor_mut().clear();
                    Some(FieldView {
                        key: k.to_string(),
                        source: v.to_string(),
                    })
                })
                .collect();
            out.push((table.to_string(), id.to_string(), fields));
        }
    }
    out
}

fn fields_of(
    written: &[(String, String, Vec<FieldView>)],
    table: &str,
    id: &str,
) -> Vec<FieldView> {
    written
        .iter()
        .find(|(t, i, _)| t == table && i == id)
        .map(|(_, _, f)| f.clone())
        .unwrap_or_default()
}

fn param_expressions(text: &str) -> Vec<(String, String)> {
    let Ok(doc) = toml_edit::DocumentMut::from_str(text) else {
        return Vec::new();
    };
    let Some(params) = doc.get("params").and_then(toml_edit::Item::as_table_like) else {
        return Vec::new();
    };
    params
        .iter()
        .filter_map(|(k, v)| {
            let value = match v.as_table_like() {
                Some(t) => t.get("value")?.as_value()?.clone(),
                None => v.as_value()?.clone(),
            };
            let s = match value.as_str() {
                Some(s) => s.to_string(),
                None => {
                    let mut v = value;
                    v.decor_mut().clear();
                    v.to_string()
                }
            };
            Some((k.to_string(), s))
        })
        .collect()
}

fn view_of(p: &Project, engine: Option<String>) -> ProjectView {
    let text = p.history.text();
    let index = LineIndex::new(text);
    let resolved = resolve(text);
    let mut diags = resolved.diagnostics;
    let name_from_path = p
        .path
        .as_ref()
        .and_then(|p| p.file_stem())
        .map(|s| s.to_string_lossy().into_owned());
    let mut v = ProjectView {
        path: p.path.as_ref().map(|p| p.display().to_string()),
        name: name_from_path.clone().unwrap_or_else(|| "Untitled".into()),
        text: text.to_string(),
        dirty: p.history.dirty(),
        can_undo: p.history.can_undo(),
        can_redo: p.history.can_redo(),
        external_change: p.pending_external.is_some(),
        merge_available: p.merged_external().is_some(),
        resolved: resolved.model.is_some(),
        diagnostics: Vec::new(),
        units: "m".into(),
        frequency: 0.0,
        f_max: 0.0,
        params: Vec::new(),
        points: Vec::new(),
        elements: Vec::new(),
        entries: Vec::new(),
        ground: String::new(),
        segments: Vec::new(),
        engine,
        engine_checked: true,
    };
    if let Some(m) = &resolved.model {
        fill_from_model(&mut v, m, text, &mut diags);
        if let Some(n) = &m.design.name
            && name_from_path.is_none()
        {
            v.name = n.clone();
        }
    }
    diags.sort_by_key(|d| d.span.map_or(0, |s| s.start));
    v.diagnostics = diags.iter().map(|d| diag_view(d, text, &index)).collect();
    v
}

fn fill_from_model(v: &mut ProjectView, m: &Model, text: &str, diags: &mut Vec<Diagnostic>) {
    let unit = units::length_unit(m.design.units).expect("validated unit");
    v.units = m.design.units.into();
    v.frequency = m.design.frequency;
    v.f_max = m.f_max();
    let exprs = param_expressions(text);
    v.params = m
        .params
        .iter()
        .map(|p| ParamView {
            name: p.name.clone(),
            expression: exprs
                .iter()
                .find(|(n, _)| *n == p.name)
                .map(|(_, e)| e.clone())
                .unwrap_or_default(),
            display: units::display(Quantity::new(p.value, p.dim), unit),
            value: p.value,
            min: p.min,
            max: p.max,
            dimension: p.dimension.clone(),
        })
        .collect();
    v.points = m
        .points
        .iter()
        .map(|p| PointView {
            name: p.name.clone(),
            position: p.position,
        })
        .collect();

    let (mesh, d) = sommerfeld_mesh::mesh(m);
    diags.extend(d);
    diags.extend(sommerfeld_mesh::check(
        m,
        &mesh,
        &sommerfeld_nec2::CAPABILITIES,
    ));
    let written = written_fields(text);
    v.elements = m
        .elements
        .iter()
        .map(|e| {
            let em = mesh.elements.iter().find(|x| x.id == e.id);
            ElementView {
                id: e.id.clone(),
                kind: e.kind.as_str().into(),
                copy_of: e.copy_of.clone(),
                fields: fields_of(&written, e.kind.as_str(), &e.id),
                segments: em.map_or(0, |x| x.segment_count as u32),
                length: e.path.length(),
                radius: e.radius,
                ends: e.path.is_line().then(|| e.path.ends()),
            }
        })
        .collect();
    v.segments = mesh
        .segments
        .iter()
        .map(|s| {
            let id = &mesh.elements[s.element].id;
            SegmentView {
                element: m.elements.iter().position(|e| &e.id == id).unwrap_or(0) as u32,
                start: s.start,
                end: s.end,
                radius: s.radius,
            }
        })
        .collect();

    let hz = |f: f64| units::display(Quantity::new(f, Dim::FREQUENCY), unit);
    for s in &m.sources {
        v.entries.push(EntryView {
            table: "source".into(),
            id: s.id.clone(),
            summary: format!("on {}", s.element),
            fields: fields_of(&written, "source", &s.id),
        });
    }
    for l in &m.loads {
        v.entries.push(EntryView {
            table: "load".into(),
            id: l.id.clone(),
            summary: format!("on {}", l.element),
            fields: fields_of(&written, "load", &l.id),
        });
    }
    for t in &m.tlines {
        v.entries.push(EntryView {
            table: "tline".into(),
            id: t.id.clone(),
            summary: "transmission line".into(),
            fields: fields_of(&written, "tline", &t.id),
        });
    }
    for a in &m.analyses {
        let summary = match &a.sweep {
            Some(s) => format!("{} to {}, {} points", hz(s.from), hz(s.to), s.points),
            None => format!("{:?}", a.kind).to_lowercase(),
        };
        v.entries.push(EntryView {
            table: "analysis".into(),
            id: a.id.clone(),
            summary,
            fields: fields_of(&written, "analysis", &a.id),
        });
    }
    for g in &m.goals {
        v.entries.push(EntryView {
            table: "goal".into(),
            id: format!("{} {} {}", g.metric, g.op, g.value),
            summary: format!("on {}", g.analysis),
            fields: Vec::new(),
        });
    }
    v.ground = match m.ground.kind {
        GroundKind::FreeSpace => "free space".into(),
        GroundKind::Perfect => "perfect ground".into(),
        GroundKind::Real => format!(
            "real ground ({}{})",
            if m.ground.model == Some(GroundModel::Reflection) {
                "reflection"
            } else {
                "Sommerfeld"
            },
            m.ground
                .preset
                .as_deref()
                .map(|p| format!(", {p}"))
                .unwrap_or_default()
        ),
    };
}
