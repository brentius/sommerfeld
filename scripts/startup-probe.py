#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
# SPDX-FileCopyrightText: 2026 The Sommerfeld contributors
"""Measure the desktop app's startup (spec section 9.5).

Runs the built app several times with SOMMERFELD_STARTUP_PROBE=1: the app
shows its window once the first real frame has painted, prints its startup
milestones as JSON and quits. This script adds the wall-clock time from
launching the process to that report, which includes what happens before
the app's main() (process creation, loading, scanning by security software).

usage: startup-probe.py <app executable> [design.sfd] [--runs N]
Writes a Markdown table to stdout, and to $GITHUB_STEP_SUMMARY when set.
"""

import json
import os
import statistics
import subprocess
import sys
import time


def main() -> int:
    import argparse

    ap = argparse.ArgumentParser(description="Measure the desktop app's startup.")
    ap.add_argument("exe")
    ap.add_argument("design", nargs="?")
    ap.add_argument("--runs", type=int, default=5)
    a = ap.parse_args()
    exe, design, runs = os.path.abspath(a.exe), a.design, a.runs
    env = dict(os.environ, SOMMERFELD_STARTUP_PROBE="1", SOMMERFELD_NO_DIALOGS="1")
    rows = []
    for i in range(runs):
        cmd = [exe] + ([design] if design else [])
        t0 = time.perf_counter()
        try:
            out = subprocess.run(cmd, env=env, capture_output=True, text=True, timeout=120)
        except subprocess.TimeoutExpired:
            print(f"run {i + 1}: timed out (the window never reported its first frame)")
            return 1
        wall = (time.perf_counter() - t0) * 1e3
        report = None
        for line in out.stdout.splitlines():
            line = line.strip()
            if line.startswith("{") and "window_shown_ms" in line:
                report = json.loads(line)
        if report is None:
            print(f"run {i + 1}: no startup report (exit {out.returncode})\n{out.stdout}\n{out.stderr}")
            return 1
        rows.append((wall, report))

    keys = list(rows[0][1].keys())
    lines = [
        f"### Startup ({sys.platform}, {runs} runs; run 1 is the cold start)",
        "",
        "| run | launch to exit (ms) | " + " | ".join(keys) + " |",
        "|---:|---:|" + "---:|" * len(keys),
    ]
    for i, (wall, r) in enumerate(rows):
        lines.append(f"| {i + 1} | {wall:.0f} | " + " | ".join(f"{r[k]:.0f}" for k in keys) + " |")
    fallbacks = sum(int(r.get("fallback", 0)) for _, r in rows)
    shown = [r["window_shown_ms"] for _, r in rows]
    warm = shown[1:] or shown
    lines += [
        "",
        f"Window shown (from main): cold {shown[0]:.0f} ms, warm median {statistics.median(warm):.0f} ms. "
        "Budget (spec 9.5): cold start <= 800 ms from double-click.",
    ]
    if fallbacks:
        lines.append(
            f"\n**{fallbacks} of {runs} runs never reported a first frame: the window was shown by the 5 s safety fallback.**"
        )
    text = "\n".join(lines) + "\n"
    print(text)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as f:
            f.write(text)
    return 1 if fallbacks else 0


if __name__ == "__main__":
    sys.exit(main())
