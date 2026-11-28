# Sommerfeld

An open-source antenna engineering tool: parametric wire-antenna modelling with live results, trust checks (convergence, model and energy-balance checks) and a headless CLI, built on a Rust core with a Tauri desktop app.

**Status: pre-alpha. Nothing is usable yet.**

## v0.1 scope

v0.1 is a minimum viable product for **wire antennas only**, using the NEC-2 method-of-moments engine (nec2c). Patch, PCB and dielectric antennas are not supported yet.

## Building

1. Build the bundled NEC-2 engine: `make -C third_party/nec2c -f sommerfeld.mk` (on Windows, use MinGW-w64 gcc).
2. Run the tests: `cargo test --workspace`.

The only command so far is `sommerfeld engines`, which shows the engine version.

## Licence

The desktop app and CLI are GPL-3.0-or-later. The core library crates are MPL-2.0. The bundled nec2c keeps its own GPL licence. Licence texts are in `LICENSES/`, and every file's licence is recorded in REUSE format.
