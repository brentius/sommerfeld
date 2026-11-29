<!-- SPDX-License-Identifier: MPL-2.0 -->
<!-- SPDX-FileCopyrightText: 2026 The Sommerfeld contributors -->

# Packaging

- `winget/`: the manifest template for the Windows Package Manager (`Sommerfeld.Sommerfeld`), a per-user NSIS installer (`Scope: user`, no admin rights).
- `homebrew/`: the cask template for Homebrew (`sommerfeld`).

Both are filled in from a stable release (version, download URL, SHA-256) and submitted to the community repositories (`microsoft/winget-pkgs`, a Homebrew tap). Submitting is a public step that needs the maintainer's explicit go-ahead; it is not automated yet. See `docs/operations/releasing.md`.

The packaged-app smoke tests that every release runs are in `scripts/smoke/`.
