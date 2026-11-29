// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! necpp (nec2++) as a cross-check engine for the validation suite
//! (spec section 6.4).
//!
//! necpp is an independent C++ implementation of NEC-2. It is never shipped:
//! `scripts/build-necpp.sh` builds it from a pinned upstream tag into
//! `target/necpp/`. It runs one process per job on the same deck the nec2c
//! engine uses, and its 5-digit text tables are parsed. That precision is
//! enough to cross-check impedance and gain, not for convergence work.
//! Segment currents are not read.

use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};
use sommerfeld_engine::{
    C64, Capabilities, Engine, EngineError, EngineInfo, FarFieldPoint, FrequencyResult, JobControl,
    PortResult, PowerBudget, SolveJob, SolveSummary,
};

use crate::CAPABILITIES;
use crate::deck::{DeckEnd, Frequencies, write_deck};
use crate::parse::parse_output;

/// The environment variable that overrides the necpp location.
pub const NECPP_ENV_VAR: &str = "SOMMERFELD_NECPP";

/// The necpp cross-check engine.
pub struct NecppEngine {
    bin: PathBuf,
    info: EngineInfo,
}

/// The necpp binary: `SOMMERFELD_NECPP`, or `target/necpp/necpp` in a checkout.
pub fn locate_necpp() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os(NECPP_ENV_VAR).map(PathBuf::from)
        && p.is_file()
    {
        return Some(p);
    }
    let exe = std::env::consts::EXE_SUFFIX;
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../target/necpp/necpp{exe}"));
    p.is_file().then_some(p)
}

impl NecppEngine {
    /// An engine using the necpp binary at `bin`.
    pub fn new(bin: &Path) -> Result<Self, EngineError> {
        let bytes =
            std::fs::read(bin).map_err(|e| EngineError::Io(format!("{}: {e}", bin.display())))?;
        let hex: String = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let out = Command::new(bin)
            .arg("-v")
            .output()
            .map_err(|e| EngineError::Io(format!("{}: {e}", bin.display())))?;
        let version = String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .unwrap_or("nec2++")
            .trim()
            .to_string();
        Ok(NecppEngine {
            bin: bin.to_path_buf(),
            info: EngineInfo {
                id: "necpp".into(),
                name: "NEC-2 (necpp, cross-check)".into(),
                version,
                build: format!("sha256:{hex}"),
            },
        })
    }

    /// The engine from [`locate_necpp`], if necpp is built.
    pub fn locate() -> Option<Result<Self, EngineError>> {
        locate_necpp().map(|p| Self::new(&p))
    }
}

impl Engine for NecppEngine {
    fn info(&self) -> EngineInfo {
        self.info.clone()
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            name: "NEC-2 (necpp)",
            ..CAPABILITIES
        }
    }

    fn solve(&self, job: &SolveJob, ctl: &JobControl<'_>) -> Result<SolveSummary, EngineError> {
        let dir = tempfile::tempdir().map_err(|e| EngineError::Io(e.to_string()))?;
        let deck = write_deck(
            job,
            Frequencies::List(&job.frequencies),
            DeckEnd::En,
            &["Sommerfeld cross-check".into()],
        );
        std::fs::write(dir.path().join("in.nec"), deck)
            .map_err(|e| EngineError::Io(e.to_string()))?;
        let out = Command::new(&self.bin)
            .current_dir(dir.path())
            .args(["-iin.nec", "-oout.txt"])
            .output()
            .map_err(|e| EngineError::Io(format!("{}: {e}", self.bin.display())))?;
        let text = std::fs::read_to_string(dir.path().join("out.txt")).unwrap_or_default();
        if !out.status.success() {
            return Err(EngineError::Failed {
                frequency: None,
                message: format!(
                    "necpp failed: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ),
            });
        }
        let raw = parse_output(&text);
        if raw.len() != job.frequencies.len() {
            return Err(EngineError::Failed {
                frequency: None,
                message: format!(
                    "necpp gave {} frequencies for {}",
                    raw.len(),
                    job.frequencies.len()
                ),
            });
        }
        let mut solved = 0;
        for (f, r) in job.frequencies.iter().zip(raw) {
            if ctl.is_cancelled() {
                break;
            }
            let ports = r
                .ports
                .iter()
                .filter_map(|p| {
                    let e = job
                        .excitations
                        .iter()
                        .find(|e| e.segment + 1 == p.segment as usize)?;
                    Some(PortResult {
                        id: e.id.clone(),
                        voltage: C64::new(p.voltage.0, p.voltage.1),
                        current: C64::new(p.current.0, p.current.1),
                    })
                })
                .collect();
            let far_field = job.outputs.far_field.map(|_| {
                r.far_field
                    .iter()
                    .map(|p| FarFieldPoint {
                        theta: p.theta_deg.to_radians(),
                        phi: p.phi_deg.to_radians(),
                        e_theta: C64::from_polar(p.e_theta.0, p.e_theta.1.to_radians()),
                        e_phi: C64::from_polar(p.e_phi.0, p.e_phi.1.to_radians()),
                    })
                    .collect()
            });
            ctl.emit(FrequencyResult {
                frequency: *f,
                ports,
                currents: None,
                far_field,
                power: PowerBudget {
                    input: r.power.0,
                    structure_loss: r.power.1,
                    network_loss: r.power.2,
                },
            });
            solved += 1;
        }
        Ok(SolveSummary {
            engine: self.info.clone(),
            solved,
            cancelled: ctl.is_cancelled(),
        })
    }
}
