// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! M0 risk spike, part 2: nec2c compute time without process start-up.
//!
//! Puts K identical jobs in one deck, separated by NX ("next structure")
//! cards, and runs them in one nec2c process. The compute time per solve is
//! (T(K) - T(1)) / (K - 1). This is the latency a persistent nec2c worker
//! (one process serving many jobs) would see. It also checks that every job
//! gives exactly the same source current as the first, which is evidence that
//! nec2c carries no state from one NX job into the next.
//!
//!   cargo run --release -p sommerfeld-nec2 --example m0_amortized -- [runs]

use std::fmt::Write as _;
use std::time::Instant;

use sommerfeld_nec2::parse::parse_output;
use sommerfeld_nec2::{locate_nec2c, run_deck};

const K: usize = 21;

fn job(segs: u32, ground: u8, pattern: bool) -> String {
    let mut d = String::from("CM sommerfeld m0 amortized spike\nCE\n");
    if ground == 0 {
        writeln!(d, "GW 1 {segs} 0 0 -0.25 0 0 0.25 0.001\nGE 0").unwrap();
    } else {
        writeln!(d, "GW 1 {segs} -0.25 0 0.25 0.25 0 0.25 0.001\nGE 1").unwrap();
        // ground 1: reflection (GN 0), ground 2: Sommerfeld (GN 2).
        let gn = if ground == 1 { 0 } else { 2 };
        writeln!(d, "GN {gn} 0 0 0 13 0.005").unwrap();
    }
    writeln!(d, "EX 0 1 {} 0 1 0\nFR 0 1 0 0 299.792458 0", segs / 2 + 1).unwrap();
    if pattern {
        let n_theta = if ground == 0 { 37 } else { 19 };
        writeln!(d, "RP 0 {n_theta} 73 1000 0 0 5 5").unwrap();
    } else {
        d.push_str("XQ\n");
    }
    d
}

fn deck(jobs: usize, segs: u32, ground: u8, pattern: bool) -> String {
    let one = job(segs, ground, pattern);
    let mut d = String::new();
    for i in 0..jobs {
        d.push_str(&one);
        d.push_str(if i + 1 < jobs { "NX\n" } else { "EN\n" });
    }
    d
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

fn main() {
    let runs: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(7);
    let bin = locate_nec2c().unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(2);
    });

    println!("## Compute per solve inside one process ({K} NX jobs vs 1, median of {runs})\n");
    println!(
        "| Case | Segments | 1 job ms | {K} jobs ms | compute per solve ms | identical results |"
    );
    println!("|---|---:|---:|---:|---:|---|");
    let cases: &[(&str, u8, bool)] = &[
        ("Free space, Z only", 0, false),
        ("Free space, Z + 5 deg sphere", 0, true),
        ("Reflection ground (GN 0), Z only", 1, false),
        ("Sommerfeld ground (GN 2), Z only", 2, false),
        ("Sommerfeld ground (GN 2), Z + 5 deg hemisphere", 2, true),
    ];
    for &(name, ground, pattern) in cases {
        for segs in [11, 101, 301] {
            let time = |jobs: usize| {
                let d = deck(jobs, segs, ground, pattern);
                let mut ts = Vec::new();
                let mut last = None;
                for _ in 0..runs {
                    let t = Instant::now();
                    let out = run_deck(&bin, &d).expect("nec2c run failed");
                    let parsed = parse_output(&out.text);
                    ts.push(t.elapsed().as_secs_f64() * 1e3);
                    last = Some(parsed);
                }
                (median(ts), last.unwrap())
            };
            let (t1, _) = time(1);
            let (tk, parsed) = time(K);
            assert_eq!(parsed.len(), K, "expected {K} jobs in the output");
            let first = &parsed[0].ports;
            let identical = parsed.iter().all(|f| &f.ports == first);
            println!(
                "| {name} | {segs} | {t1:.1} | {tk:.1} | {:.1} | {} |",
                (tk - t1) / (K - 1) as f64,
                if identical { "yes" } else { "NO" }
            );
        }
    }
}
