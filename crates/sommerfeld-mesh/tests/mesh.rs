// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Meshing and model-check tests: the example designs, then one or more
//! designs that trigger each check.

use sommerfeld_engine::Capabilities;
use sommerfeld_mesh::{End, Mesh, check, mesh};
use sommerfeld_model::geom::dist;
use sommerfeld_model::{Diagnostic, Model, Severity, resolve};

const NEC2: Capabilities = Capabilities {
    name: "NEC-2",
    surfaces: false,
    dielectrics: false,
    insulated_wires: false,
    buried_wires: false,
    lossy_tlines: false,
};

fn run(src: &str) -> (Model, Mesh, Vec<Diagnostic>) {
    let r = resolve(src);
    let model = r
        .model
        .unwrap_or_else(|| panic!("resolve failed: {:#?}", r.diagnostics));
    let (m, mut diags) = mesh(&model);
    diags.extend(r.diagnostics);
    diags.extend(check(&model, &m, &NEC2));
    (model, m, diags)
}

fn design(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/../../tests/designs/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// A design at 300 MHz (wavelength about 1 m), lengths in mm.
fn with(body: &str) -> String {
    format!("sommerfeld = \"0.1\"\n[design]\nfrequency = \"300 MHz\"\nunits = \"mm\"\n{body}")
}

fn wire(id: &str, from: [f64; 3], to: [f64; 3], radius: f64, extra: &str) -> String {
    format!(
        "[[wire]]\nid = \"{id}\"\nfrom = [{}, {}, {}]\nto = [{}, {}, {}]\nradius = {radius}\n{extra}\n",
        from[0], from[1], from[2], to[0], to[1], to[2]
    )
}

fn codes(diags: &[Diagnostic]) -> Vec<(Severity, &'static str)> {
    diags.iter().map(|d| (d.severity, d.code)).collect()
}

fn has(diags: &[Diagnostic], sev: Severity, code: &str) -> bool {
    diags.iter().any(|d| d.severity == sev && d.code == code)
}

#[test]
fn spec_example_meshes_cleanly() {
    let (model, m, diags) = run(&design("ground-plane-915.sfd"));
    assert!(diags.is_empty(), "{diags:#?}");
    // lambda at 928 MHz is 323.05 mm, so standard density targets 16.15 mm:
    // the 81.9 mm radiator and the 85.2 mm radials get 6 segments each.
    for e in &m.elements {
        assert_eq!(e.segment_count, 6, "{}", e.id);
    }
    assert_eq!(m.segments.len(), 30);
    assert_eq!(m.junctions.len(), 1);
    let j = &m.junctions[0];
    assert_eq!(j.ends.len(), 5);
    assert!(j.ends.iter().all(|(_, end)| *end == End::Start));
    // Every element starts at exactly the same point.
    let starts: Vec<_> = m
        .elements
        .iter()
        .map(|e| m.segments[e.first_segment].start)
        .collect();
    assert!(starts.iter().all(|s| s == &starts[0]));
    // The port is the radiator's first segment.
    assert_eq!(m.placements[0].first_segment, 0);
    assert!((m.f_max - 928e6).abs() < 1e-3 && model.f_max() == m.f_max);
}

#[test]
fn centre_fed_dipole_gets_an_odd_count() {
    let (_, m, diags) = run(&design("dipole-14mhz.sfd"));
    assert!(diags.is_empty(), "{diags:#?}");
    // 0.48 lambda at 14.2 MHz is 10.13 m; at 14.35 MHz and lambda/20 that is
    // 9.7 segments -> 10 -> 11 for the centre source.
    assert_eq!(m.elements[0].segment_count, 11);
    assert_eq!(m.placements[0].first_segment, 5);
}

#[test]
fn segments_join_exactly_and_record_provenance() {
    let (_, m, _) = run(&with(&format!(
        "{}{}",
        wire("a", [0.0, 0.0, 0.0], [0.0, 0.0, 250.0], 1.0, ""),
        // Within the 1e-6 wavelength tolerance (1 um at 300 MHz) of a's end.
        wire("b", [0.0, 0.0, 250.0005], [250.0, 0.0, 250.0], 1.0, "")
    )));
    let a_end = m.segments[m.elements[0].first_segment + m.elements[0].segment_count - 1].end;
    let b_start = m.segments[m.elements[1].first_segment].start;
    assert_eq!(a_end, b_start);
    assert_eq!(m.junctions.len(), 1);
    assert!(
        m.segments
            .iter()
            .take(m.elements[0].segment_count)
            .all(|s| s.element == 0)
    );
}

#[test]
fn zero_length() {
    let (_, m, diags) = run(&with(&wire("a", [0.0; 3], [0.0; 3], 1.0, "")));
    assert_eq!(codes(&diags), [(Severity::Error, "zero-length")]);
    assert!(m.elements.is_empty());
}

#[test]
fn segment_length_limits() {
    // 500 mm in one segment is 0.5 wavelength.
    let (_, _, diags) = run(&with(&wire(
        "a",
        [0.0; 3],
        [0.0, 0.0, 500.0],
        1.0,
        "segments = 1",
    )));
    assert!(
        has(&diags, Severity::Error, "segment-too-long"),
        "{diags:#?}"
    );
    // 70 mm segments: between 0.05 and 0.1 wavelength.
    let (_, _, diags) = run(&with(&wire(
        "a",
        [0.0; 3],
        [0.0, 0.0, 70.0],
        1.0,
        "segments = 1",
    )));
    assert!(
        has(&diags, Severity::Warning, "segment-too-long"),
        "{diags:#?}"
    );
    // 0.5 mm segments: below 0.001 wavelength.
    let (_, _, diags) = run(&with(&wire(
        "a",
        [0.0; 3],
        [0.0, 0.0, 5.0],
        0.01,
        "segments = 10",
    )));
    assert!(
        has(&diags, Severity::Warning, "segment-too-short"),
        "{diags:#?}"
    );
}

#[test]
fn thin_wire_limits() {
    // 50 mm segments with a 30 mm radius: ratio 1.7 -> error.
    let (_, _, diags) = run(&with(&wire("a", [0.0; 3], [0.0, 0.0, 500.0], 30.0, "")));
    assert!(has(&diags, Severity::Error, "thin-wire"), "{diags:#?}");
    // A 10 mm radius: ratio 5 -> warning.
    let (_, _, diags) = run(&with(&wire("a", [0.0; 3], [0.0, 0.0, 500.0], 10.0, "")));
    assert!(has(&diags, Severity::Warning, "thin-wire"), "{diags:#?}");
}

#[test]
fn junction_steps_are_fixed_automatically_or_reported() {
    // A 5 mm stub joined to a 500 mm wire: the long wire's 50 mm segments
    // would be 10x the stub's, so it is refined to 5 x 5 mm = 25 mm segments.
    let stub = wire("stub", [0.0, 0.0, 500.0], [5.0, 0.0, 500.0], 0.1, "");
    let (_, m, diags) = run(&with(&format!(
        "{}{stub}",
        wire("long", [0.0; 3], [0.0, 0.0, 500.0], 0.1, "")
    )));
    assert_eq!(m.elements[0].segment_count, 20);
    assert!(
        !has(&diags, Severity::Warning, "junction-step"),
        "{diags:#?}"
    );
    // With a fixed count it can't be fixed, so it is reported.
    let (_, _, diags) = run(&with(&format!(
        "{}{stub}",
        wire("long", [0.0; 3], [0.0, 0.0, 500.0], 0.1, "segments = 10")
    )));
    assert!(
        has(&diags, Severity::Warning, "junction-step"),
        "{diags:#?}"
    );
}

#[test]
fn junction_radius() {
    let w = |r: f64| wire("b", [0.0, 0.0, 250.0], [0.0, 0.0, 500.0], r, "");
    let base = wire("a", [0.0; 3], [0.0, 0.0, 250.0], 1.0, "");
    let (_, _, diags) = run(&with(&format!("{base}{}", w(2.0))));
    assert!(has(&diags, Severity::Info, "junction-radius"), "{diags:#?}");
    let (_, _, diags) = run(&with(&format!("{base}{}", w(0.05))));
    assert!(
        has(&diags, Severity::Warning, "junction-radius"),
        "{diags:#?}"
    );
}

#[test]
fn near_miss() {
    let src = with(&format!(
        "{}{}",
        wire("a", [0.0; 3], [0.0, 0.0, 250.0], 1.0, ""),
        wire("b", [0.0, 0.0, 251.0], [0.0, 0.0, 500.0], 1.0, "")
    ));
    let (_, m, diags) = run(&src);
    assert!(m.junctions.is_empty());
    assert!(has(&diags, Severity::Warning, "near-miss"), "{diags:#?}");
}

#[test]
fn crossings_and_t_junctions() {
    let (_, _, diags) = run(&with(&format!(
        "{}{}",
        wire("a", [-250.0, 0.0, 0.0], [250.0, 0.0, 0.0], 1.0, ""),
        wire("b", [0.0, -250.0, 0.0], [0.0, 250.0, 0.0], 1.0, "")
    )));
    let d: Vec<_> = diags
        .iter()
        .filter(|d| d.code == "intersecting-wires")
        .collect();
    assert_eq!(d.len(), 1, "{diags:#?}");
    assert!(d[0].message.contains("cross"), "{}", d[0].message);

    let (_, _, diags) = run(&with(&format!(
        "{}{}",
        wire("a", [-250.0, 0.0, 0.0], [250.0, 0.0, 0.0], 1.0, ""),
        wire("b", [10.0, 0.0, 0.0], [10.0, 250.0, 0.0], 1.0, "")
    )));
    let d: Vec<_> = diags
        .iter()
        .filter(|d| d.code == "intersecting-wires")
        .collect();
    assert_eq!(d.len(), 1, "{diags:#?}");
    assert!(d[0].message.contains("ends on"), "{}", d[0].message);
}

#[test]
fn overlapping_wires() {
    let (_, _, diags) = run(&with(&format!(
        "{}{}",
        wire("a", [0.0; 3], [0.0, 0.0, 300.0], 1.0, ""),
        wire("b", [0.0, 0.0, 100.0], [0.0, 0.0, 400.0], 1.0, "")
    )));
    assert!(
        has(&diags, Severity::Error, "overlapping-wires"),
        "{diags:#?}"
    );
}

#[test]
fn close_parallel_wires() {
    let (_, _, diags) = run(&with(&format!(
        "{}{}",
        wire("a", [0.0; 3], [0.0, 0.0, 300.0], 1.0, ""),
        wire("b", [3.0, 0.0, 0.0], [3.0, 0.0, 300.0], 1.0, "")
    )));
    assert!(
        has(&diags, Severity::Warning, "close-parallel"),
        "{diags:#?}"
    );
    // Not lined up: 20 mm apart, segment lengths 30 mm and 22 mm.
    let (_, _, diags) = run(&with(&format!(
        "{}{}",
        wire("a", [0.0; 3], [0.0, 0.0, 300.0], 1.0, "segments = 10"),
        wire(
            "b",
            [20.0, 0.0, 0.0],
            [20.0, 0.0, 220.0],
            1.0,
            "segments = 10"
        )
    )));
    assert!(
        has(&diags, Severity::Warning, "close-parallel"),
        "{diags:#?}"
    );
}

#[test]
fn parallel_wires_are_lined_up() {
    // A folded-dipole-like pair, 50 mm apart: the fed one needs an odd count,
    // and both must match.
    let src = with(&format!(
        "{}{}[[source]]\nid = \"p\"\nwire = \"a\"\nat = \"center\"\n",
        wire("a", [0.0, -240.0, 0.0], [0.0, 240.0, 0.0], 1.0, ""),
        wire("b", [0.0, -240.0, 50.0], [0.0, 240.0, 50.0], 1.0, "")
    ));
    let (_, m, diags) = run(&src);
    assert_eq!(m.elements[0].segment_count, m.elements[1].segment_count);
    assert_eq!(m.elements[0].segment_count % 2, 1);
    assert!(
        !has(&diags, Severity::Warning, "close-parallel"),
        "{diags:#?}"
    );
}

#[test]
fn ground_checks() {
    let w = wire("a", [0.0, -240.0, 50.0], [0.0, 240.0, 50.0], 1.0, "");
    // 50 mm is 0.05 wavelength: fine for Sommerfeld, too low for reflection ground.
    let (_, _, diags) = run(&with(&format!("{w}[ground]\npreset = \"average\"\n")));
    assert!(!has(&diags, Severity::Warning, "near-ground"), "{diags:#?}");
    let (_, _, diags) = run(&with(&format!(
        "{w}[ground]\npreset = \"average\"\nmodel = \"reflection\"\n"
    )));
    assert!(has(&diags, Severity::Warning, "near-ground"), "{diags:#?}");

    let buried = wire("a", [0.0, 0.0, -10.0], [0.0, 0.0, 240.0], 1.0, "");
    let (_, _, diags) = run(&with(&format!("{buried}[ground]\nkind = \"perfect\"\n")));
    assert!(has(&diags, Severity::Error, "below-ground"), "{diags:#?}");
    let (_, _, diags) = run(&with(&format!("{buried}[ground]\npreset = \"poor\"\n")));
    assert!(
        has(&diags, Severity::Error, "unsupported-feature"),
        "{diags:#?}"
    );
    // Free space doesn't care about z < 0.
    let (_, _, diags) = run(&with(&buried));
    assert!(diags.is_empty(), "{diags:#?}");
}

#[test]
fn reserved_features_are_unsupported_by_nec2() {
    let src = with(&format!(
        "{}[[surface]]\nid = \"plate\"\n",
        wire(
            "a",
            [0.0; 3],
            [0.0, 0.0, 240.0],
            1.0,
            "insulation = { thickness = \"1 mm\", eps_r = 2.3 }"
        )
    ));
    let (_, _, diags) = run(&src);
    let n = diags
        .iter()
        .filter(|d| d.code == "unsupported-feature")
        .count();
    assert_eq!(n, 2, "{diags:#?}");
}

#[test]
fn source_placement() {
    let src = with(&format!(
        "{}[[source]]\nid = \"p\"\nwire = \"a\"\nat = \"center\"\n",
        wire(
            "a",
            [0.0, -240.0, 0.0],
            [0.0, 240.0, 0.0],
            1.0,
            "segments = 10"
        )
    ));
    let (_, _, diags) = run(&src);
    assert!(
        has(&diags, Severity::Warning, "source-placement"),
        "{diags:#?}"
    );
    // A source next to a much longer segment.
    let src = with(&format!(
        "{}{}[[source]]\nid = \"p\"\nwire = \"a\"\nat = \"end\"\n",
        wire("a", [0.0; 3], [0.0, 0.0, 100.0], 1.0, "segments = 10"),
        wire(
            "b",
            [0.0, 0.0, 100.0],
            [0.0, 0.0, 400.0],
            1.0,
            "segments = 10"
        )
    ));
    let (_, _, diags) = run(&src);
    assert!(
        has(&diags, Severity::Warning, "source-placement"),
        "{diags:#?}"
    );
}

#[test]
fn bad_placement() {
    let src = with(&format!(
        "{}[[source]]\nid = \"p\"\nwire = \"a\"\nat = \"500 mm\"\n",
        wire("a", [0.0; 3], [0.0, 0.0, 300.0], 1.0, "")
    ));
    let (_, _, diags) = run(&src);
    assert_eq!(codes(&diags), [(Severity::Error, "bad-placement")]);
}

#[test]
fn closed_loops_and_helices_mesh_into_chords() {
    let src = with(
        "[[arc]]\nid = \"loop\"\ncenter = [0, 0, 300]\nradius_arc = 159\nangles = [\"0 deg\", \"360 deg\"]\nradius = 1\n\
         [[source]]\nid = \"p\"\nwire = \"loop\"\nat = \"start\"\n\
         [[helix]]\nid = \"coil\"\nbase = [0, 0, 600]\nturns = 3\npitch = 30\nradius_start = 40\nradius = 1\n",
    );
    let (_, m, diags) = run(&src);
    assert!(diags.is_empty(), "{diags:#?}");
    let lp = &m.elements[0];
    // The loop closes on itself: one junction joining its own two ends.
    assert_eq!(m.junctions.len(), 1);
    assert_eq!(m.junctions[0].ends, [(0, End::Start), (0, End::End)]);
    let segs = &m.segments[lp.first_segment..lp.first_segment + lp.segment_count];
    let l0 = segs[0].length();
    assert!(segs.iter().all(|s| (s.length() - l0).abs() < 1e-12));
    assert_eq!(segs[0].start, segs[segs.len() - 1].end);
    // Helix chords follow the curve: every chord end lies on the helix radius.
    let coil = &m.elements[1];
    for s in &m.segments[coil.first_segment..coil.first_segment + coil.segment_count] {
        let r = dist([s.end[0], s.end[1], 0.0], [0.0; 3]);
        assert!((r - 0.040).abs() < 1e-12, "{r}");
    }
}

#[test]
fn mesh_overrides_and_densities() {
    let src = with(&format!(
        "{}{}[mesh]\ndensity = \"coarse\"\noverrides = {{ fine = \"lambda/100\" }}\n",
        wire("plain", [0.0; 3], [0.0, 0.0, 500.0], 0.5, ""),
        wire("fine", [200.0, 0.0, 0.0], [200.0, 0.0, 500.0], 0.5, "")
    ));
    let (_, m, _) = run(&src);
    // 500 mm is 0.5003 wavelength: coarse (lambda/10) gives 5.003 -> 6, lambda/100 gives 51.
    assert_eq!(m.elements[0].segment_count, 6);
    assert_eq!(m.elements[1].segment_count, 51);
}
