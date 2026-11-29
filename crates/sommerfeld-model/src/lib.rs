// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! The `.sfd` design format: reading it (via `toml_edit`, keeping source
//! spans), the expression language and units, and resolving a design to
//! absolute SI geometry (spec sections 3 and 5).
//!
//! The entry point is [`resolve`]. It returns a [`Model`] when the file has no
//! errors, and every [`Diagnostic`] it found either way.

pub mod ascii;
pub mod diag;
pub mod drag;
pub mod edit;
pub mod expr;
pub mod geom;
pub mod library;
pub mod model;
pub mod resolve;
pub mod span;
pub mod units;

pub use diag::{Diagnostic, Severity};
pub use model::Model;
pub use resolve::{Resolved, resolve};

/// Sommerfeld's version: the release version when the release workflow sets
/// `SOMMERFELD_VERSION` at build time (for example `0.1.0-nightly.20261129.3`),
/// else the crate version.
pub const VERSION: &str = match option_env!("SOMMERFELD_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};
pub use span::{LineIndex, Span};
