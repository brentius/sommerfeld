#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# SPDX-FileCopyrightText: 2026 The Sommerfeld contributors
#
# Packaged-app smoke test on macOS and Linux (spec sections 9.5, 9.8): put
# the real package where a user without admin rights would (~/Applications
# from the .dmg; the AppImage in a home folder), check it, use it, remove it.
#
# usage: unix.sh <file.dmg | file.AppImage> <Binary> <design.sfd>
set -uo pipefail
binary=$2 design=$3
# Absolute paths: the script changes directory to extract the AppImage.
pkg=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
here=$(cd "$(dirname "$0")" && pwd)
py=$(command -v python3 || command -v python)
failures=0
check() { if eval "$1"; then echo "ok    $2"; else echo "FAIL  $2"; failures=$((failures + 1)); fi; }
work=$(mktemp -d)
export SOMMERFELD_DISABLE_UPDATES=1
# Run the AppImage without FUSE (CI runners have none).
export APPIMAGE_EXTRACT_AND_RUN=1

case "$pkg" in
*.dmg)
    mnt="$work/mnt"
    hdiutil attach -nobrowse -readonly -mountpoint "$mnt" "$pkg" >/dev/null
    app=$(find "$mnt" -maxdepth 1 -name '*.app' | head -1)
    mkdir -p "$HOME/Applications"
    dest="$HOME/Applications/$(basename "$app")"
    rm -rf "$dest"
    cp -R "$app" "$dest"
    hdiutil detach "$mnt" >/dev/null
    check '[ -d "$dest" ]' "copied to ~/Applications (no admin)"
    bin="$dest/Contents/MacOS"
    exe="$bin/$binary"
    res="$dest/Contents/Resources"
    run_gui() { "$@"; }
    ;;
*.AppImage)
    chmod +x "$pkg"
    (cd "$work" && "$pkg" --appimage-extract >/dev/null)
    bin="$work/squashfs-root/usr/bin"
    exe="$pkg"
    res=$(dirname "$(find "$work/squashfs-root/usr/lib" -type d -name third-party-licenses | head -1)")
    run_gui() { dbus-run-session -- xvfb-run -a "$@"; }
    ;;
*) echo "unknown package: $pkg"; exit 2 ;;
esac

check '[ -x "$exe" ]' "app executable"
check '[ -x "$bin/sommerfeld-cli" ]' "bundled sommerfeld-cli"
check '[ -x "$bin/nec2c" ]' "bundled nec2c"
check '[ -f "$res/third-party-licenses/README.md" ]' "bundled third-party licences"
check '"$bin/sommerfeld-cli" --version' "sommerfeld-cli --version"
check '"$bin/sommerfeld-cli" check "$design" >/dev/null' "sommerfeld-cli check"
check '"$bin/sommerfeld-cli" solve "$design" >/dev/null' "sommerfeld-cli solve (bundled nec2c)"
check 'run_gui "$py" "$here/../startup-probe.py" "$exe" "$design" --runs 3' "startup probe (no safety-fallback reveal)"

case "$pkg" in *.dmg) rm -rf "$dest"; check '[ ! -e "$dest" ]' "removed" ;; esac
rm -rf "$work"
if [ "$failures" -gt 0 ]; then echo; echo "$failures check(s) failed"; exit 1; fi
echo; echo "all checks passed"
