// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! CSV exports: the sweep table, segment currents and the raw far field.
//! Every value is SI (Hz, ohms, amps, volts) except where a column name says
//! otherwise (`_db`, `_deg`).

use std::fmt::Write;

use sommerfeld_analysis::metrics::{self, PortMetrics};
use sommerfeld_engine::{FrequencyResult, SolveJob};
use sommerfeld_mesh::Mesh;

fn g(x: f64) -> String {
    format!("{x:e}")
}

/// One row per frequency: impedance, reflection coefficient, SWR and return loss at each port.
pub fn sweep(job: &SolveJob, z0: &[f64], results: &[FrequencyResult]) -> String {
    let mut out = String::from("frequency_hz");
    for e in &job.excitations {
        let id = &e.id;
        let _ = write!(
            out,
            ",{id}_z_re,{id}_z_im,{id}_gamma_re,{id}_gamma_im,{id}_swr,{id}_return_loss_db"
        );
    }
    out.push('\n');
    for r in results {
        out += &g(r.frequency);
        for (e, &z0) in job.excitations.iter().zip(z0) {
            match r.ports.iter().find(|p| p.id == e.id) {
                Some(p) => {
                    let PortMetrics {
                        z,
                        gamma,
                        swr,
                        return_loss_db,
                        ..
                    } = metrics::port(p, z0);
                    for x in [z.re, z.im, gamma.re, gamma.im, swr, return_loss_db] {
                        out.push(',');
                        out += &g(x);
                    }
                }
                None => out += ",,,,,,",
            }
        }
        out.push('\n');
    }
    out
}

/// One row per frequency and segment: the element, the segment centre and the current.
pub fn currents(mesh: &Mesh, results: &[FrequencyResult]) -> String {
    let mut out = String::from(
        "frequency_hz,element,segment,x_m,y_m,z_m,current_re,current_im,current_abs\n",
    );
    for r in results {
        let Some(cur) = &r.currents else { continue };
        for (i, (s, c)) in mesh.segments.iter().zip(cur).enumerate() {
            let [x, y, z] = s.center();
            let _ = writeln!(
                out,
                "{},{},{},{},{},{},{},{},{}",
                g(r.frequency),
                mesh.elements[s.element].id,
                i + 1,
                g(x),
                g(y),
                g(z),
                g(c.re),
                g(c.im),
                g(c.abs())
            );
        }
    }
    out
}

/// One row per frequency and direction: r E_theta and r E_phi in volts, for
/// the design's own excitation (not normalized; gain is derived in M3).
pub fn far_field(results: &[FrequencyResult]) -> String {
    let mut out =
        String::from("frequency_hz,theta_deg,phi_deg,e_theta_re,e_theta_im,e_phi_re,e_phi_im\n");
    for r in results {
        let Some(ff) = &r.far_field else { continue };
        for p in ff {
            let _ = writeln!(
                out,
                "{},{},{},{},{},{},{}",
                g(r.frequency),
                p.theta.to_degrees(),
                p.phi.to_degrees(),
                g(p.e_theta.re),
                g(p.e_theta.im),
                g(p.e_phi.re),
                g(p.e_phi.im)
            );
        }
    }
    out
}
