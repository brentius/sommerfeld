// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Imports and exports (spec section 10).
//!
//! M2 has the exports: Touchstone ([`touchstone`]) and CSV ([`csv`]). The NEC
//! deck export is `sommerfeld_nec2::deck`, and JSON is the CLI's `--json`
//! output. The `.nec` importer arrives in M3.

pub mod csv;
pub mod touchstone;
