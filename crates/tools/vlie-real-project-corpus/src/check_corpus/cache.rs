// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Content-addressed cache of per-project check results.
//!
//! Keyed on everything that can change the answer, so a hit is a hit for the
//! right reason: the content of the `vlie` binary and of its engine `vlied`, the pinned project revision, the
//! baseline, and a salt that invalidates the lot when the harness's own
//! semantics change.
//!
//! This deliberately does **not** help the main gate — the binary hash changes
//! on every code commit, which is exactly when the gate runs. What it makes free
//! is everything around it: re-running after a docs-only or test-only change,
//! re-checking a suspected flake, iterating on the harness itself, and
//! `--update-baseline` immediately after a comparison run. It turns "have I
//! already run this?" into a question with an instant answer.

use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::DiagnosticRecord;
use super::artifact::SeverityCounts;
use super::environment::Environment;

/// Bump when the harness changes what a run *means* — a different severity
/// floor, a different set of counted diagnostics, a different relativization,
/// or another field of [`CachedRun`].
/// Without this, a semantics change would silently serve results computed under
/// the old rules.
const SALT: &str = "v7";

const CACHE_DIR: &str = "tests/.cache/check-corpus/.results";

/// What one project's check measured. Only a check that ran to its end is
/// stored.
#[derive(Debug, Serialize, Deserialize)]
pub struct CachedRun {
    pub exit_code: i32,
    /// The source lines the engine reported analyzing.
    pub lines: u64,
    /// The errors.
    pub diagnostics: Vec<DiagnosticRecord>,
    /// How many diagnostics of each severity the check found. A result without
    /// them doesn't load, so its project is checked again.
    pub severities: SeverityCounts,
    /// How long the measured check took. A hit keeps it, because the next
    /// run's schedule reads each project's last duration.
    pub duration_secs: f64,
    /// The measured check's peak resident set, or 0 when unknown. A hit keeps
    /// it, because it bounds how many projects the next run checks at once.
    pub peak_rss_bytes: u64,
}

/// A digest of the content of `binary` and of the engine beside it, or `None`
/// when either can't be read. One run checks every project with the same two
/// files, so it computes this once.
pub fn binaries_digest(binary: &Path) -> Option<String> {
    // Content, not mtime: a rebuild that changes nothing should still hit. The
    // analysis is the engine's, which `vlie` looks for beside the file a link
    // leads to on Unix.
    let client = if cfg!(unix) {
        std::fs::canonicalize(binary).ok()?
    } else {
        binary.to_owned()
    };
    let engine = client.with_file_name(format!("vlied{}", std::env::consts::EXE_SUFFIX));
    let mut hasher = xxhash_rust::xxh3::Xxh3::new();
    for file in [client, engine] {
        let bytes = std::fs::read(file).ok()?;
        hasher.update(&(bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
    }
    Some(format!("{:032x}", hasher.digest128()))
}

/// The cache key for one project checked with the binaries [`binaries_digest`]
/// names, or `None` if any input could not be read.
///
/// A missing input yields no key rather than a partial one: a cache that cannot
/// see one of its inputs must miss, never guess. The measuring environment is
/// such an input: another machine or JDK resolves another classpath, so an
/// unknown environment never reuses a result (`REQ-3761`).
pub fn key(
    binaries: &str,
    project_dir: &Path,
    baseline: &Path,
    name: &str,
    environment: Option<&Environment>,
) -> Option<String> {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    SALT.hash(&mut hasher);
    name.hash(&mut hasher);
    environment?.digest().hash(&mut hasher);

    binaries.hash(&mut hasher);
    // The baseline decides what counts, so it is part of the answer.
    let baseline_content = match std::fs::read(baseline) {
        Ok(content) => Some(content),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return None,
    };
    baseline_content.hash(&mut hasher);
    // The project tree is an immutable snapshot pinned to a ref, so its
    // identity is the ref the download recorded — hashing 30,000 files on
    // every run would cost more than the check it is meant to skip.
    std::fs::read_to_string(project_dir.join(super::download::REVISION_FILE))
        .ok()?
        .hash(&mut hasher);
    // Sync state and catalog build properties can change the classpath or
    // generated sources even when the model has the same byte length.
    for input in [
        project_dir.join(".vlie/project.json"),
        super::sync::stamp_path(project_dir),
    ] {
        let content = match std::fs::read(input) {
            Ok(content) => Some(content),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return None,
        };
        content.hash(&mut hasher);
    }

    Some(format!("{:016x}", hasher.finish()))
}

pub fn path(root: &Path, key: &str) -> PathBuf {
    root.join(CACHE_DIR).join(format!("{key}.json"))
}

pub fn load(root: &Path, key: &str) -> Option<CachedRun> {
    serde_json::from_str(&std::fs::read_to_string(path(root, key)).ok()?).ok()
}

pub fn store(root: &Path, key: &str, run: &CachedRun) -> Result<()> {
    let path = path(root, key);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, serde_json::to_string(run)? + "\n")?;
    Ok(())
}
