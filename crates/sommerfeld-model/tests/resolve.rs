// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Resolver tests: the spec's worked example and one test per class of error.

use sommerfeld_model::geom::{Path, dist};
use sommerfeld_model::model::{GroundKind, GroundModel, Placement};
use sommerfeld_model::units::C0;
use sommerfeld_model::{Diagnostic, Severity, resolve};

fn design(name: &str) -> String {
    let path = format!("{}/../../tests/designs/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// A minimal valid file with `body` appended.
fn with(body: &str) -> String {
    format!("sommerfeld = \"0.1\"\n[design]\nfrequency = \"300 MHz\"\nunits = \"mm\"\n{body}")
}

fn errors(src: &str) -> Vec<Diagnostic> {
    resolve(src)
        .diagnostics
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .collect()
}

/// The single error code reported for `src`, and the source text it points at.
fn one_error(src: &str) -> (&'static str, String) {
    let errs = errors(src);
    assert_eq!(errs.len(), 1, "expected one error, got {errs:#?}");
    let s = errs[0].span.expect("span");
    (errs[0].code, src[s.start..s.end].to_string())
}

fn ends(p: &Path) -> [[f64; 3]; 2] {
    p.ends()
}

#[test]
fn spec_worked_example_resolves() {
    let r = resolve(&design("ground-plane-915.sfd"));
    assert!(r.diagnostics.is_empty(), "{:#?}", r.diagnostics);
    let m = r.model.expect("model");
    let lambda = C0 / 915e6;
    assert!((m.design.lambda - lambda).abs() < 1e-15);
    assert_eq!(m.design.units, "mm");

    // Radiator: from the origin to (0, 0, 0.25 lambda) = 81.91 mm.
    let (_, rad) = m.element("radiator").unwrap();
    assert!((rad.path.length() - 0.25 * lambda).abs() < 1e-12);
    assert!((rad.radius - 1e-3).abs() < 1e-15);
    assert_eq!(rad.material.conductivity, Some(5.8e7));

    // Four radials: the original plus three copies, 90 degrees apart, all
    // starting at the feed and drooping 45 degrees.
    let radials: Vec<_> = m.elements.iter().filter(|e| e.base() == "radial").collect();
    let ids: Vec<&str> = radials.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["radial", "radial#2", "radial#3", "radial#4"]);
    let r_len = 0.26 * lambda;
    let c = r_len * std::f64::consts::FRAC_1_SQRT_2;
    let expected = [[c, 0.0, -c], [0.0, c, -c], [-c, 0.0, -c], [0.0, -c, -c]];
    for (e, want) in radials.iter().zip(expected) {
        let [a, b] = ends(&e.path);
        assert!(dist(a, [0.0; 3]) < 1e-15, "{} starts at {a:?}", e.id);
        assert!(
            dist(b, want) < 1e-12,
            "{} ends at {b:?}, want {want:?}",
            e.id
        );
    }
    assert_eq!(radials[1].copy_of.as_deref(), Some("radial"));

    let p = &m.params.iter().find(|p| p.name == "h").unwrap();
    assert!(p.vary);
    assert_eq!(p.dimension, "length");
    assert_eq!(m.sources[0].at, Placement::Start);
    assert_eq!(m.sources[0].z0, 50.0);
    assert_eq!(m.ground.kind, GroundKind::FreeSpace);
    assert_eq!(m.analyses[0].sweep.as_ref().unwrap().points, 27);
    assert!((m.f_max() - 928e6).abs() < 1e-6);
    assert_eq!(m.goals[0].metric, "swr");
}

#[test]
fn dipole_over_preset_ground() {
    let r = resolve(&design("dipole-14mhz.sfd"));
    assert!(r.diagnostics.is_empty(), "{:#?}", r.diagnostics);
    let m = r.model.unwrap();
    assert_eq!(m.ground.kind, GroundKind::Real);
    assert_eq!(m.ground.model, Some(GroundModel::Sommerfeld));
    assert_eq!((m.ground.eps_r, m.ground.sigma), (Some(13.0), Some(0.005)));
    let (_, d) = m.element("dipole").unwrap();
    assert!((d.path.length() - 0.48 * C0 / 14.2e6).abs() < 1e-9);
    // Bare numbers are in the default unit (metres here).
    assert!((ends(&d.path)[0][2] - 10.0).abs() < 1e-12);
}

#[test]
fn bare_numbers_use_the_default_length_unit() {
    let m = resolve(&with("[points]\np = [1, 2, 3]\n")).model.unwrap();
    assert_eq!(m.points[0].position, [1e-3, 2e-3, 3e-3]);
}

#[test]
fn syntax_errors_point_into_the_file() {
    let src = "sommerfeld = \"0.1\"\n[design\n";
    let (code, _) = one_error(src);
    assert_eq!(code, "toml-syntax");
}

#[test]
fn version_rules() {
    let src = "sommerfeld = \"1.0\"\n[design]\nfrequency = \"1 MHz\"\n";
    assert_eq!(one_error(src).0, "format-version");
    let newer = resolve("sommerfeld = \"0.2\"\n[design]\nfrequency = \"1 MHz\"\n");
    assert!(newer.model.is_some());
    assert_eq!(newer.diagnostics[0].severity, Severity::Warning);
    assert_eq!(
        one_error("[design]\nfrequency = \"1 MHz\"\n").0,
        "format-version"
    );
}

#[test]
fn non_ascii_is_rejected_with_a_suggestion() {
    let src = with("[params]\nh = \"0.25*λ\"\n");
    let errs = errors(&src);
    assert_eq!(errs[0].code, "non-ascii");
    assert_eq!(errs[0].help.as_deref(), Some("did you mean 'lambda'?"));
}

#[test]
fn unknown_keys_get_suggestions() {
    let src = with(
        "[[wire]]\nid = \"a\"\nfrom = [0,0,0]\nto = [0,0,1]\nraduis = \"1 mm\"\nradius = \"1 mm\"\n",
    );
    let errs = errors(&src);
    assert_eq!(errs.len(), 1, "{errs:#?}");
    assert_eq!(errs[0].code, "unknown-key");
    assert_eq!(errs[0].help.as_deref(), Some("did you mean 'radius'?"));
    let (code, text) = one_error(&with("[desing]\n"));
    assert_eq!((code, text.as_str()), ("unknown-key", "desing"));
}

#[test]
fn dimension_errors_point_at_the_subexpression() {
    let src = with("[params]\nh = \"0.25*lambda + 3 MHz\"\n");
    let (code, text) = one_error(&src);
    assert_eq!(code, "dimension-mismatch");
    assert_eq!(text, "0.25*lambda + 3 MHz");
    let src = with("[[wire]]\nid = \"a\"\nfrom = [0,0,0]\nto = [0,0,1]\nradius = \"1 MHz\"\n");
    assert_eq!(one_error(&src).0, "dimension-mismatch");
    // Angles need units.
    let src = with("[[transform]]\nkind = \"rotate\"\nwires = []\nangle = 45\n");
    let errs = errors(&src);
    assert_eq!(errs[0].code, "dimension-mismatch");
    assert!(errs[0].help.as_deref().unwrap().contains("45 deg"));
}

#[test]
fn cycles_are_reported_once_with_the_whole_loop() {
    let src = with("[params]\na = \"b + 1 mm\"\nb = \"e\"\ne = \"a\"\nd = \"a * 2\"\n");
    let errs = errors(&src);
    assert_eq!(errs.len(), 1, "{errs:#?}");
    assert_eq!(errs[0].code, "dependency-cycle");
    assert!(
        errs[0].message.contains("a -> b -> e -> a"),
        "{}",
        errs[0].message
    );
}

#[test]
fn points_and_params_resolve_in_dependency_order() {
    // `top` is defined before the parameter it uses, which uses another point.
    let src = with(
        "[points]\ntop = [0, 0, \"2*hh\"]\nbase = [0, 0, 5]\n[params]\nhh = \"@base.z + 1 mm\"\n",
    );
    let m = resolve(&src).model.unwrap();
    let top = m.points.iter().find(|p| p.name == "top").unwrap();
    assert!((top.position[2] - 12e-3).abs() < 1e-15);
}

#[test]
fn failed_values_do_not_cascade() {
    let src = with("[params]\na = \"nope * 2\"\nb = \"a + 1 mm\"\n[points]\np = [0, 0, \"b\"]\n");
    let errs = errors(&src);
    assert_eq!(errs.len(), 1, "{errs:#?}");
    assert_eq!(errs[0].code, "unknown-name");
}

#[test]
fn references_are_checked() {
    let src = with("[[wire]]\nid = \"a\"\nfrom = \"@nowhere\"\nto = [0,0,1]\nradius = 1\n");
    assert_eq!(
        one_error(&src),
        ("unknown-reference", "\"@nowhere\"".into())
    );
    let src = with(
        "[[wire]]\nid = \"a\"\nfrom = [0,0,0]\nto = [0,0,1]\nradius = 1\n[[source]]\nid = \"p\"\nwire = \"b\"\nat = \"center\"\n",
    );
    assert_eq!(one_error(&src).0, "unknown-reference");
}

#[test]
fn duplicate_and_invalid_ids() {
    let w = "[[wire]]\nid = \"a\"\nfrom = [0,0,0]\nto = [0,0,1]\nradius = 1\n";
    assert_eq!(one_error(&with(&format!("{w}{w}"))).0, "duplicate-id");
    assert_eq!(one_error(&with("[params]\nmm = 1\n")).0, "invalid-id");
    assert_eq!(one_error(&with("[params]\n\"2x\" = 1\n")).0, "invalid-id");
}

#[test]
fn transforms_copy_with_fresh_ids() {
    let src = with(
        "[[wire]]\nid = \"el\"\nfrom = [0,-10,0]\nto = [0,10,0]\nradius = 1\n\
         [[transform]]\nkind = \"linear_copy\"\nwires = [\"el\"]\noffset = [20, 0, 0]\ncount = 3\n\
         [[transform]]\nkind = \"mirror\"\nwires = [\"el\"]\nplane = \"yz\"\ncopy = true\n",
    );
    let m = resolve(&src).model.unwrap();
    let ids: Vec<&str> = m.elements.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["el", "el#2", "el#3", "el#4", "el#5", "el#6"]);
    // el#3 is the second linear copy at x = 40 mm; el#6 is its mirror at x = -40 mm.
    assert!((m.elements[2].path.ends()[0][0] - 0.040).abs() < 1e-15);
    assert!((m.elements[5].path.ends()[0][0] + 0.040).abs() < 1e-15);
}

