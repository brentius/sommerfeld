# Sommerfeld

An open-source antenna engineering tool: parametric wire-antenna modelling with live results, trust checks (convergence, model and energy-balance checks) and a headless CLI, built on a Rust core with a Tauri desktop app.

**Status: pre-alpha.** Nothing is usable yet. The project is in planning; the first milestone (M0) is setting up the Cargo workspace and building the NEC-2 engine (nec2c) on Windows, macOS and Linux.

## v0.1 scope

v0.1 is a minimum viable product for **wire antennas only**, using the NEC-2 method-of-moments engine. Patch, PCB and dielectric antennas are not supported yet.

## Licence

The desktop app and CLI are GPL-3.0-or-later. The core library crates are MPL-2.0. Vendored nec2c keeps its own GPL licence. Licence texts will be added with the first code.
