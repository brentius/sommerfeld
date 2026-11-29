// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! The types the frontend sees. They are the app's command and event contract:
//! TypeScript types are generated from them into `app/src/bindings/`
//! (spec section 2), so changing one is an interface change.

use serde::{Deserialize, Serialize};
use specta::Type;

/// A diagnostic with its position resolved to lines and columns (1-based).
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct DiagnosticView {
    /// `error`, `warning` or `info`.
    pub severity: String,
    /// The stable code, such as `segment-too-long`.
    pub code: String,
    /// The message.
    pub message: String,
    /// A fix suggestion.
    pub help: Option<String>,
    /// The "why?" explanation.
    pub why: String,
    /// Where it points, if anywhere.
    pub span: Option<SpanView>,
}

/// A span in the design text.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, Type)]
pub struct SpanView {
    /// Byte offset of the start.
    pub start: u32,
    /// Byte offset one past the end.
    pub end: u32,
    /// Line of the start, from 1.
    pub line: u32,
    /// Column of the start in characters, from 1.
    pub column: u32,
}

/// One straight segment for the 3D view, in metres.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct SegmentView {
    /// Index into `ProjectView::elements`.
    pub element: u32,
    /// First end.
    pub start: [f64; 3],
    /// Second end.
    pub end: [f64; 3],
    /// Wire radius.
    pub radius: f64,
}

/// One wire, arc or helix, for the model tree, the table and the inspector.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct ElementView {
    /// The id.
    pub id: String,
    /// `wire`, `arc` or `helix`.
    pub kind: String,
    /// For a copy, the id it was copied from (copies can't be edited directly).
    pub copy_of: Option<String>,
    /// The expressions as written in the file, by key (`from`, `to`, `radius`, ...),
    /// for elements written in the file.
    pub fields: Vec<FieldView>,
    /// Number of segments in the mesh.
    pub segments: u32,
    /// Length, metres.
    pub length: f64,
    /// Radius, metres.
    pub radius: f64,
    /// For a straight wire, its two ends (metres), which the 3D view lets you drag.
    pub ends: Option<[[f64; 3]; 2]>,
}

/// A key and its value as written in the file (TOML source).
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct FieldView {
    /// The key.
    pub key: String,
    /// The value as written, for example `"wire_r"` or `[0, 0, "h"]`.
    pub source: String,
}

/// A parameter.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct ParamView {
    /// The name.
    pub name: String,
    /// The value expression as written.
    pub expression: String,
    /// The resolved value, formatted with its unit.
    pub display: String,
    /// The SI value.
    pub value: f64,
    /// Bounds (SI), for sliders.
    pub min: Option<f64>,
    /// See `min`.
    pub max: Option<f64>,
    /// The dimension, readable.
    pub dimension: String,
}

/// A named point, metres.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct PointView {
    /// The name.
    pub name: String,
    /// Position.
    pub position: [f64; 3],
}

/// Another entry (source, load, analysis, goal...) for the model tree.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct EntryView {
    /// The table: `source`, `load`, `tline`, `analysis`, `goal`.
    pub table: String,
    /// Its id (or a label for goals).
    pub id: String,
    /// A one-line summary.
    pub summary: String,
    /// Its keys as written in the file (empty for entries without an id, such as goals).
    pub fields: Vec<FieldView>,
}

