// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! End-to-end tests of `sommerfeld check`, `resolve` and `mesh`: exit codes
//! and the JSON output contract.

use std::path::PathBuf;
use std::process::{Command, Output};

use serde_json::Value;

fn designs() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/designs")
}

fn sommerfeld(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sommerfeld"))
        .args(args)
        .output()
        .expect("run sommerfeld")
}

fn json(out: &Output) -> Value {
    serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("not JSON ({e}): {}", String::from_utf8_lossy(&out.stdout)))
}

fn write_temp(name: &str, text: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, text).unwrap();
    (dir, path)
}

#[test]
fn check_passes_on_the_spec_example() {
    let file = designs().join("ground-plane-915.sfd");
    let out = sommerfeld(&["check", file.to_str().unwrap()]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("check passed"));

    let v = json(&sommerfeld(&["check", "--json", file.to_str().unwrap()]));
    assert_eq!(v["schema"], "sommerfeld.check/1");
    assert_eq!(v["ok"], true);
    assert_eq!(v["summary"]["errors"], 0);
}

#[test]
fn errors_exit_1_with_located_diagnostics() {
    let (_dir, path) = write_temp(
        "bad.sfd",
        "sommerfeld = \"0.1\"\n[design]\nfrequency = \"300 MHz\"\n[params]\nh = \"1 mm + 1 MHz\"\n",
    );
    let out = sommerfeld(&["check", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("error[dimension-mismatch]"), "{text}");
    assert!(text.contains("bad.sfd:5:6"), "{text}");

    let v = json(&sommerfeld(&["check", "--json", path.to_str().unwrap()]));
    assert_eq!(v["ok"], false);
    let d = &v["diagnostics"][0];
    assert_eq!(d["severity"], "error");
    assert_eq!(d["code"], "dimension-mismatch");
    assert_eq!(d["span"]["line"], 5);
    assert_eq!(d["span"]["column"], 6);
    assert_eq!(d["docs"], "docs/user/checks.md#dimension-mismatch");
    assert!(d["why"].as_str().unwrap().contains("dimensions"));
}

#[test]
fn model_check_errors_exit_1() {
    let (_dir, path) = write_temp(
        "long.sfd",
        "sommerfeld = \"0.1\"\n[design]\nfrequency = \"300 MHz\"\nunits = \"mm\"\n\
         [[wire]]\nid = \"a\"\nfrom = [0, 0, 0]\nto = [0, 0, 500]\nradius = 1\nsegments = 1\n",
    );
    let v = json(&sommerfeld(&["check", "--json", path.to_str().unwrap()]));
    assert_eq!(v["diagnostics"][0]["code"], "segment-too-long");
    let out = sommerfeld(&["check", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    // `resolve` doesn't run the model checks, so the same file resolves fine.
    assert_eq!(
        sommerfeld(&["resolve", path.to_str().unwrap()])
            .status
            .code(),
        Some(0)
    );
}

#[test]
fn usage_and_io_errors_exit_2() {
    assert_eq!(
        sommerfeld(&["check", "no-such-file.sfd"]).status.code(),
        Some(2)
    );
    assert_eq!(sommerfeld(&["frobnicate"]).status.code(), Some(2));
    let file = designs().join("ground-plane-915.sfd");
    assert_eq!(
        sommerfeld(&["check", "--goals", file.to_str().unwrap()])
            .status
            .code(),
        Some(2)
    );
}

#[test]
fn resolve_json_is_in_si_units() {
    let file = designs().join("ground-plane-915.sfd");
    let v = json(&sommerfeld(&["resolve", "--json", file.to_str().unwrap()]));
    assert_eq!(v["schema"], "sommerfeld.resolve/1");
    let m = &v["model"];
    assert_eq!(m["design"]["frequency"], 915e6);
    let elements = m["elements"].as_array().unwrap();
    assert_eq!(elements.len(), 5);
    assert_eq!(elements[0]["id"], "radiator");
    assert_eq!(elements[0]["path"]["shape"], "line");
    let tip = elements[0]["path"]["end"][2].as_f64().unwrap();
    assert!((tip - 0.25 * 299_792_458.0 / 915e6).abs() < 1e-12);
    assert_eq!(elements[0]["radius"], 1e-3);
    assert_eq!(elements[2]["copy_of"], "radial");
}

#[test]
fn mesh_json_lists_segments() {
    let file = designs().join("dipole-14mhz.sfd");
    let v = json(&sommerfeld(&["mesh", "--json", file.to_str().unwrap()]));
    assert_eq!(v["schema"], "sommerfeld.mesh/1");
    let mesh = &v["mesh"];
    assert_eq!(mesh["segments"].as_array().unwrap().len(), 11);
    assert_eq!(mesh["placements"][0]["first_segment"], 5);
    let text = String::from_utf8(sommerfeld(&["mesh", file.to_str().unwrap()]).stdout).unwrap();
    assert!(
        text.contains("source feed  on dipole segment 6 of 11"),
        "{text}"
    );
}
