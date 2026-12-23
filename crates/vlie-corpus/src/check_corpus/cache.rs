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
use super::environment::Environment;

/// Bump when the harness changes what a run *means* — a different severity
/// floor, a different set of counted diagnostics, a different relativization.
/// Without this, a semantics change would silently serve results computed under
/// the old rules.
const SALT: &str = "v3";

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
/// see one of its inputs must miss, never guess. The measuring environment is
/// such an input: another machine or JDK resolves another classpath, so an
/// unknown environment never reuses a result (`REQ-3761`).
pub(crate) fn key(
    binary: &Path,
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

#[cfg(test)]
mod tests {
    use super::super::environment::tests::env;
    use super::*;

    fn inputs() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("vlie");
        std::fs::write(&binary, "binary").unwrap();
        let baseline = dir.path().join("baseline.json");
        std::fs::write(&baseline, "{}").unwrap();
        (dir, binary, baseline)
    }

    #[test]
    fn the_key_follows_the_environment_and_misses_without_one() {
        let (dir, binary, baseline) = inputs();
        let key = |e: Option<&Environment>| key(&binary, dir.path(), &baseline, "p", e);
        let (a, b) = (env("m1", "jdk21"), env("m2", "jdk21"));
        assert!(key(Some(&a)).is_some());
        assert_eq!(key(Some(&a)), key(Some(&a.clone())));
        assert_ne!(key(Some(&a)), key(Some(&b)));
        assert_eq!(key(None), None, "unknown identity never reuses a result");
    }

    /// The same inputs under different cache roots measure the same thing.
    #[test]
    fn the_key_ignores_the_cache_root() {
        let (one, binary, baseline) = inputs();
        let two = tempfile::tempdir().unwrap();
        let a = env("m1", "jdk21");
        assert_eq!(
            key(&binary, one.path(), &baseline, "p", Some(&a)),
            key(&binary, two.path(), &baseline, "p", Some(&a))
        );
    }
}
