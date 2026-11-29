# Releasing

Sommerfeld ships continuously: a **nightly** whenever `main` has moved on, and a **stable** release that promotes a nightly people have already run. Everything is done by `.github/workflows/release.yml`; nobody builds a release by hand.

## Channels

| Channel | App | Version | Built when | Update feed |
|---|---|---|---|---|
| Nightly | Sommerfeld Nightly (`org.sommerfeld.app.nightly`) | `0.1.0-nightly.20261129.3` (date, run number) | Automatically: the schedule checks twice an hour and builds if `main` has commits the last nightly didn't ship and six hours have passed | `update-feed/nightly.json` |
| Stable | Sommerfeld (`org.sommerfeld.app`) | `0.1.0` | By hand (below) | `update-feed/stable.json` |
| Preview | Sommerfeld Nightly identity | `0.1.0-preview.20261129.1` | By hand, from any branch | none: a draft release |
| Dev | Sommerfeld Dev (`org.sommerfeld.app.dev`) | the crate version | `npm run app:dev` in `app/` | none |

Each channel is its own app, with its own name, icon, bundle id, data folder and terminal command (`sommerfeld`, `sommerfeld-nightly`, `sommerfeld-dev`): stable and nightly install side by side and are never confused. The identities live in `assets/<channel>/` (a Tauri config overlay and the icons). An install only ever updates forward on its own channel; moving to the other channel means installing that app, so nothing is ever downgraded in place.

The base version (`0.1.0`) is `version` in `app/src-tauri/tauri.conf.json`; bump it there (and in `Cargo.toml`'s `[workspace.package]`) when starting the next version.

## Nightly

Nothing to do. To pause scheduled nightlies, set the repository variable `PAUSE_NIGHTLY` to `true` (Settings, Secrets and variables, Actions, Variables). To force one now: Actions, Release, Run workflow, channel `nightly` (from `main`).

## Stable

Either:

- **Promote the latest nightly** (the normal way): Actions, Release, Run workflow, channel `stable`, from `main`. It rebuilds exactly the commit the latest nightly shipped, as the version that nightly previewed (override with the version input). Stable therefore only ships code nightly users have already run.
- **Push a tag** `v0.1.0` on a commit of `main`; that commit is released.

Then edit the generated release notes on GitHub if they need it.

## What a release run does

1. **Resolve**: decides the channel, commit and version, and for a scheduled run whether a nightly is due. Nightly and stable only build commits on `main`.
2. **Build and smoke-test**, on Windows (NSIS), macOS (Apple silicon: `.app`, `.dmg`) and Linux (`.deb`, AppImage):
   - builds nec2c and the CLI, then the app with the channel's identity and the release version (`SOMMERFELD_VERSION`);
   - signs the update artifacts with the Tauri updater key, and code-signs the installers when the platform's secrets exist ([signing.md](signing.md));
   - runs the **packaged-app smoke test** on the real package, installed the way a user without admin rights would (`scripts/smoke/`): per-user install with no machine-wide registry entries, the `.sfd` association, the bundled CLI and nec2c (`check` and `solve`), startup with no safety-fallback reveal (`scripts/startup-probe.py`), the single-instance handover, and a clean uninstall (Windows). A failure stops the release.
   - packs the standalone CLI (`sommerfeld-cli-<version>-<target>.zip|tar.gz`, with nec2c and the licences).
3. **Publish**: creates the GitHub release (nightly as a prerelease, stable as latest) with notes generated from the pull requests and commits since the previous release of the channel, uploads everything, and rewrites the channel's update feed (`scripts/release/update_feed.py`) on the `update-feed` release. The feed carries the notes of the channel's recent releases, which the app shows for every version a user would skip.

Nightly runs are serialized (they can never publish out of order); stable has its own queue, so it never waits behind a nightly.

## Secrets

| Secret | What it is |
|---|---|
| `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | The updater signing key. Every install trusts its public key (`plugins.updater.pubkey` in `tauri.conf.json`), so losing the private key means existing installs can no longer be updated: keep the backup safe. |
| Apple and Windows signing | See [signing.md](signing.md). Optional: without them the installers are unsigned. |

## Not yet

- Intel Macs (the macOS build is Apple silicon only), Windows on Arm and Linux on Arm.
- winget and Homebrew: templates are in `packaging/`; filling them from a stable release and submitting them is a separate, explicit step.