#[test]
fn reserved_features_are_parsed() {
    let src = with(
        "[[wire]]\nid = \"a\"\nfrom = [0,0,0]\nto = [0,0,1]\nradius = 1\ninsulation = { thickness = \"0.5 mm\", eps_r = 3 }\n\
         [[surface]]\nid = \"patch\"\n",
    );
    let r = resolve(&src);
    assert!(r.diagnostics.is_empty(), "{:#?}", r.diagnostics);
    let m = r.model.unwrap();
    let feats: Vec<&str> = m.reserved.iter().map(|f| f.feature.as_str()).collect();
    assert_eq!(feats, ["surface", "insulation"]);
}

#[test]
fn arcs_and_helices() {
    let src = with(
        "[[arc]]\nid = \"loop\"\ncenter = [0, 0, 100]\nradius_arc = 50\nangles = [\"0 deg\", \"360 deg\"]\nradius = 1\n\
         [[helix]]\nid = \"coil\"\nturns = 5\npitch = 10\nradius_start = 20\nradius = 0.5\nsense = \"left\"\n",
    );
    let r = resolve(&src);
    assert!(r.diagnostics.is_empty(), "{:#?}", r.diagnostics);
    let m = r.model.unwrap();
    let (_, arc) = m.element("loop").unwrap();
    assert!((arc.path.length() - std::f64::consts::TAU * 0.05).abs() < 1e-12);
    let (_, coil) = m.element("coil").unwrap();
    let [a, b] = coil.path.ends();
    assert!(dist(a, [0.02, 0.0, 0.0]) < 1e-15);
    assert!(dist(b, [0.02, 0.0, 0.05]) < 1e-12);
    // Left-handed: a quarter turn on, the wire is at -y.
    assert!(coil.path.point(0.05)[1] < 0.0);
}

