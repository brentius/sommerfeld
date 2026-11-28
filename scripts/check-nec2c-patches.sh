#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# SPDX-FileCopyrightText: 2026 The Sommerfeld contributors
#
# Checks that third_party/nec2c is exactly upstream nec2c plus the numbered
# patches in third_party/nec2c/patches/, applied in order.
set -euo pipefail

UPSTREAM=https://github.com/KJ7LNW/nec2c.git
TAG=v1.3.3
root=$(cd "$(dirname "$0")/.." && pwd)
vendored="$root/third_party/nec2c"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

git -c core.autocrlf=false -c advice.detachedHead=false \
  clone --quiet --depth 1 --branch "$TAG" "$UPSTREAM" "$work/nec2c"
cd "$work/nec2c"
git config core.autocrlf false
for p in "$vendored"/patches/*.patch; do
  git apply -p1 "$p"
done

status=0
for f in $(git ls-files); do
  if ! cmp -s "$f" "$vendored/$f"; then
    echo "differs from upstream $TAG + patches: third_party/nec2c/$f"
    status=1
  fi
done
[ "$status" -eq 0 ] && echo "third_party/nec2c = upstream $TAG + $(ls "$vendored"/patches/*.patch | wc -l) patches"
exit "$status"
