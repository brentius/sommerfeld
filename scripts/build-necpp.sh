#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# SPDX-FileCopyrightText: 2026 The Sommerfeld contributors
#
# Build necpp (nec2++), the independent NEC-2 implementation the validation
# suite cross-checks against. It is a test tool only: never vendored, never
# shipped. Fetched at a pinned tag and commit; built into target/necpp/.
#
# Usage: scripts/build-necpp.sh  (needs git and a C++17 compiler; CXX overrides g++)
set -euo pipefail

tag=v2.3.5
commit=507341f6624b85aae79e3abc978d0f9ff32ddc60
root=$(cd "$(dirname "$0")/.." && pwd)
src="$root/target/necpp-src"
out="$root/target/necpp"
exe=""
case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) exe=".exe" ;; esac

if [ ! -d "$src/.git" ]; then
  rm -rf "$src"
  git -c advice.detachedHead=false clone -q --depth 1 --branch "$tag" https://github.com/tmolteno/necpp.git "$src"
fi
got=$(git -C "$src" rev-parse HEAD)
if [ "$got" != "$commit" ]; then
  echo "necpp $tag is $got, expected $commit" >&2
  exit 1
fi

cd "$src/src"
printf '#ifndef CONFIG_H\n#define CONFIG_H\n#define NECPP_VERSION "2.3.5"\n#define NECPP_BUILD_DATE "sommerfeld"\n#endif\n' > config.h
mkdir -p "$out"
static=""
[ -n "$exe" ] && static="-static"
${CXX:-g++} -O2 -std=c++17 -w -DNDEBUG -I. -Ieigen $static -o "$out/necpp$exe" \
  c_evlcom.cpp c_geometry.cpp c_ggrid.cpp c_plot_card.cpp electromag.cpp libNEC.cpp \
  matrix_algebra.cpp misc.cpp nec_context.cpp nec_exception.cpp nec_ground.cpp \
  nec_output.cpp nec_radiation_pattern.cpp nec_results.cpp nec_structure_currents.cpp \
  nec2cpp.cpp XGetopt.cpp
"$out/necpp$exe" -v
