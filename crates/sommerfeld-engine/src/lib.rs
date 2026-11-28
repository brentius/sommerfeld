// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! The `Engine` trait, the solve job and result types, and engine capabilities.
//! This crate contains no solver code.
//!
//! M1 defines only [`Capabilities`], which the model checks use to report
//! features the engine can't solve. The trait, `SolveJob` and the result types
//! arrive in M2 (spec section 4.2).

use serde::Serialize;

/// What an engine can model, beyond plain thin wires (spec sections 3.2 and 4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Capabilities {
    /// The engine's short name, for messages (for example `"NEC-2"`).
    pub name: &'static str,
    /// `[[surface]]` patches and plates.
    pub surfaces: bool,
    /// `[[dielectric]]` substrates and radomes.
    pub dielectrics: bool,
    /// Wire `insulation`.
    pub insulated_wires: bool,
    /// Wires below real ground (buried radials).
    pub buried_wires: bool,
    /// Transmission-line `loss`.
    pub lossy_tlines: bool,
}

impl Capabilities {
    /// Whether the engine supports the reserved feature named as in
    /// `sommerfeld_model::model::Reserved::feature`.
    pub fn supports(&self, feature: &str) -> bool {
        match feature {
            "surface" => self.surfaces,
            "dielectric" => self.dielectrics,
            "insulation" => self.insulated_wires,
            "buried wire" => self.buried_wires,
            "tline loss" => self.lossy_tlines,
            _ => false,
        }
    }
}