/// Everything the window shows about the open design.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct ProjectView {
    /// The file, if it has been saved.
    pub path: Option<String>,
    /// The name shown in the title bar.
    pub name: String,
    /// The full text of the design.
    pub text: String,
    /// Whether there are unsaved changes.
    pub dirty: bool,
    /// Whether undo would do something.
    pub can_undo: bool,
    /// Whether redo would do something.
    pub can_redo: bool,
    /// The file changed on disk while there were unsaved changes.
    pub external_change: bool,
    /// Both sets of changes can be merged without conflicts.
    pub merge_available: bool,
    /// Whether the design resolved (no errors in reading it).
    pub resolved: bool,
    /// Every diagnostic.
    pub diagnostics: Vec<DiagnosticView>,
    /// The default length unit (for display).
    pub units: String,
    /// The design frequency, Hz.
    pub frequency: f64,
    /// The highest analysis frequency, Hz.
    pub f_max: f64,
    /// Parameters.
    pub params: Vec<ParamView>,
    /// Named points.
    pub points: Vec<PointView>,
    /// Wires, arcs and helices (including copies).
    pub elements: Vec<ElementView>,
    /// Sources, loads, lines, analyses and goals.
    pub entries: Vec<EntryView>,
    /// The ground, as a one-line summary.
    pub ground: String,
    /// Mesh segments.
    pub segments: Vec<SegmentView>,
    /// The engine's name and version, if found.
    pub engine: Option<String>,
    /// Whether the engine has been looked for yet (it is found in the background after startup).
    pub engine_checked: bool,
}

/// A change requested by the UI.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EditRequest {
    /// Replace the whole text (from the text view).
    ReplaceText {
        /// The new text.
        text: String,
    },
    /// Set a parameter's value expression.
    SetParam {
        /// Its name.
        name: String,
        /// The value as typed.
        value: String,
    },
    /// Set a key of an entry such as a wire, written as the user typed it.
    SetField {
        /// The array (`wire`, `source`, ...).
        table: String,
        /// The entry's id.
        id: String,
        /// The key.
        key: String,
        /// TOML source for the value.
        value: String,
    },
    /// Set a key of a plain table such as `[design]`.
    SetTableField {
        /// The table.
        table: String,
        /// The key.
        key: String,
        /// TOML source for the value.
        value: String,
    },
    /// Remove a key of an entry, so it takes its default.
    RemoveField {
        /// The array.
        table: String,
        /// The entry's id.
        id: String,
        /// The key.
        key: String,
    },
    /// Add an entry.
    AddEntry {
        /// The array.
        table: String,
        /// Keys and TOML-source values; must include `id`.
        fields: Vec<(String, String)>,
    },
    /// Remove an entry.
    RemoveEntry {
        /// The array.
        table: String,
        /// Its id.
        id: String,
    },
}

/// Whether the `sommerfeld` command is available in terminals.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct CliStatus {
    /// Where the launcher script is (or would be).
    pub launcher: Option<String>,
    /// Whether its folder is on the user's PATH.
    pub on_path: bool,
    /// What adding it to PATH would change, shown before doing it.
    pub plan: String,
}

/// Startup timing, reported once the window has been shown.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct StartupReport {
    /// Milliseconds from process start to the window being shown.
    pub window_shown_ms: f64,
}

/// Something in the 3D view that can be dragged.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DragHandle {
    /// An end of a wire (0 = `from`, 1 = `to`).
    End {
        /// The wire's id.
        element: String,
        /// Which end.
        end: u32,
    },
    /// A named point.
    Point {
        /// The point's name.
        name: String,
    },
}

/// What a drag did.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct DragResult {
    /// The new view, if the drag was applied.
    pub view: Option<ProjectView>,
    /// The end depends on several parameters: drag again naming one of these.
    pub choose: Vec<String>,
    /// How far (metres) the end stopped from where it was dropped; 0 if it got there.
    pub miss: f64,
}

/// The answer to "the file changed on disk".
#[derive(Clone, Copy, Debug, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ExternalChoice {
    /// Use the file on disk, dropping unsaved changes.
    Disk,
    /// Keep the unsaved changes (the next save overwrites the file).
    Mine,
    /// Combine both (only when they don't conflict).
    Merge,
}

/// What this build is.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct AppInfo {
    /// The product name ("Sommerfeld", "Sommerfeld Nightly", ...).
    pub name: String,
    /// The version.
    pub version: String,
    /// The release channel.
    pub channel: crate::channel::Channel,
    /// The terminal command this build sets up.
    pub command: String,
}
