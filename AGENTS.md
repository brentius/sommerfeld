# Sommerfeld project instructions

## Project context and role files

Sommerfeld is an open-source antenna and electromagnetics engineering tool meant to become the "KiCad of antennas": one general, production-grade tool for rocketry and CubeSat links, drones, LoRa, SDR and ham antennas. Audiences are presets and libraries, never separate modes. It is not a learning tool. v0.1 is the **minimum viable product**: wire antennas on the NEC-2 engine (nec2c), a desktop app and a headless CLI. v1 replaces NEC-2 with our own solver. The project ships continuously (nightly, then stable), in the way T3 Code does.

Hard constraints, recorded in the spec (`BOTS/PLANS/SPEC_V0.1.md`):
- **Rust core** in a Cargo workspace, shared by the CLI and the app. The CLI is never a separate implementation.
- **Tauri 2 + React + TypeScript** for the desktop app.
- **The NEC-2 engine runs as a bundled nec2c subprocess worker pool**, behind the `Engine` trait. It is never linked in-process (necpp is only the fallback the M0 measurements may choose).
- **Derived metrics** (SWR, gain, beamwidth, efficiency and so on) are computed **only** in `sommerfeld-analysis`, from raw engine outputs. Backends never compute them.
- **Design files are `.sfd`** (TOML inside) and edited through `toml_edit`, which preserves formatting and comments. Everything meaningful is **printable ASCII** (`lambda`, `deg`, `ohm`, `um`); only free-text fields (`name`, `description`, `doc`) and comments may be UTF-8. This applies to every format Sommerfeld defines.
- **Licences:** GPL-3.0-or-later for `app/` and `sommerfeld-cli`; MPL-2.0 for all other crates; vendored nec2c keeps its GPL in `third_party/nec2c/`. Every source file carries an SPDX header. `cargo-deny` and the REUSE lint must pass.
- **The app layer copies T3 Code** (launch, single instance, CLI launcher, updates and channels, source control). When implementing those parts, read T3 Code's corresponding source (named in spec §9.5–§9.8) rather than reinventing it.
- **No admin rights, ever.** Installing, updating, adding the CLI to PATH and registering the `.sfd` type must work from a standard user account. The updater never prompts for elevation.

Start with the root README and BOTS/PLANS/README.md when available, then relevant source, recent changes and task-specific records. Check Git status (when the folder is a repository) and preserve unrelated work. Verify documented claims against current source and evidence; the README and spec may describe intended behaviour that does not exist yet.

For subsystem work or specialist delegation, read BOTS/AGENTS/README.md and COMMON.md, then the relevant role file. For coordination across subsystems, also read ORCHESTRATOR.md. Treat these as project instructions and assignment references, not automatically registered or running agents. If the local role files are absent, use the policy below and current repository evidence.

Keep persistent role guidance in BOTS/AGENTS/ and changing plans, specifications, status and decisions in BOTS/PLANS/. Both BOTS folders are locally ignored by Git; verify their availability in other checkouts. During parallel work, the main agent owns updates to STATUS.md unless it assigns that file explicitly. Public, user-facing documentation goes in `docs/`, never in BOTS.

## Repository layout

Most of this does not exist yet; it is the target layout from M0 onward. Create code in these locations rather than inventing new top-level folders.

