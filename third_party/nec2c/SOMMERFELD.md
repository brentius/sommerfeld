<!--
SPDX-License-Identifier: GPL-3.0-or-later
SPDX-FileCopyrightText: 2026 The Sommerfeld contributors
-->

# Vendored nec2c

- **Upstream:** https://github.com/KJ7LNW/nec2c, tag `v1.3.3`, commit `55be1e0e3fe5ee9dad4ce6050711450d19c562fd` (2024-12-16). Vendored on 2026-11-28.
- **Licence:** upstream ships the GPL-3.0 text in `COPYING` without a version notice, and its `README` says nec2c is public domain like the original NEC-2 FORTRAN. Sommerfeld distributes it as **GPL-3.0-or-later** (see `REUSE.toml`). Sommerfeld runs nec2c only as a separate program and never links it.
- **Build:** `make -f sommerfeld.mk [OUT=dir] [CC=gcc]`. Upstream's autotools files are kept but unused. On Windows, build with MinGW-w64 gcc; MSVC cannot compile nec2c's C99 `complex` arithmetic. The Windows binary is linked statically.

## Rules

Never edit the upstream files except through a numbered patch in `patches/`, marked in the source with a `SOMMERFELD-PATCH nnnn` comment and listed below. Each patch must apply cleanly to the upstream tag with `git apply -p1`.

| Patch | Files | Purpose |
|---|---|---|
| `0001-windows-portability.patch` | `nec2c.h`, `misc.c`, `main.c` | Windows has no `sys/times.h`, `times()`, `sysconf()` or `sigaction()`. Under `_WIN32` the timer uses `clock()` and signals use `signal()`. No effect on other platforms or on numerical results. |
| `0002-server-mode.patch` | `main.c`, `misc.c` | Adds `-s` (server mode): jobs are read from stdin and separated by NX cards, output goes to stdout, and after each job nec2c prints `<<SOMMERFELD-JOB-END>>` and flushes. One process then serves many solves, which removes process start-up from every solve. Without `-s` nothing changes. |
| `0003-machine-output.patch` | `nec2c.h`, `main.c`, `network.c`, `radiation.c` | In server mode, also prints the raw results as `@SFD` lines at full double precision (`%.17g`): `FREQ hz`, `PORT tag seg v_re v_im i_re i_im` per source, `CUR seg re im` per segment (unless PT -1), `POWER input structure_loss network_loss`, and `FF theta phi eth_re eth_im eph_re eph_im` (r*E in volts) per pattern point. The text tables round to 5 digits. Without `-s` nothing changes. |

`scripts/check-nec2c-patches.sh` checks in CI that the patches, applied in order to the upstream tag, reproduce the vendored files exactly.

The build uses `-O3 -fcx-limited-range`. The second flag skips C99 Annex G infinity and NaN recovery in complex multiply and divide; for finite values the results are unchanged (checked on dipole decks at 101 and 301 segments in M0, identical to every printed digit).

## Known behaviour that matters to Sommerfeld

- Input and output file names longer than 75 characters are rejected, so the backend runs nec2c in a private working directory with short relative names.
- The timing lines in the output (`TIME TO FILL MATRIX`, `TOTAL RUN TIME`) vary between runs. Golden-file tests must mask them.
- On Windows the patched timer reports wall time since the process started, not CPU time.
