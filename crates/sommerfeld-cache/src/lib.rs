// SPDX-License-Identifier: MPL-2.0
// SPDX-FileCopyrightText: 2026 The Sommerfeld contributors

//! The content-addressed results cache (spec section 11).
//!
//! One entry per (job, frequency, engine build): the key is a SHA-256 of the
//! MessagePack encoding of the job without its frequency list, the frequency
//! and the engine's [`EngineInfo`]. A sweep that shares frequencies with an
//! earlier one, or an undo back to an earlier design, therefore reuses
//! results point by point. Entries are MessagePack files in
//! `.sommerfeld/cache/` next to the project. The format is internal: a
//! format-version byte in the key makes old entries simply miss.

use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::{Digest, Sha256};
use sommerfeld_engine::{EngineInfo, FrequencyResult, JobGround, OutputRequest, SolveJob};

/// Bump when the cached data's meaning changes, so old entries miss.
const CACHE_FORMAT: u32 = 1;

/// A results cache in a directory.
#[derive(Clone, Debug)]
pub struct Cache {
    dir: PathBuf,
}

#[derive(Serialize)]
struct KeyInput<'a> {
    format: u32,
    engine: &'a EngineInfo,
    wires: &'a [sommerfeld_engine::JobWire],
    ground: &'a JobGround,
    excitations: &'a [sommerfeld_engine::Excitation],
    loads: &'a [sommerfeld_engine::JobLoad],
    tlines: &'a [sommerfeld_engine::JobTline],
    outputs: &'a OutputRequest,
    frequency: f64,
}

/// The cache key for `job` at `frequency` on `engine`, as 64 hex digits.
pub fn key(job: &SolveJob, frequency: f64, engine: &EngineInfo) -> String {
    let input = KeyInput {
        format: CACHE_FORMAT,
        engine,
        wires: &job.wires,
        ground: &job.ground,
        excitations: &job.excitations,
        loads: &job.loads,
        tlines: &job.tlines,
        outputs: &job.outputs,
        frequency,
    };
    let bytes = rmp_serde::to_vec(&input).expect("job serializes");
    Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A hash of a whole job (all frequencies), for provenance.
pub fn job_hash(job: &SolveJob) -> String {
    let bytes = rmp_serde::to_vec(job).expect("job serializes");
    Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl Cache {
    /// The cache for the project containing `design_file`:
    /// `<its directory>/.sommerfeld/cache`.
    pub fn for_design(design_file: &Path) -> io::Result<Cache> {
        let dir = design_file
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .join(".sommerfeld")
            .join("cache");
        Cache::open(dir)
    }

    /// A cache in `dir`, created if needed. The directory gets a `.gitignore`
    /// so the cache is never committed.
    pub fn open(dir: impl Into<PathBuf>) -> io::Result<Cache> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir)?;
        let ignore = dir.join(".gitignore");
        if !ignore.exists() {
            std::fs::write(
                &ignore,
                "# Sommerfeld results cache: safe to delete, rebuilt on demand.\n*\n",
            )?;
        }
        Ok(Cache { dir })
    }

    /// The directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self, key: &str) -> PathBuf {
        self.dir.join(&key[..2]).join(format!("{key}.msgpack"))
    }

    /// The cached result for `key`, if any. Unreadable entries count as misses.
    pub fn get(&self, key: &str) -> Option<FrequencyResult> {
        let bytes = std::fs::read(self.path(key)).ok()?;
        rmp_serde::from_slice(&bytes).ok()
    }

    /// Store `result` under `key`, atomically (written to a temporary file, then renamed).
    pub fn put(&self, key: &str, result: &FrequencyResult) -> io::Result<()> {
        let path = self.path(key);
        let parent = path.parent().expect("has a parent");
        std::fs::create_dir_all(parent)?;
        let bytes = rmp_serde::to_vec(result).map_err(io::Error::other)?;
        let tmp = parent.join(format!(".{key}.{}.tmp", std::process::id()));
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, &path).or_else(|e| {
            // Another process may have written the same entry first.
            let _ = std::fs::remove_file(&tmp);
            if path.exists() { Ok(()) } else { Err(e) }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sommerfeld_engine::{C64, Excitation, JobWire, PortResult, PowerBudget};

    fn job() -> SolveJob {
        SolveJob {
            wires: vec![JobWire {
                tag: 1,
                start: [0.0, 0.0, -0.25],
                end: [0.0, 0.0, 0.25],
                segments: 11,
                radius: 1e-3,
            }],
            ground: JobGround::FreeSpace,
            excitations: vec![Excitation {
                id: "p".into(),
                segment: 5,
                voltage: C64::ONE,
            }],
            loads: vec![],
            tlines: vec![],
            frequencies: vec![1e8, 2e8],
            outputs: OutputRequest::default(),
        }
    }

    fn engine() -> EngineInfo {
        EngineInfo {
            id: "x".into(),
            name: "x".into(),
            version: "1".into(),
            build: "b".into(),
        }
    }

    #[test]
    fn keys_depend_on_frequency_geometry_and_engine_only() {
        let j = job();
        let k = key(&j, 1e8, &engine());
        // The frequency list itself is not part of the key.
        assert_eq!(k, key(&j.at(vec![1e8]), 1e8, &engine()));
        assert_ne!(k, key(&j, 2e8, &engine()));
        let mut moved = j.clone();
        moved.wires[0].radius = 1.1e-3;
        assert_ne!(k, key(&moved, 1e8, &engine()));
        let mut other = engine();
        other.build = "c".into();
        assert_ne!(k, key(&j, 1e8, &other));
        assert_eq!(k.len(), 64);
    }

    #[test]
    fn round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::open(dir.path().join("c")).unwrap();
        let r = FrequencyResult {
            frequency: 1e8,
            ports: vec![PortResult {
                id: "p".into(),
                voltage: C64::ONE,
                current: C64::new(0.01, -0.002),
            }],
            currents: None,
            far_field: None,
            power: PowerBudget {
                input: 0.005,
                structure_loss: 0.0,
                network_loss: 0.0,
            },
        };
        let k = key(&job(), 1e8, &engine());
        assert!(cache.get(&k).is_none());
        cache.put(&k, &r).unwrap();
        assert_eq!(cache.get(&k), Some(r.clone()));
        assert!(dir.path().join("c/.gitignore").exists());

        // A damaged entry reads as a miss, and the next solve replaces it.
        std::fs::write(cache.path(&k), b"not msgpack").unwrap();
        assert!(cache.get(&k).is_none());
        cache.put(&k, &r).unwrap();
        assert_eq!(cache.get(&k), Some(r));
    }
}
