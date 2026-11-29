// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Imports and exports (spec section 10).
//!
//! Exports: Touchstone ([`touchstone`]) and CSV ([`csv`]); the NEC deck
//! export is `sommerfeld_nec2::deck`, and JSON is the CLI's `--json` output.
//! Import: NEC-2 decks with 4nec2 `SY` symbols ([`nec_import`]).

pub mod csv;
pub mod nec_import;
pub mod touchstone;
