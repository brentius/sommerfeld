// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Port metrics derived from raw port voltage and current (spec section 7).

use serde::Serialize;
use sommerfeld_engine::{C64, PortResult};

/// Derived values at one port and frequency.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PortMetrics {
    /// Input impedance V / I, ohms.
    pub z: C64,
    /// Reference impedance, ohms.
    pub z0: f64,
    /// Reflection coefficient (Z - Z0) / (Z + Z0).
    pub gamma: C64,
    /// Voltage standing-wave ratio, (1 + |gamma|) / (1 - |gamma|). Infinite for |gamma| >= 1.
    pub swr: f64,
    /// Return loss, dB: -20 log10 |gamma| (positive for a passive port).
    pub return_loss_db: f64,
}

/// Port metrics for `port` against reference impedance `z0`.
pub fn port(port: &PortResult, z0: f64) -> PortMetrics {
    let z = port.voltage / port.current;
    let gamma = (z - C64::real(z0)) / (z + C64::real(z0));
    let g = gamma.abs();
    let swr = if g < 1.0 {
        (1.0 + g) / (1.0 - g)
    } else {
        f64::INFINITY
    };
    PortMetrics {
        z,
        z0,
        gamma,
        swr,
        return_loss_db: -20.0 * g.log10(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(z: C64) -> PortResult {
        PortResult {
            id: "p".into(),
            voltage: C64::ONE,
            current: C64::ONE / z,
        }
    }

    #[test]
    fn matched_and_mismatched() {
        let m = port(&p(C64::real(50.0)), 50.0);
        assert!(m.gamma.abs() < 1e-15 && (m.swr - 1.0).abs() < 1e-12);
        // 100 ohm on 50 ohm: gamma 1/3, SWR 2, return loss 9.54 dB.
        let m = port(&p(C64::real(100.0)), 50.0);
        assert!((m.swr - 2.0).abs() < 1e-12);
        assert!((m.return_loss_db - 9.542425094393248).abs() < 1e-12);
        // Pure reactance: total reflection.
        let m = port(&p(C64::new(0.0, 50.0)), 50.0);
        assert!(m.swr.is_infinite() || m.swr > 1e12);
    }
}