#[test]
fn loads_and_tlines() {
    let src = with(
        "[[wire]]\nid = \"a\"\nfrom = [0,0,0]\nto = [0,0,500]\nradius = 1\n\
         [[source]]\nid = \"p\"\nwire = \"a\"\nat = 0.5\n\
         [[load]]\nid = \"trap\"\nwire = \"a\"\nat = \"400 mm\"\nkind = \"parallel_rlc\"\nl = \"1 uH\"\nc = \"10 pF\"\n\
         [[tline]]\nid = \"stub\"\nfrom = \"p\"\nto = { wire = \"a\", at = \"end\" }\nz0 = \"75 ohm\"\nlength = 100\nvelocity_factor = 0.66\n",
    );
    let r = resolve(&src);
    assert!(r.diagnostics.is_empty(), "{:#?}", r.diagnostics);
    let m = r.model.unwrap();
    assert_eq!(m.sources[0].at, Placement::Fraction(0.5));
    assert_eq!(m.loads[0].at, Placement::Distance(0.4));
    assert!((m.tlines[0].length - 0.1).abs() < 1e-15);
}

#[test]
fn param_out_of_range_is_a_warning() {
    let r = resolve(&with(
        "[params]\nx = { value = \"5 mm\", min = \"1 mm\", max = \"4 mm\" }\n",
    ));
    assert!(r.model.is_some());
    assert_eq!(r.diagnostics[0].code, "param-out-of-range");
}

#[test]
fn every_diagnostic_is_documented() {
    let docs = std::fs::read_to_string(format!(
        "{}/../../docs/user/checks.md",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("docs/user/checks.md");
    for (code, _) in sommerfeld_model::diag::CODES {
        assert!(
            docs.contains(&format!("### `{code}`")),
            "{code} is missing from docs/user/checks.md"
        );
    }
}
