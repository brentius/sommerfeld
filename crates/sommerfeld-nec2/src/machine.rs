// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Parsing the full-precision `@SFD` lines that patch 0003 adds to nec2c's
//! server-mode output (see `third_party/nec2c/SOMMERFELD.md`).
//!
//! ```text
//! @SFD FREQ hz
//! @SFD PORT tag seg v_re v_im i_re i_im      one per source
//! @SFD CUR seg re im                         one per segment, unless PT -1
//! @SFD POWER input structure_loss network_loss
//! @SFD FF theta_deg phi_deg eth_re eth_im eph_re eph_im
//! ```
//!
//! Only raw values are read. Each FREQ line starts a new frequency.

use sommerfeld_engine::{C64, FarFieldPoint, FrequencyResult, PortResult, PowerBudget, SolveJob};

/// A problem with nec2c's output.
#[derive(Debug, Clone, PartialEq)]
pub struct ParseError(pub String);

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "unexpected nec2c output: {}", self.0)
    }
}

impl std::error::Error for ParseError {}

fn nums(fields: &[&str], line: &str, n: usize) -> Result<Vec<f64>, ParseError> {
    if fields.len() != n {
        return Err(ParseError(format!("expected {n} values in '{line}'")));
    }
    fields
        .iter()
        .map(|f| {
            f.parse::<f64>()
                .map_err(|_| ParseError(format!("'{f}' is not a number in '{line}'")))
        })
        .collect()
}

/// Parse the `@SFD` lines of one job's output into one result per frequency,
/// checking them against `job` (port count, segment count, requested outputs).
pub fn parse(text: &str, job: &SolveJob) -> Result<Vec<FrequencyResult>, ParseError> {
    let n_seg = job.segment_count();
    let mut out: Vec<FrequencyResult> = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("@SFD ") else {
            continue;
        };
        let f: Vec<&str> = rest.split_whitespace().collect();
        let Some((&kind, vals)) = f.split_first() else {
            continue;
        };
        if kind == "FREQ" {
            let v = nums(vals, line, 1)?;
            out.push(FrequencyResult {
                frequency: v[0],
                ports: Vec::new(),
                currents: job.outputs.currents.then(Vec::new),
                far_field: job.outputs.far_field.map(|_| Vec::new()),
                power: PowerBudget::default(),
            });
            continue;
        }
        let Some(cur) = out.last_mut() else {
            return Err(ParseError(format!("'{line}' before any FREQ line")));
        };
        match kind {
            "PORT" => {
                let v = nums(vals, line, 6)?;
                let seg = v[1] as usize;
                let id = job
                    .excitations
                    .iter()
                    .find(|e| e.segment + 1 == seg)
                    .map(|e| e.id.clone())
                    .ok_or_else(|| {
                        ParseError(format!("a port on segment {seg}, which has no source"))
                    })?;
                cur.ports.push(PortResult {
                    id,
                    voltage: C64::new(v[2], v[3]),
                    current: C64::new(v[4], v[5]),
                });
            }
            "CUR" => {
                let v = nums(vals, line, 3)?;
                if let Some(c) = cur.currents.as_mut() {
                    if v[0] as usize != c.len() + 1 {
                        return Err(ParseError(format!(
                            "segment currents out of order at '{line}'"
                        )));
                    }
                    c.push(C64::new(v[1], v[2]));
                }
            }
            "POWER" => {
                let v = nums(vals, line, 3)?;
                cur.power = PowerBudget {
                    input: v[0],
                    structure_loss: v[1],
                    network_loss: v[2],
                };
            }
            "FF" => {
                let v = nums(vals, line, 6)?;
                if let Some(ff) = cur.far_field.as_mut() {
                    ff.push(FarFieldPoint {
                        theta: v[0].to_radians(),
                        phi: v[1].to_radians(),
                        e_theta: C64::new(v[2], v[3]),
                        e_phi: C64::new(v[4], v[5]),
                    });
                }
            }
            _ => return Err(ParseError(format!("unknown record '{kind}'"))),
        }
    }
    for r in &out {
        if r.ports.len() != job.excitations.len() {
            return Err(ParseError(format!(
                "{} port results at {} Hz for {} sources",
                r.ports.len(),
                r.frequency,
                job.excitations.len()
            )));
        }
        if let Some(c) = &r.currents
            && c.len() != n_seg
        {
            return Err(ParseError(format!(
                "{} segment currents for {n_seg} segments",
                c.len()
            )));
        }
        if r.far_field.as_ref().is_some_and(Vec::is_empty) {
            return Err(ParseError("no far-field points".into()));
        }
    }
    Ok(out)
}