| Path | Contents |
|---|---|
| `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml` | Workspace root: members, shared dependency versions, pinned toolchain |
| `README.md`, `CONTRIBUTING.md`, `SECURITY.md`, `TRADEMARK.md` | Public project files. `TRADEMARK.md` lets forks use the code but not ship under the Sommerfeld name or logo |
| `deny.toml`, `REUSE.toml`, `LICENSES/` | Dependency licence policy, REUSE metadata, licence texts (GPL-3.0-or-later, MPL-2.0) |
| `third-party-licenses/` | Generated notices for every bundled dependency (Rust via `cargo-about`, npm via a licence checker). Shipped inside every installer. Never edited by hand |
| `crates/sommerfeld-model/` | `.sfd` parsing and writing via `toml_edit`, schema, expression language and units, resolving to SI geometry |
| `crates/sommerfeld-mesh/` | Segmentation, junctions, model checks |
| `crates/sommerfeld-engine/` | `Engine` trait, `SolveJob` and result types, capabilities. No solver code |
| `crates/sommerfeld-nec2/` | NEC-2 backend: deck writer, nec2c worker pool, output parser |
| `crates/sommerfeld-analysis/` | Sweeps, derived metrics, goals, convergence check (and the optimizer in v0.2) |
| `crates/sommerfeld-io/` | Imports (`.nec`) and exports (Touchstone, CSV, NEC deck, JSON) |
| `crates/sommerfeld-cache/` | Content-addressed results cache |
| `crates/sommerfeld-vcs/` | `VcsDriver` interface, git command-line driver, engineering diff |
| `crates/sommerfeld-cli/` | The `sommerfeld` binary (GPL) |
| `app/src-tauri/` | Tauri shell (GPL): commands and events, windows, launch, single instance, updater, CLI launcher |
| `app/src/` | React + TypeScript frontend (GPL): 3D view, table, text view, plots, panels |
| `app/src/bindings/` | TypeScript types **generated** from the Rust command and event types (`specta` via `tauri-specta`), the equivalent of T3 Code's `packages/contracts`. Never edited by hand; CI fails if they are stale |
| `assets/dev/`, `assets/nightly/`, `assets/stable/` | Per-channel icons and app identity (name, bundle id), as in T3 Code, so nightly and stable install side by side and look different |
| `third_party/nec2c/` | Vendored nec2c source and its build (GPL; never edited except for documented patches) |
| `validation/` | Validation suite: reference `.sfd` cases with expected values and tolerances, run in CI |
| `templates/` | Built-in template `.sfd` files bundled with the app |
| `tests/corpus/` | Real-world `.nec` files for import round-trip tests |
| `tests/golden/` | Golden nec2c outputs for parser tests |
| `tests/designs/` | Example `.sfd` designs used by the model, mesh and CLI tests |
| `docs/user/` | Public user guide, `.sfd` format reference, validation results page |
| `docs/internals/` | Public contributor docs: architecture, crate boundaries, how the engine and app layer work |
| `docs/operations/` | Public maintainer docs: releasing, signing, channels, package managers |
| `packaging/` | Installer configuration, winget and Homebrew manifest templates, the packaged-app smoke test |
| `.github/workflows/`, `.github/ISSUE_TEMPLATE/` | `ci.yml` (checks on every push), `release.yml` (nightly and stable); issue templates (bug with an attached `.sfd`, feature request, wrong-results report) |
| `scripts/` | Developer and CI helper scripts, including `scripts/licenses/` (generates `third-party-licenses/`) |
| `BOTS/AGENTS/`, `BOTS/PLANS/` | Local agent role files and changing plans, spec, status, decisions (Git-ignored) |

## Checks

These are the commands CI runs (`.github/workflows/ci.yml`). Update this section when they change.

