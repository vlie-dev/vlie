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
pub(crate) struct CachedRun {
    pub(crate) exit_code: i32,
    /// The source lines the engine reported analyzing.
    pub(crate) lines: u64,
    /// The errors.
    pub(crate) diagnostics: Vec<DiagnosticRecord>,
    /// How many diagnostics of each severity the check found. A result without
    /// them doesn't load, so its project is checked again.
    pub(crate) severities: SeverityCounts,
    /// How long the measured check took. A hit keeps it, because the next
    /// run's schedule reads each project's last duration.
    pub(crate) duration_secs: f64,
    /// The measured check's peak resident set, or 0 when unknown. A hit keeps
    /// it, because it bounds how many projects the next run checks at once.
    pub(crate) peak_rss_bytes: u64,
}

/// A digest of the content of `binary` and of the engine beside it, or `None`
/// when either can't be read. One run checks every project with the same two
/// files, so it computes this once.
pub(crate) fn binaries_digest(binary: &Path) -> Option<String> {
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
pub(crate) fn key(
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
    std::fs::read(baseline)
        .unwrap_or_default()
        .hash(&mut hasher);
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
        std::fs::write(engine_beside(&binary), "engine").unwrap();
        let baseline = dir.path().join("baseline.json");
        std::fs::write(&baseline, "{}").unwrap();
        std::fs::write(
            dir.path().join(super::super::download::REVISION_FILE),
            "a\n",
        )
        .unwrap();
        (dir, binary, baseline)
    }

    /// REQ-7033: a stored result gives the counts by severity back, and one
    /// without them is no result.
    #[test]
    fn a_result_without_counts_by_severity_is_not_reused() {
        let root = tempfile::tempdir().unwrap();
        let severities = SeverityCounts {
            error: 1,
            warning: 40,
            information: 0,
            hint: 2,
        };
        let run = CachedRun {
            exit_code: 0,
            lines: 9,
            diagnostics: Vec::new(),
            severities,
            duration_secs: 1.0,
            peak_rss_bytes: 0,
        };
        store(root.path(), "k", &run).unwrap();
        let loaded = load(root.path(), "k").unwrap();
        assert_eq!(loaded.severities, severities);

        let mut older = serde_json::to_value(&run).unwrap();
        older.as_object_mut().unwrap().remove("severities");
        std::fs::write(path(root.path(), "k"), older.to_string()).unwrap();
        assert!(load(root.path(), "k").is_none());
    }

    /// The key of the project in `dir` checked with `binary`.
    fn key(
        binary: &Path,
        dir: &Path,
        baseline: &Path,
        name: &str,
        environment: Option<&Environment>,
    ) -> Option<String> {
        super::key(&binaries_digest(binary)?, dir, baseline, name, environment)
    }

    /// A project whose revision is unknown has no identity, so it misses.
    #[test]
    fn the_key_follows_the_revision_and_misses_without_it() {
        let (dir, binary, baseline) = inputs();
        let a = env("m1", "jdk21");
        let key = || key(&binary, dir.path(), &baseline, "p", Some(&a));
        let before = key();
        assert!(before.is_some());
        let revision = dir.path().join(super::super::download::REVISION_FILE);
        std::fs::write(&revision, "b\n").unwrap();
        assert_ne!(key(), before);
        std::fs::remove_file(revision).unwrap();
        assert_eq!(key(), None);
    }

    fn engine_beside(binary: &Path) -> PathBuf {
        binary.with_file_name(format!("vlied{}", std::env::consts::EXE_SUFFIX))
    }

    /// A change to the engine alone changes the answer.
    #[test]
    fn the_key_follows_the_engine_and_misses_without_it() {
        let (dir, binary, baseline) = inputs();
        let a = env("m1", "jdk21");
        let key = || key(&binary, dir.path(), &baseline, "p", Some(&a));
        let before = key();
        std::fs::write(engine_beside(&binary), "another engine").unwrap();
        assert_ne!(key(), before);
        std::fs::remove_file(engine_beside(&binary)).unwrap();
        assert_eq!(key(), None);
    }

    /// A linked `vlie` runs the engine beside its target, so that one is the
    /// key's.
    #[cfg(unix)]
    #[test]
    fn the_key_follows_the_engine_beside_a_links_target() {
        let (dir, binary, baseline) = inputs();
        let links = tempfile::tempdir().unwrap();
        let link = links.path().join("vlie");
        std::os::unix::fs::symlink(&binary, &link).unwrap();
        let a = env("m1", "jdk21");
        let key = || key(&link, dir.path(), &baseline, "p", Some(&a));
        let before = key();
        assert!(before.is_some());
        std::fs::write(engine_beside(&binary), "another engine").unwrap();
        assert_ne!(key(), before);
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

    /// A changed classpath or catalog build configuration invalidates an
    /// earlier result, even if the serialized model length does not change.
    #[test]
    fn the_key_follows_the_model_and_build_properties() {
        let (dir, binary, baseline) = inputs();
        let a = env("m1", "jdk21");
        let key = || key(&binary, dir.path(), &baseline, "p", Some(&a));
        let model = dir.path().join(".vlie/project.json");
        let stamp = super::super::sync::stamp_path(dir.path());
        std::fs::create_dir_all(model.parent().unwrap()).unwrap();
        std::fs::write(&model, "model-a").unwrap();
        std::fs::write(&stamp, "properties-a").unwrap();
        let before = key();
        assert!(before.is_some());
        std::fs::write(&model, "model-b").unwrap();
        assert_ne!(key(), before);
        std::fs::write(&model, "model-a").unwrap();
        assert_eq!(key(), before);
        std::fs::write(&stamp, "properties-b").unwrap();
        assert_ne!(key(), before);
    }

    /// The same inputs under different cache roots measure the same thing.
    #[test]
    fn the_key_ignores_the_cache_root() {
        let (one, binary, baseline) = inputs();
        let (two, ..) = inputs();
        let a = env("m1", "jdk21");
        assert_eq!(
            key(&binary, one.path(), &baseline, "p", Some(&a)),
            key(&binary, two.path(), &baseline, "p", Some(&a))
        );
    }
}
