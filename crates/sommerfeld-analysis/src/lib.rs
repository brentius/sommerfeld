// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Sweeps, derived metrics (SWR, gain, efficiency, ...), goals and the
//! convergence check. Derived metrics are computed only here, never in a
//! backend (spec section 2).
//!
//! M2 provides:
//! - [`job`]: turning a resolved model and its mesh into an engine-neutral
//!   [`sommerfeld_engine::SolveJob`] for one analysis;
//! - [`run`]: running a job on an engine through the results cache;
//! - [`metrics`]: port impedance, reflection coefficient, SWR and return loss;
//! - [`sparams`]: the N-port scattering matrix (for Touchstone export).
//!
//! Pattern metrics (gain, beamwidth, ...), goals and the convergence check are M3.

pub mod job;
pub mod metrics;
pub mod run;
pub mod sparams;