- nec2c: `make -C third_party/nec2c -f sommerfeld.mk` (on Windows, with MinGW-w64 gcc: `CC=gcc`; MSVC cannot build it). It writes `target/nec2c/nec2c[.exe]`, where the Rust code finds it. `bash scripts/check-nec2c-patches.sh` checks that the vendored source is upstream plus the patches in `third_party/nec2c/patches/`.
- Rust: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (tests that run nec2c are skipped if it isn't built, unless `SOMMERFELD_REQUIRE_NEC2C=1`, as in CI), `cargo deny check`.
- Designs: `cargo run -p sommerfeld-cli -- check <file.sfd>` (also `resolve`, `mesh`, `--json`). Every diagnostic code in `sommerfeld_model::diag::CODES` must be documented in `docs/user/checks.md` (a test enforces this), and format changes must update `docs/user/sfd-format.md`.
- Golden outputs: `tests/golden/` holds decks and nec2c outputs for the parser tests. Regenerate them after changing the deck writer or nec2c with `cargo test -p sommerfeld-nec2 --test golden -- --ignored regenerate`, and review the diff.
- Engine latency: `cargo run --release -p sommerfeld-nec2 --example m0_latency`. Timings are only meaningful with nothing else using the CPU; record the machine and load.
- Licences: `reuse lint`, and regenerate `third-party-licenses/` with `python scripts/licenses/generate.py` when dependencies change (CI checks it with `--check`).
- Releases: `.github/workflows/release.yml` (nightly, stable, preview); see `docs/operations/releasing.md`. The packaged-app smoke tests are `scripts/smoke/windows.ps1` and `scripts/smoke/unix.sh`; run the Windows one locally on an installer before changing packaging.
- Bindings: regenerate `app/src/bindings/` when Tauri command or event types change; CI checks they're current.
- Physics: the validation suite in `validation/` (`cargo run --release -p sommerfeld-cli -- validate`), against nec2c and necpp. Build necpp first with `bash scripts/build-necpp.sh` (pinned tag and commit, into `target/necpp/`; a test tool only, never shipped). CI sets `SOMMERFELD_REQUIRE_NECPP=1`. `cargo test` also runs the `.nec` import round trip over `third_party/nec2c/Input` and `tests/corpus`.
- App: the frontend's type check and tests in `app/` (`npm run typecheck`, `npm test`), and in `app/src-tauri` fmt, clippy and `cargo test` (on Windows with the GNU toolchain, see the dev-machine notes). CI also builds the unsigned installers on all three OSes and records startup with `scripts/startup-probe.py` (job summary). Run the packaged-app smoke test for release changes.

Run the checks proportionate to the change. A change to numerics, meshing, the NEC-2 backend or derived metrics needs the validation suite, not only unit tests.

## Evidence and engineering decisions

Distinguish **validated** (agrees with the validation suite's analytic or published reference values), **cross-checked** (nec2c and necpp agree), **converged** (passes the convergence check), **unit-tested**, **measured** (VNA or field measurement of a built antenna), **benchmarked** (timings), **calculated**, **estimated**, **assumed** and **literature-derived** values. Record units, frequencies, ground model, segmentation, engine and tool versions, revisions, and for timings the OS, CPU and build profile. Verify work proportionately; passing unit tests do not prove physical accuracy, a solve without a convergence check is not trustworthy, and a benchmark on a fast development machine does not prove a performance budget.

Coordinate interface changes and record the decision. The main interfaces are the `.sfd` format (any change needs a format version and a migration), the `Engine` trait and result types, the Tauri command and event contract, CLI flags and output formats (scripts and CI depend on them), and the cache key. Resolve reversible design and integration choices within authorized objectives. Involve the user when a decision changes objectives or agreed constraints (including those listed above), requires an unauthorized commitment, or leaves a consequential conflict unresolved.

Require explicit authorization for anything public or hard to reverse: creating or renaming the GitHub repository, pushing tags, publishing releases or nightlies, submitting to package managers, buying or configuring signing certificates and keys, changing licences, or adding a dependency whose licence is incompatible with the scheme above. Design research and preparation may continue independently.

## Context retrieval and handoffs

Use BOTS/PLANS/README.md as a routing index. Read the status and decision sections relevant to the assignment, then the applicable spec section, interface contract and evidence. Search headings, dates and task terms before opening long records; do not load the whole plans folder or the whole spec into every agent. Newer applicable user decisions supersede older plans, but claims still need source or observed evidence.

At a meaningful checkpoint, update a concise current handoff near the top of STATUS.md in place: objective, verified delta, evidence paths and revision, unresolved issue and next action. Aim for 300-500 words for that current section; retain detailed history and raw evidence in their existing records. Create another Markdown file only for a distinct maintained plan, contract or substantial analysis. The orchestrator owns shared status updates during parallel work.

Give a delegate a bounded brief with intent, owned paths, baseline revision, constraints, acceptance checks and selected context or evidence paths. Confirm those files exist in its checkout or machine. BOTS records are local-only unless explicitly carried over; recover missing context from the original checkout, source and available records. Do not copy credentials or signing keys, and do not assume an old summary is current.

## Workflow skills

Personal sol-loop and full-stop skills are maintained under ~/.agents/skills/ and exposed to Claude under ~/.claude/skills/. Use them when requested, not for every task. An explicit sol-loop request, or full-stop on a substantive implementation change, authorizes one GPT Sol reviewer at medium effort with a default budget of three total rounds, unless the user specifies otherwise. This exception to the DeepSeek default applies only to the requested review. Honor an explicitly named model or effort, report unavailable reviewers and never silently substitute. Full-stop leaves work ready for user approval and never merges; evidence and authorization requirements still apply.

## Autonomy and completion

Carry the user's authorized task through implementation, integration and proportionate verification. Make routine implementation choices, resolve ordinary problems, and complete reversible work within scope without repeatedly seeking approval. Authorization persists across turns. Explain material assumptions and decisions in the handoff.

Ask the user only when missing information, an unresolved consequential conflict, or a decision outside the authorized scope genuinely prevents progress. Continue independent work while waiting. Do not treat delegation, an ordinary bug, a failed check, or a routine integration decision as a reason to stop. Preserve unrelated user work. Obtain any still-needed authorization before external commitments, destructive changes, or irreversible actions.

## Using subagents

### When to delegate

Proactively use actual subagents when delegation materially improves speed, coverage or confidence. Delegation within an authorized task needs no additional user approval.

- Delegate independent investigations or implementation work that can proceed in parallel.
- Delegate focused searches, document analysis, calculations or repetitive work with clear outputs.
- Use independent review for a substantial change, uncertain conclusion or important assumption.
- Assign bounded specialist work whose result the main agent can evaluate.

Work directly when a task is small, tightly sequential, already understood, or coordination would cost more than it saves. Avoid duplicate investigations without a specific reason. If subagent tools are unavailable, complete the work directly and report any material limitation; role files alone do not create running subagents.

### How to delegate

Give each subagent a clear question or deliverable, relevant inputs and constraints, files it may edit or a read-only assignment, completion criteria, proportionate checks, and a request for concise findings with evidence and remaining issues. Include essential project constraints in the assignment (at least the hard constraints above that apply) rather than assuming the subagent inherits every instruction file.

Give each edited file one owner at a time. Parallel implementation should use separate crates or files, or isolated worktrees where appropriate. Read-only review may run alongside implementation. Require coordination before editing another agent's files.

Subagents may resolve routine problems within their assignments. They report blockers and substantive disagreements to the main agent. The main agent continues useful independent work, evaluates evidence, resolves routine conflicts, integrates results, and verifies the combined outcome. Only decisions meeting the autonomy criteria above need user input.

Keep handoffs brief: completed work, changed files, relevant evidence or checks, and remaining issues. Summarize the combined outcome to the user.

### Models and token spend

- Use DeepSeek V4.1 Flash 1017 on OpenCode Go (`opencode-go/deepseek-v4.1-flash`) for subagents by default. Only use other models for subagents if deemed necessary. This takes precedence over other project guidance on subagent model selection.
- Select the model and reasoning effort explicitly at launch where supported. Prefer the lowest reasoning effort sufficient for the task. If a model the user explicitly requested is unavailable, report the limitation and complete suitable work directly.
- Pass only relevant context, keep assignments focused, and request concise outputs. Avoid unnecessary full-history copies, repeated file reads, redundant checks, and excessive polling.
- Check the selected model when the environment exposes it. These instructions guide delegation; model selection must also be set in the actual launch parameters or agent configuration.

## Superpowers skills

Superpowers is enabled for this project as a Claude Code plugin (`superpowers@claude-plugins-official`, project scope, in `.claude/settings.json`). At the start of a conversation, invoke the `using-superpowers` skill, then use the relevant skills (brainstorming, writing-plans, test-driven-development, systematic-debugging, verification-before-completion and so on) for the task. Restart Claude Code if the skills do not appear; install the plugin if it is missing.

These project instructions and the user's instructions take precedence over Superpowers defaults. In particular, keep changing plans, design specifications and decisions in `BOTS/PLANS/` rather than Superpowers' default docs location; use the subagent models set above; preserve unrelated work; and apply the authorization and proportionate-verification rules above. Resolve routine reversible work within the authorized task without adding approval gates solely because a skill suggests them.

The plugin is specific to Claude Code. Codex would need the skills copied into `.agents/skills/` (as ATLAS does); this has not been done here.
