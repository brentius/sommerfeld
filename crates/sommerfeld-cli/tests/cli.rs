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
    assert_eq!(
        sommerfeld(&["check", "--goals", "no-such-file.sfd"])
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

// ------------------------------------------------------------------ M2: deck, solve, export

/// Whether nec2c is available; panics if it is required (CI) but missing.
fn have_nec2c() -> bool {
    match sommerfeld_nec2::locate_nec2c() {
        Ok(_) => true,
        Err(e) if std::env::var_os("SOMMERFELD_REQUIRE_NEC2C").is_some() => panic!("{e}"),
        Err(_) => {
            eprintln!("skipping: nec2c not built");
            false
        }
    }
}

/// A copy of a design in a fresh temp directory (so the cache lands there).
fn copy_design(name: &str) -> (tempfile::TempDir, PathBuf) {
    let text = std::fs::read_to_string(designs().join(name)).unwrap();
    write_temp(name, &text)
}

#[test]
fn deck_is_a_stock_nec2_deck() {
    let file = designs().join("dipole-14mhz.sfd");
    let out = sommerfeld(&["deck", file.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    let deck = String::from_utf8(out.stdout).unwrap();
    assert!(deck.contains("CM tag 1 = dipole\n"), "{deck}");
    assert!(deck.contains("\nGW 1 11 "), "{deck}");
    assert!(
        deck.contains("\nGN 2 0 0 0 1.30000000e1 5.00000000e-3\n"),
        "{deck}"
    );
    assert!(deck.contains("\nLD 5 0 1 11 5.80000000e7\n"), "{deck}");
    assert!(deck.contains("\nEX 0 0 6 0 1.00000000e0 0\n"), "{deck}");
    assert!(
        deck.contains("\nFR 0 15 0 0 1.40000000e1 2.50000000e-2\n"),
        "{deck}"
    );
    assert!(deck.ends_with("XQ\nEN\n"), "{deck}");
}

#[test]
fn solve_reports_ports_and_uses_the_cache() {
    if !have_nec2c() {
        return;
    }
    let (dir, path) = copy_design("ground-plane-915.sfd");
    let v = json(&sommerfeld(&["solve", "--json", path.to_str().unwrap()]));
    assert_eq!(v["schema"], "sommerfeld.solve/1");
    assert_eq!(v["ok"], true);
    assert_eq!(v["solved"], 27);
    assert_eq!(v["cached"], 0);
    let f = v["frequencies"].as_array().unwrap();
    assert_eq!(f.len(), 27);
    assert_eq!(f[0]["frequency"], 902e6);
    let port = &f[13]["ports"][0];
    assert_eq!(port["id"], "port1");
    assert_eq!(port["z0"], 50.0);
    // Z = V / I and SWR are consistent with each other.
    let z = (
        port["z"][0].as_f64().unwrap(),
        port["z"][1].as_f64().unwrap(),
    );
    let g =
        ((z.0 - 50.0).powi(2) + z.1.powi(2)).sqrt() / ((z.0 + 50.0).powi(2) + z.1.powi(2)).sqrt();
    assert!(((1.0 + g) / (1.0 - g) - port["swr"].as_f64().unwrap()).abs() < 1e-9);
    assert_eq!(f[0]["currents"].as_array().unwrap().len(), 30);
    assert_eq!(f[0]["far_field"].as_array().unwrap().len(), 37 * 72);
    assert!(
        v["provenance"]["engine"]["version"]
            .as_str()
            .unwrap()
            .contains("0003")
    );
    assert!(dir.path().join(".sommerfeld/cache/.gitignore").exists());

    // Again: everything comes from the cache, with identical numbers.
    let again = json(&sommerfeld(&["solve", "--json", path.to_str().unwrap()]));
    assert_eq!(again["cached"], 27);
    assert_eq!(again["frequencies"], v["frequencies"]);
}

#[test]
fn solve_refuses_a_design_with_errors() {
    let (_dir, path) = write_temp(
        "long.sfd",
        "sommerfeld = \"0.1\"\n[design]\nfrequency = \"300 MHz\"\nunits = \"mm\"\n\
         [[wire]]\nid = \"a\"\nfrom = [0, 0, 0]\nto = [0, 0, 500]\nradius = 1\nsegments = 1\n\
         [[source]]\nid = \"p\"\nwire = \"a\"\nat = \"start\"\n\
         [[analysis]]\nid = \"f\"\nkind = \"sweep\"\nfrom = \"300 MHz\"\nto = \"300 MHz\"\npoints = 1\n",
    );
    let out = sommerfeld(&["solve", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("segment-too-long"));
}

#[test]
fn export_writes_touchstone_and_csv() {
    if !have_nec2c() {
        return;
    }
    let (dir, path) = copy_design("dipole-14mhz.sfd");
    let s1p = dir.path().join("dipole.s1p");
    let csv = dir.path().join("dipole.csv");
    let out = sommerfeld(&[
        "export",
        path.to_str().unwrap(),
        "--touchstone",
        s1p.to_str().unwrap(),
        "--csv",
        csv.to_str().unwrap(),
    ]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let t = std::fs::read_to_string(&s1p).unwrap();
    let data: Vec<&str> = t.lines().filter(|l| !l.starts_with('!')).collect();
    assert_eq!(data[0], "# Hz S RI R 50");
    assert_eq!(data.len(), 1 + 15);
    // S11 from the Touchstone file equals gamma in the CSV.
    let c = std::fs::read_to_string(&csv).unwrap();
    let row: Vec<f64> = c
        .lines()
        .nth(1)
        .unwrap()
        .split(',')
        .map(|x| x.parse().unwrap())
        .collect();
    let s: Vec<f64> = data[1]
        .split_whitespace()
        .map(|x| x.parse().unwrap())
        .collect();
    assert!((s[0] - row[0]).abs() < 1e-3);
    assert!(
        (s[1] - row[3]).abs() < 1e-9 && (s[2] - row[4]).abs() < 1e-9,
        "{s:?} vs {row:?}"
    );
}

// ------------------------------------------------------------------ M3: goals, validation, import

#[test]
fn check_goals_passes_a_validation_case() {
    if !have_nec2c() {
        return;
    }
    let text =
        std::fs::read_to_string(designs().join("../../validation/dipole-half-wave.sfd")).unwrap();
    let (_dir, path) = write_temp("dipole.sfd", &text);
    let v = json(&sommerfeld(&[
        "check",
        "--goals",
        "--json",
        path.to_str().unwrap(),
    ]));
    assert_eq!(v["ok"], true, "{v:#}");
    let ver = &v["verification"][0];
    assert_eq!(ver["goals"].as_array().unwrap().len(), 4);
    assert!(
        ver["goals"]
            .as_array()
            .unwrap()
            .iter()
            .all(|g| g["passed"] == true)
    );
    assert_eq!(ver["energy_balance"]["passed"], true);
    assert_eq!(ver["average_gain"]["passed"], true);
    assert_eq!(ver["convergence"]["Ok"]["converged"], true);
}

#[test]
fn check_goals_fails_on_a_missed_goal() {
    if !have_nec2c() {
        return;
    }
    let text = std::fs::read_to_string(designs().join("ground-plane-915.sfd")).unwrap();
    let (_dir, path) = write_temp("gp.sfd", &text);
    let out = sommerfeld(&["check", "--goals", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("error[goal-failed]"), "{text}");
    // The spec example also fails the energy balance (five wires at the feed).
    assert!(text.contains("error[energy-balance]"), "{text}");
}

#[test]
fn convert_imports_a_symbolic_deck() {
    let deck = designs().join("../corpus/sy-yagi.nec");
    let (dir, _) = write_temp("x", "");
    let out_path = dir.path().join("yagi.sfd");
    let out = sommerfeld(&[
        "convert",
        deck.to_str().unwrap(),
        "-o",
        out_path.to_str().unwrap(),
    ]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let sfd = std::fs::read_to_string(&out_path).unwrap();
    assert!(sfd.contains("units = \"mm\""), "{sfd}");
    assert!(sfd.contains("refl = \"3000.0\""), "{sfd}");
    assert!(sfd.contains("from = [0.0, \"-refl/2.0\", 0.0]"), "{sfd}");
    // The converted design checks cleanly.
    assert_eq!(
        sommerfeld(&["check", out_path.to_str().unwrap()])
            .status
            .code(),
        Some(0)
    );
    let bad = write_temp("bad.nec", "CM x\nCE\nSP 0 0 0 0 0 0 0 1\nEN\n");
    assert_eq!(
        sommerfeld(&["convert", bad.1.to_str().unwrap()])
            .status
            .code(),
        Some(1)
    );
}

#[test]
fn validate_runs_a_case() {
    if !have_nec2c() {
        return;
    }
    let dir = designs().join("../../validation");
    let out = sommerfeld(&[
        "validate",
        "--dir",
        dir.to_str().unwrap(),
        "--case",
        "loop-small",
        "--json",
    ]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let v = json(&out);
    assert_eq!(v["schema"], "sommerfeld.validate/1");
    assert_eq!(v["passed"], 1);
}
