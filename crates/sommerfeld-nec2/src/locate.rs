// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! Finding the nec2c binary.
//!
//! Search order:
//! 1. the `SOMMERFELD_NEC2C` environment variable (a path to the binary);
//! 2. next to the running executable, as `nec2c` or as the Tauri sidecar name
//!    `nec2c-<target triple>` (spec section 4.1);
//! 3. in a development checkout, `target/nec2c/` at the workspace root, where
//!    `make -f third_party/nec2c/sommerfeld.mk` puts it.

use std::env;
use std::fmt;
use std::path::{Path, PathBuf};

/// The environment variable that overrides the nec2c location.
pub const ENV_VAR: &str = "SOMMERFELD_NEC2C";

const EXE: &str = env::consts::EXE_SUFFIX;

/// nec2c could not be found.
#[derive(Debug)]
pub struct LocateError {
    /// Every path that was tried, in order.
    pub tried: Vec<PathBuf>,
}

impl fmt::Display for LocateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "nec2c was not found. Tried:")?;
        for p in &self.tried {
            writeln!(f, "  {}", p.display())?;
        }
        write!(
            f,
            "Build it with `make -f third_party/nec2c/sommerfeld.mk`, or set {ENV_VAR}."
        )
    }
}

impl std::error::Error for LocateError {}

/// Returns the path of the nec2c binary to use.
pub fn locate_nec2c() -> Result<PathBuf, LocateError> {
    let mut tried = Vec::new();

    if let Some(p) = env::var_os(ENV_VAR) {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Ok(p);
        }
        tried.push(p);
    }

    let mut candidates = Vec::new();
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join(format!("nec2c{EXE}")));
        candidates.push(dir.join(format!("nec2c-{}{EXE}", target_triple())));
        // `cargo run` and `cargo test` put executables in target/<profile>/
        // (or target/<profile>/examples/ and deps/); look for target/nec2c/.
        for anc in dir.ancestors().take(4) {
            if anc.file_name().is_some_and(|n| n == "target") {
                candidates.push(anc.join("nec2c").join(format!("nec2c{EXE}")));
            }
        }
    }
    let workspace_target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/nec2c");
    candidates.push(workspace_target.join(format!("nec2c{EXE}")));

    for c in candidates {
        if c.is_file() {
            return Ok(c);
        }
        tried.push(c);
    }
    Err(LocateError { tried })
}

/// The target triple used in the sidecar file name.
fn target_triple() -> String {
    let arch = env::consts::ARCH;
    match env::consts::OS {
        "windows" => format!("{arch}-pc-windows-msvc"),
        "macos" => format!("{arch}-apple-darwin"),
        "linux" => format!("{arch}-unknown-linux-gnu"),
        other => format!("{arch}-unknown-{other}"),
    }
}
