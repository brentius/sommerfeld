// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! M0 risk spike: nec2c solve latency and Sommerfeld-ground cost.
//!
//! Measures one solve end to end as the app would see it (send the deck, wait
//! for nec2c, parse the output) in two ways:
//! - on a persistent worker (`nec2c -s`, one process serving many jobs);
//! - with one new nec2c process per solve, for comparison.
//!
//! The budget (spec section 4.1) is <= 50 ms per single-frequency solve for
//! models up to 300 segments; live dragging targets >= 15 updates per second,
//! i.e. <= 66 ms (spec section 9.3).
//!
//!   cargo run --release -p sommerfeld-nec2 --example m0_latency -- [runs]

use std::fmt::Write as _;
use std::thread;
use std::time::Instant;

use sommerfeld_nec2::parse::parse_output;
use sommerfeld_nec2::{Worker, locate_nec2c, run_deck};

const BUDGET_MS: f64 = 50.0;
const LIVE_MS: f64 = 1000.0 / 15.0;
const SEGMENTS: [u32; 5] = [11, 51, 101, 201, 301];

/// Far-field request in a deck.
#[derive(Clone, Copy)]
enum Pattern {
    None,
    /// The full sphere (hemisphere over ground) on a 5-degree grid.
    Grid5,
}

/// Ground model in a deck.
#[derive(Clone, Copy, PartialEq)]
enum Ground {
    Free,
    /// Reflection-coefficient approximation (GN 0), average ground.
    Reflection,
    /// Sommerfeld/Norton (GN 2), average ground.
    Sommerfeld,
}

/// A centre-fed half-wave dipole for lambda = 1 m with `segs` segments. Over
/// ground it is horizontal at a height of 0.25 lambda. Currents are printed,
/// as the live view needs them.
fn dipole_deck(segs: u32, ground: Ground, freqs: &[f64], pattern: Pattern, end: &str) -> String {
    let mut d = String::from("CM sommerfeld m0 latency spike\nCE\n");
    match ground {
        Ground::Free => writeln!(d, "GW 1 {segs} 0 0 -0.25 0 0 0.25 0.001\nGE 0").unwrap(),
        _ => writeln!(d, "GW 1 {segs} -0.25 0 0.25 0.25 0 0.25 0.001\nGE 1").unwrap(),
    }
    match ground {
        Ground::Free => {}
        Ground::Reflection => d.push_str("GN 0 0 0 0 13 0.005\n"),
        Ground::Sommerfeld => d.push_str("GN 2 0 0 0 13 0.005\n"),
    }
    writeln!(d, "EX 0 1 {} 0 1 0", segs / 2 + 1).unwrap();
    for f in freqs {
        writeln!(d, "FR 0 1 0 0 {f} 0").unwrap();
        match pattern {
            Pattern::None => d.push_str("XQ\n"),
            Pattern::Grid5 => {
                let n_theta = if ground == Ground::Free { 37 } else { 19 };
                writeln!(d, "RP 0 {n_theta} 73 1000 0 0 5 5").unwrap();
            }
        }
    }
    writeln!(d, "{end}").unwrap();
    d
}

struct Stats {
    min: f64,
    median: f64,
    p95: f64,
}

fn stats(mut v: Vec<f64>) -> Stats {
    v.sort_by(f64::total_cmp);
    let q = |p: f64| v[((v.len() - 1) as f64 * p).round() as usize];
    Stats {
        min: v[0],
        median: q(0.5),
        p95: q(0.95),
    }
}

fn since_ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

fn check(text: &str, freqs: usize) {
    let parsed = parse_output(text);
    assert_eq!(parsed.len(), freqs, "unexpected frequency count");
    assert!(
        parsed.iter().all(|f| !f.ports.is_empty()),
        "missing source results"
    );
}

fn verdict(s: &Stats) -> &'static str {
    if s.p95 <= BUDGET_MS {
        "pass"
    } else if s.median <= BUDGET_MS {
        "median only"
    } else if s.median <= LIVE_MS {
        "fail (live target ok)"
    } else {
        "FAIL"
    }
}

/// A sweep split across already running workers, one thread per worker.
fn sweep_on_workers(workers: &mut [Worker], segs: u32, ground: Ground, freqs: &[f64]) -> f64 {
    let t = Instant::now();
    let chunk = freqs.len().div_ceil(workers.len());
    thread::scope(|s| {
        for (w, part) in workers.iter_mut().zip(freqs.chunks(chunk)) {
            s.spawn(move || {
                let deck = dipole_deck(segs, ground, part, Pattern::None, "NX");
                check(&w.solve(&deck).expect("worker failed"), part.len());
            });
        }
    });
    since_ms(t)
}

