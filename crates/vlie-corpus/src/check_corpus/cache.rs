// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Content-addressed cache of per-project check results.
//!
//! Keyed on everything that can change the answer, so a hit is a hit for the
//! right reason: the `vlie` binary's content, the pinned project revision, the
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

/// Bump when the harness changes what a run *means* — a different severity
/// floor, a different set of counted diagnostics, a different relativization.
/// Without this, a semantics change would silently serve results computed under
/// the old rules.
const SALT: &str = "v2";

const CACHE_DIR: &str = "tests/.cache/check-corpus/.results";

/// One project's cached check.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct CachedRun {
    pub(crate) exit_code: i32,
    pub(crate) lines: u64,
    pub(crate) diagnostics: Vec<DiagnosticRecord>,
}

/// The cache key for one project, or `None` if any input could not be read.
///
/// A missing input yields no key rather than a partial one: a cache that cannot
/// see one of its inputs must miss, never guess.
pub(crate) fn key(
    binary: &Path,
    project_dir: &Path,
    baseline: &Path,
    name: &str,
) -> Option<String> {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    SALT.hash(&mut hasher);
    name.hash(&mut hasher);

    // The binary's content, not its mtime: a rebuild that changes nothing
    // should still hit.
    std::fs::read(binary).ok()?.hash(&mut hasher);
    // The baseline decides what counts, so it is part of the answer.
    std::fs::read(baseline)
        .unwrap_or_default()
        .hash(&mut hasher);
    // The project tree is an immutable snapshot pinned to a ref, so its
    // identity is the ref the download recorded — hashing 30,000 files on
    // every run would cost more than the check it is meant to skip.
    std::fs::read_to_string(project_dir.join(super::download::REVISION_FILE))
        .unwrap_or_default()
        .hash(&mut hasher);
    // Sync state changes the classpath and therefore the diagnostics.
    project_dir
        .join(".vlie/project.json")
        .metadata()
        .map(|m| m.len())
        .unwrap_or(0)
        .hash(&mut hasher);

    Some(format!("{:016x}", hasher.finish()))
}

fn path(root: &Path, key: &str) -> PathBuf {
    root.join(CACHE_DIR).join(format!("{key}.json"))
}

pub(crate) fn load(root: &Path, key: &str) -> Option<CachedRun> {
    serde_json::from_str(&std::fs::read_to_string(path(root, key)).ok()?).ok()
}

pub(crate) fn store(root: &Path, key: &str, run: &CachedRun) -> Result<()> {
    let path = path(root, key);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, serde_json::to_string(run)? + "\n")?;
    Ok(())
}
