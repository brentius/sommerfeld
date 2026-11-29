# Sommerfeld

An open-source antenna engineering tool: parametric wire-antenna modelling with live results, trust checks (convergence, model and energy-balance checks) and a headless CLI, built on a Rust core with a Tauri desktop app.

**Status: pre-alpha.** Nightly builds of the desktop app (Windows, macOS on Apple silicon, Linux) are on the [Releases page](https://github.com/brentius/sommerfeld/releases); they install without admin rights and update themselves. Expect rough edges.

## v0.1 scope

v0.1 is a minimum viable product for **wire antennas only**, using the NEC-2 method-of-moments engine (nec2c). Patch, PCB and dielectric antennas are not supported yet.

## Building

1. Build the bundled NEC-2 engine: `make -C third_party/nec2c -f sommerfeld.mk` (on Windows, use MinGW-w64 gcc).
2. Run the tests: `cargo test --workspace`.

What works so far: `sommerfeld check design.sfd` reads a design, segments it and reports modelling problems; `sommerfeld solve` runs the NEC-2 engine and prints impedance, SWR and return loss per port; `sommerfeld export` writes Touchstone, CSV, JSON or a NEC deck; `sommerfeld resolve`, `mesh` and `deck` show each stage (add `--json` for scripts). Gain and the trust checks (convergence, energy balance) come next. See [docs/user/sfd-format.md](docs/user/sfd-format.md), [docs/user/checks.md](docs/user/checks.md) and [docs/user/solving.md](docs/user/solving.md).

The desktop app is in `app/` (Tauri 2 + React): a model tree with parameter sliders, a 3D view, a spreadsheet table, the live text with two-way sync, undo/redo and file watching. To run it in development: `cd app && npm install && npm run app:dev` (the "Sommerfeld Dev" identity, separate from installed builds). See [docs/user/desktop-app.md](docs/user/desktop-app.md).

## Licence

The desktop app and CLI are GPL-3.0-or-later. The core library crates are MPL-2.0. The bundled nec2c keeps its own GPL licence. Licence texts are in `LICENSES/`, and every file's licence is recorded in REUSE format.
