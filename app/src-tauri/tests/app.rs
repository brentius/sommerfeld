// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Tests of the app shell's logic (an integration test, so that on Windows it
//! links the common-controls manifest; see build.rs).

use std::path::{Path, PathBuf};

use sommerfeld_app::cli_shim::{MARKER, install, launcher_path, render};
use sommerfeld_app::project::{Project, UNTITLED};
use sommerfeld_app::view::{DragHandle, EditRequest, ExternalChoice};

/// The committed bindings must match the Rust types (CI fails if they are stale).
#[test]
fn bindings_are_current() {
    let dir = tempfile::tempdir().unwrap();
    let fresh = dir.path().join("index.ts");
    sommerfeld_app::export_bindings(&fresh).unwrap();
    let committed = Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/bindings/index.ts");
    let norm = |s: String| s.replace("\r\n", "\n");
    let want = norm(std::fs::read_to_string(&fresh).unwrap());
    let have = norm(std::fs::read_to_string(&committed).unwrap_or_default());
    assert!(
        want == have,
        "app/src/bindings/index.ts is stale: run `cargo run --example export-bindings` in app/src-tauri"
    );
}

#[test]
fn sfd_arguments() {
    let args = vec!["app".to_string(), "--flag".into(), "design.SFD".into()];
    assert_eq!(
        sommerfeld_app::sfd_arg(&args, Path::new("/w")),
        Some(PathBuf::from("/w").join("design.SFD"))
    );
    assert_eq!(
        sommerfeld_app::sfd_arg(&["app".to_string()], Path::new("/w")),
        None
    );
}

#[test]
fn untitled_design_is_valid_and_viewable() {
    let v = Project::untitled().view(None);
    assert!(v.resolved, "{:#?}", v.diagnostics);
    assert!(
        v.diagnostics.iter().all(|d| d.severity != "error"),
        "{:#?}",
        v.diagnostics
    );
    assert_eq!(v.elements.len(), 1);
    assert!(v.segments.len() >= 11);
    assert_eq!(v.params[0].expression, "0.48*lambda");
    assert!(
        v.elements[0]
            .fields
            .iter()
            .any(|f| f.key == "radius" && f.source == "\"wire_r\"")
    );
}

#[test]
fn edits_undo_and_external_changes() {
    let mut p = Project::untitled();
    p.edit(
        EditRequest::SetParam {
            name: "wire_r".into(),
            value: "2 mm".into(),
        },
        None,
    )
    .unwrap();
    assert!(p.view(None).dirty);
    assert!(p.history.undo());
    assert!(!p.view(None).dirty);
    // An external change while clean is applied; while dirty it waits for the user.
    p.on_disk_change("sommerfeld = \"0.1\"\n".into());
    assert_eq!(p.history.text(), "sommerfeld = \"0.1\"\n");
    p.edit(
        EditRequest::ReplaceText {
            text: UNTITLED.into(),
        },
        None,
    )
    .unwrap();
    p.on_disk_change("x\n".into());
    assert!(p.view(None).external_change);
    p.resolve_external(ExternalChoice::Mine);
    assert!(!p.view(None).external_change);
}

#[test]
fn save_is_atomic_and_ignored_by_the_watcher() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("d.sfd");
    let mut p = Project::untitled();
    p.save(Some(&path)).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), UNTITLED);
    assert!(!p.view(None).dirty);
    // The watcher seeing our own write changes nothing.
    p.on_disk_change(UNTITLED.into());
    assert!(!p.history.can_undo());
}

