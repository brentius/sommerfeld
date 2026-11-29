#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# SPDX-FileCopyrightText: 2026 The Sommerfeld contributors
#
# Stage the binaries the desktop app bundles next to itself (Tauri sidecars,
# spec section 4.1): the `sommerfeld` CLI (as sommerfeld-cli, so it can't
# clash with the app's own executable on case-insensitive file systems) and
# nec2c. Tauri expects them under app/src-tauri/binaries/ with the target
# triple in the name, and strips the triple when bundling.
#
# Needs nec2c built (make -C third_party/nec2c -f sommerfeld.mk).
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
triple=${TARGET_TRIPLE:-$(rustc -vV | sed -n 's/^host: //p')}
exe=""
case "$triple" in *windows*) exe=".exe" ;; esac

cargo build --release -p sommerfeld-cli --manifest-path "$root/Cargo.toml"
mkdir -p "$root/app/src-tauri/binaries"
cp "$root/target/release/sommerfeld$exe" "$root/app/src-tauri/binaries/sommerfeld-cli-$triple$exe"
cp "$root/target/nec2c/nec2c$exe" "$root/app/src-tauri/binaries/nec2c-$triple$exe"
ls -l "$root/app/src-tauri/binaries"