fn main() {
    let runs: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(20);
    let bin = locate_nec2c().unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(2);
    });
    let version = std::process::Command::new(&bin)
        .arg("-v")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let cpus = thread::available_parallelism().map_or(1, |n| n.get());
    let n_workers = cpus.min(8);

    println!("# Sommerfeld M0 latency spike\n");
    println!("- nec2c: {version}");
    println!(
        "- OS: {} {}; logical CPUs: {cpus}; CPU: {}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        cpu_name()
    );
    println!(
        "- Build profile: {}; {runs} timed runs per case after 3 warm-up runs\n",
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    );

    let mut floor = Vec::new();
    for i in 0..runs + 3 {
        let t = Instant::now();
        std::process::Command::new(&bin).arg("-v").output().unwrap();
        if i >= 3 {
            floor.push(since_ms(t));
        }
    }
    let s = stats(floor);
    println!(
        "Process start floor (`nec2c -v`, no work): median {:.1} ms, p95 {:.1} ms\n",
        s.median, s.p95
    );

    let f0 = [299.792458];
    let cases: &[(&str, Ground, Pattern)] = &[
        ("Free space, Z + currents", Ground::Free, Pattern::None),
        ("Free space, + 5 deg sphere", Ground::Free, Pattern::Grid5),
        (
            "Reflection ground (GN 0)",
            Ground::Reflection,
            Pattern::None,
        ),
        (
            "Sommerfeld ground (GN 2)",
            Ground::Sommerfeld,
            Pattern::None,
        ),
        (
            "Sommerfeld ground (GN 2), + 5 deg hemisphere",
            Ground::Sommerfeld,
            Pattern::Grid5,
        ),
    ];

    println!("## Single-frequency solve on a persistent worker (end to end)\n");
    println!("Budget: p95 <= {BUDGET_MS} ms. Live target: median <= {LIVE_MS:.0} ms.\n");
    println!("| Case | Segments | min ms | median ms | p95 ms | Verdict |");
    println!("|---|---:|---:|---:|---:|---|");
    let mut worker = Worker::spawn(&bin).expect("worker spawn");
    for &(name, ground, pattern) in cases {
        for segs in SEGMENTS {
            let deck = dipole_deck(segs, ground, &f0, pattern, "NX");
            let mut v = Vec::new();
            for i in 0..runs + 3 {
                let t = Instant::now();
                check(&worker.solve(&deck).expect("worker failed"), 1);
                if i >= 3 {
                    v.push(since_ms(t));
                }
            }
            let s = stats(v);
            println!(
                "| {name} | {segs} | {:.1} | {:.1} | {:.1} | {} |",
                s.min,
                s.median,
                s.p95,
                verdict(&s)
            );
        }
    }
    drop(worker);

    println!("\n## Single-frequency solve with one new process per solve (comparison)\n");
    println!("| Case | Segments | min ms | median ms | p95 ms | Verdict |");
    println!("|---|---:|---:|---:|---:|---|");
    for segs in [11, 101, 301] {
        let deck = dipole_deck(segs, Ground::Free, &f0, Pattern::None, "EN");
        let mut v = Vec::new();
        for i in 0..runs + 3 {
            let t = Instant::now();
            check(&run_deck(&bin, &deck).expect("nec2c failed").text, 1);
            if i >= 3 {
                v.push(since_ms(t));
            }
        }
        let s = stats(v);
        println!(
            "| Free space, Z + currents | {segs} | {:.1} | {:.1} | {:.1} | {} |",
            s.min,
            s.median,
            s.p95,
            verdict(&s)
        );
    }

    println!("\n## 27-point sweep, 101 segments: 1 worker vs {n_workers} workers\n");
    println!("| Ground | 1 worker median ms | {n_workers} workers median ms | Speed-up |");
    println!("|---|---:|---:|---:|");
    let sweep: Vec<f64> = (0..27).map(|i| 290.0 + i as f64 * (20.0 / 26.0)).collect();
    let mut one = vec![Worker::spawn(&bin).expect("worker spawn")];
    let mut many: Vec<Worker> = (0..n_workers)
        .map(|_| Worker::spawn(&bin).expect("worker spawn"))
        .collect();
    let sweep_runs = (runs / 4).max(5);
    for (name, ground) in [
        ("Free space", Ground::Free),
        ("Reflection (GN 0)", Ground::Reflection),
        ("Sommerfeld (GN 2)", Ground::Sommerfeld),
    ] {
        let a = stats(
            (0..sweep_runs)
                .map(|_| sweep_on_workers(&mut one, 101, ground, &sweep))
                .collect(),
        )
        .median;
        let b = stats(
            (0..sweep_runs)
                .map(|_| sweep_on_workers(&mut many, 101, ground, &sweep))
                .collect(),
        )
        .median;
        println!("| {name} | {a:.1} | {b:.1} | {:.2}x |", a / b);
    }
}

fn cpu_name() -> String {
    if let Ok(s) = std::fs::read_to_string("/proc/cpuinfo")
        && let Some(l) = s.lines().find(|l| l.starts_with("model name"))
    {
        return l.split(':').nth(1).unwrap_or("").trim().to_string();
    }
    if cfg!(target_os = "macos")
        && let Ok(o) = std::process::Command::new("sysctl")
            .args(["-n", "machdep.cpu.brand_string"])
            .output()
    {
        return String::from_utf8_lossy(&o.stdout).trim().to_string();
    }
    if cfg!(windows)
        && let Ok(o) = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                "(Get-CimInstance Win32_Processor).Name",
            ])
            .output()
    {
        return String::from_utf8_lossy(&o.stdout).trim().to_string();
    }
    std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_else(|_| "unknown".into())
}