#[test]
fn launcher_scripts_carry_the_marker() {
    let w = render(
        Path::new(r"C:\Users\x\AppData\Local\Programs\Sommerfeld\sommerfeld-cli.exe"),
        true,
    );
    assert!(w.contains(MARKER) && w.contains("has moved") && w.contains("\r\n"));
    assert!(w.contains(r#""C:\Users\x\AppData\Local\Programs\Sommerfeld\sommerfeld-cli.exe" %*"#));
    let u = render(Path::new("/opt/it's here/sommerfeld"), false);
    assert!(u.starts_with("#!/bin/sh\n") && u.contains(r#"cli='/opt/it'"'"'s here/sommerfeld'"#));
}

#[test]
fn launcher_never_overwrites_a_foreign_script() {
    let dir = tempfile::tempdir().unwrap();
    let p = launcher_path(dir.path(), "sommerfeld");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, "someone else's\n").unwrap();
    assert_eq!(
        install(dir.path(), "sommerfeld", Path::new("/x/sommerfeld")).unwrap(),
        None
    );
    std::fs::remove_file(&p).unwrap();
    assert_eq!(
        install(dir.path(), "sommerfeld", Path::new("/x/sommerfeld")).unwrap(),
        Some(p.clone())
    );
    // A moved app rewrites its own script.
    install(dir.path(), "sommerfeld", Path::new("/y/sommerfeld")).unwrap();
    assert!(
        std::fs::read_to_string(&p)
            .unwrap()
            .contains("/y/sommerfeld")
    );
}

#[test]
fn disk_changes_that_change_nothing_never_prompt() {
    let mut p = Project::untitled();
    p.edit(
        EditRequest::SetParam {
            name: "wire_r".into(),
            value: "2 mm".into(),
        },
        None,
    )
    .unwrap();
    let ours = p.history.text().to_string();
    // The same text on disk (saved elsewhere), or a file caught mid-write, is not a conflict.
    p.on_disk_change(ours);
    p.on_disk_change(String::new());
    assert!(!p.view(None).external_change);
}

#[test]
fn removing_a_field_restores_its_default() {
    let mut p = Project::untitled();
    p.edit(
        EditRequest::SetField {
            table: "wire".into(),
            id: "dipole".into(),
            key: "segments".into(),
            value: "15".into(),
        },
        None,
    )
    .unwrap();
    assert!(p.history.text().contains("segments = 15"));
    p.edit(
        EditRequest::RemoveField {
            table: "wire".into(),
            id: "dipole".into(),
            key: "segments".into(),
        },
        None,
    )
    .unwrap();
    assert_eq!(p.history.text(), UNTITLED);
}

#[test]
fn changes_on_both_sides_merge_when_they_do_not_overlap() {
    let mut p = Project::untitled();
    // Ours: a new radius (line 31). Theirs, on disk: a new name (line 5).
    p.edit(
        EditRequest::SetParam {
            name: "wire_r".into(),
            value: "2 mm".into(),
        },
        None,
    )
    .unwrap();
    let theirs = UNTITLED.replace("name      = \"Untitled\"", "name      = \"Theirs\"");
    p.on_disk_change(theirs.clone());
    let v = p.view(None);
    assert!(v.external_change && v.merge_available);
    p.resolve_external(ExternalChoice::Merge);
    let text = p.history.text();
    assert!(text.contains("\"Theirs\"") && text.contains("wire_r = \"2 mm\""));
    // Still unsaved, now relative to the file on disk.
    assert!(p.history.dirty());
    assert_eq!(p.history.saved(), theirs);
    assert!(p.history.undo());
}

#[test]
fn dragging_a_wire_end_edits_the_text_once() {
    let mut p = Project::untitled();
    // The dipole runs from -len/2 to len/2 along y: dragging an end changes `len`.
    let (choose, miss) = p
        .drag(
            &DragHandle::End {
                element: "dipole".into(),
                end: 1,
            },
            [0.0, 0.2, 0.0],
            None,
            None,
        )
        .unwrap();
    assert!(choose.is_empty() && miss == 0.0);
    assert!(
        p.history.text().contains("len    = \"400 mm\""),
        "{}",
        p.history.text()
    );
    assert!(p.history.undo());
    assert_eq!(p.history.text(), UNTITLED);
}

#[test]
fn startup_diagnostics_say_what_and_where() {
    let d = sommerfeld_app::fatal::diagnostics("WebView2 runtime not found");
    assert!(d.contains("could not start") && d.contains("WebView2 runtime not found"));
    assert!(d.contains(std::env::consts::OS));
}
