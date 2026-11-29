// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! `.nec` import round-trip tests (spec section 10): every importable deck of
//! the corpus is imported, resolved, meshed and solved through Sommerfeld's
//! own deck writer and worker, and the port impedances are compared with
//! stock nec2c run on the original deck.
//!
//! Corpus: the example decks shipped with nec2c (`third_party/nec2c/Input`)
//! and our own decks with 4nec2 `SY` symbols and GM copies (`tests/corpus`).
//! Skipped when nec2c isn't built, unless `SOMMERFELD_REQUIRE_NEC2C` is set.

use std::path::{Path, PathBuf};

use sommerfeld_engine::{C64, JobControl};
use sommerfeld_io::nec_import::import;
use sommerfeld_nec2::parse::parse_output;
use sommerfeld_nec2::{Nec2Engine, run_deck};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn decks() -> Vec<PathBuf> {
    let mut v = Vec::new();
    for dir in ["third_party/nec2c/Input", "tests/corpus"] {
        for e in std::fs::read_dir(root().join(dir)).unwrap() {
            let p = e.unwrap().path();
            if p.is_file() {
                v.push(p);
            }
        }
    }
    v.sort();
    v
}

fn read(p: &Path) -> String {
    let b = std::fs::read(p).unwrap();
    String::from_utf8(b.clone()).unwrap_or_else(|_| b.iter().map(|&c| c as char).collect())
}

/// Decks that can't be imported, with the reason we expect.
const UNSUPPORTED: &[(&str, &str)] = &[
    ("BSZ09.NEC", "LD 5"),
    ("BSZ10.NEC", "LD 5"),
    ("EX2.nec", "EX type 5"),
    ("EX3.nec", "EX type 1"),
    ("EX4.nec", "SP card"),
    ("EX5.nec", "shunt admittances"),
    ("EX6.nec", "SP card"),
    ("EX7.nec", "EX type 1"),
    ("GS_8D_BB.NEC", "SM card"),
    ("GS_DJ1CR.NEC", "SM card"),
    ("K5332187.NEC", "SM card"),
    ("LOGPERIO.NEC", "shunt admittances"),
    ("LPA9.nec", "shunt admittances"),
    ("MYGPR.NEC", "GD card"),
    ("MYGPX.NEC", "GD card"),
    ("RP_FR", "card can't be imported"),
    ("RP_FS", "no geometry"),
    ("RP_GR", "no geometry"),
    ("SPIRAL.nec", "EX type 2"),
    ("YI20_40B.NEC", "tapered"),
    ("YI20_40C.NEC", "tapered"),
    ("dl_2el_18_1t15mvp.nec", "permittivity"),
    ("log_periodic.nec", "shunt admittances"),
    ("logperA9.nec", "shunt admittances"),
];

#[test]
fn every_deck_imports_or_fails_for_a_known_reason() {
    for p in decks() {
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        match (
            import(&read(&p), &name),
            UNSUPPORTED.iter().find(|(n, _)| *n == name),
        ) {
            (Ok(imp), None) => {
                let r = sommerfeld_model::resolve(&imp.sfd);
                assert!(
                    r.model.is_some(),
                    "{name}: {:#?}\n{}",
                    r.diagnostics,
                    imp.sfd
                );
            }
            (Err(e), Some((_, why))) => assert!(e.message.contains(why), "{name}: {e}"),
            (Ok(_), Some(_)) => panic!("{name} now imports; remove it from UNSUPPORTED"),
            (Err(e), None) => panic!("{name}: {e}"),
        }
    }
}

#[test]
fn imported_decks_solve_like_the_originals() {
    let engine = match Nec2Engine::locate() {
        Ok(e) => e,
        Err(e) if std::env::var_os("SOMMERFELD_REQUIRE_NEC2C").is_some() => panic!("{e}"),
        Err(_) => return,
    };
    let bin = engine.binary().to_path_buf();
    let mut compared = 0;
    let mut failures = Vec::new();
    for p in decks() {
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        let text = read(&p);
        let Ok(imp) = import(&text, &name) else {
            continue;
        };
        // EK changes the kernel, which Sommerfeld doesn't use.
        if imp.warnings.iter().any(|w| w.contains("EK")) {
            continue;
        }
        let model = sommerfeld_model::resolve(&imp.sfd).model.expect("resolves");
        if model.sources.is_empty() || model.analyses.is_empty() {
            continue;
        }
        let (mesh, _) = sommerfeld_mesh::mesh(&model);
        let Ok(plan) = sommerfeld_analysis::job::build(&model, &mesh, &model.analyses[0]) else {
            failures.push(format!("{name}: no job"));
            continue;
        };
        // Stock nec2c on the original deck: the first frequency's port values.
        let Ok(out) = run_deck(&bin, &text) else {
            continue; // the original deck itself doesn't run
        };
        let orig = parse_output(&out.text);
        let Some(first) = orig.first() else { continue };
        let mut job = plan.job.at(vec![plan.job.frequencies[0]]);
        job.outputs = Default::default();
        let got = std::sync::Mutex::new(Vec::new());
        let ctl = JobControl::new(|r| got.lock().unwrap().push(r));
        if let Err(e) = sommerfeld_engine::Engine::solve(&engine, &job, &ctl) {
            failures.push(format!("{name}: {e}"));
            continue;
        }
        drop(ctl);
        let ours = got.into_inner().unwrap();
        if first.ports.len() != ours[0].ports.len() {
            failures.push(format!(
                "{name}: {} ports in nec2c, {} in Sommerfeld",
                first.ports.len(),
                ours[0].ports.len()
            ));
            continue;
        }
        for (a, b) in first.ports.iter().zip(&ours[0].ports) {
            let za = C64::new(a.voltage.0, a.voltage.1) / C64::new(a.current.0, a.current.1);
            let zb = b.voltage / b.current;
            // The original's values are printed with 5 significant digits.
            if (za - zb).abs() > 2e-4 * za.abs() + 1e-9 {
                failures.push(format!("{name}: Z {za:?} (nec2c) vs {zb:?} (Sommerfeld)"));
            }
        }
        compared += 1;
    }
    assert!(
        failures.is_empty(),
        "{} of {compared} decks differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert!(compared >= 60, "only {compared} decks compared");
    eprintln!("{compared} decks round-trip");
}
