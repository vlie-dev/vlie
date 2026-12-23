// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Failure artifacts: the files `corpus check` saves for a unit whose tree
//! fails a check, so the difference can be investigated without a re-run
//! (`REQ-8938`).

use std::path::Path;

use anyhow::{Context, Result};

use crate::corpus::check_common::{CorpusProject, SourceUnit};

/// Brings the unit's files under `dir` in line with its final result: saves
/// the unit's source, the text its tree reconstructs (only when the round trip
/// failed), and the failure messages when `failures` is not empty, and removes
/// the files of an earlier run when the unit now passes.
pub(super) fn record(
    dir: &Path,
    project: &CorpusProject,
    unit: &SourceUnit,
    reconstructed: Option<&str>,
    failures: &[String],
) -> Result<()> {
    let stem = file_stem(&project.path, &unit.name);
    let path = |suffix: &str| dir.join(format!("{stem}.{suffix}"));
    let write = |suffix: &str, text: &str| -> Result<()> {
        let path = path(suffix);
        std::fs::write(&path, text)
            .with_context(|| format!("failed to write failure artifact {}", path.display()))
    };
    let remove = |suffix: &str| -> Result<()> {
        let path = path(suffix);
        match std::fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error)
                .with_context(|| format!("failed to remove failure artifact {}", path.display())),
            _ => Ok(()),
        }
    };
    if failures.is_empty() {
        return ["source", "reconstructed", "failures.txt"]
            .into_iter()
            .try_for_each(remove);
    }
    std::fs::create_dir_all(dir)
        .with_context(|| format!("failed to create failures directory {}", dir.display()))?;
    write("source", &unit.source)?;
    match reconstructed {
        Some(text) => write("reconstructed", text)?,
        None => remove("reconstructed")?,
    }
    write("failures.txt", &failures.join("\n"))
}

/// A file name unique to the project and unit: every character outside
/// `[A-Za-z0-9._-]` becomes `_`, and a hash of the exact names keeps two
/// names that sanitize alike apart.
fn file_stem(project_path: &str, unit_name: &str) -> String {
    let readable: String = format!("{project_path}__{unit_name}")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut hash = rustc_hash::FxHasher::default();
    std::hash::Hash::hash(&(project_path, unit_name), &mut hash);
    let hash = std::hash::Hasher::finish(&hash);
    // Keep the name well under common 255-byte file name limits.
    let tail_start = readable.len().saturating_sub(120);
    let tail_start = (tail_start..=readable.len())
        .find(|&i| readable.is_char_boundary(i))
        .unwrap_or(readable.len());
    format!("{}-{hash:016x}", &readable[tail_start..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_common::Language;

    fn fixture() -> (CorpusProject, SourceUnit) {
        let unit = SourceUnit {
            name: "dir/A.kt".to_string(),
            source: "fun a() {}".to_string(),
            language: Language::Kotlin,
        };
        let project = CorpusProject {
            path: "kotlin/box/a.kt".to_string(),
            language: Language::Kotlin,
            units: Vec::new(),
            skipped_reason: None,
        };
        (project, unit)
    }

    fn read(
        dir: &Path,
        project: &CorpusProject,
        unit: &SourceUnit,
        suffix: &str,
    ) -> Option<String> {
        let stem = file_stem(&project.path, &unit.name);
        std::fs::read_to_string(dir.join(format!("{stem}.{suffix}"))).ok()
    }

    #[test]
    fn saves_source_reconstruction_and_failures() {
        let dir = tempfile::tempdir().unwrap();
        let (project, unit) = fixture();
        let failures = ["first diff at byte 9".to_string(), "CONTIG x".to_string()];
        record(dir.path(), &project, &unit, Some("fun a() {"), &failures).unwrap();
        let read = |suffix| read(dir.path(), &project, &unit, suffix);
        assert_eq!(read("source").as_deref(), Some("fun a() {}"));
        assert_eq!(read("reconstructed").as_deref(), Some("fun a() {"));
        assert_eq!(
            read("failures.txt").as_deref(),
            Some("first diff at byte 9\nCONTIG x")
        );
    }

    #[test]
    fn a_later_structural_only_failure_drops_the_stale_reconstruction() {
        let dir = tempfile::tempdir().unwrap();
        let (project, unit) = fixture();
        record(
            dir.path(),
            &project,
            &unit,
            Some("x"),
            &["first diff".to_string()],
        )
        .unwrap();
        record(dir.path(), &project, &unit, None, &["CONTIG x".to_string()]).unwrap();
        assert_eq!(read(dir.path(), &project, &unit, "reconstructed"), None);
        assert_eq!(
            read(dir.path(), &project, &unit, "failures.txt").as_deref(),
            Some("CONTIG x")
        );
    }

    #[test]
    fn a_unit_that_passes_again_loses_its_files() {
        let dir = tempfile::tempdir().unwrap();
        let (project, unit) = fixture();
        record(
            dir.path(),
            &project,
            &unit,
            Some("x"),
            &["first diff".to_string()],
        )
        .unwrap();
        record(dir.path(), &project, &unit, None, &[]).unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_passing_unit_creates_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("failures");
        let (project, unit) = fixture();
        record(&target, &project, &unit, None, &[]).unwrap();
        assert!(!target.exists());
    }

    #[test]
    fn names_that_sanitize_alike_stay_apart() {
        assert_ne!(file_stem("a/b", "c"), file_stem("a_b", "c"));
        assert!(file_stem("a/b", "c").starts_with("a_b__c-"));
    }

    #[test]
    fn long_names_stay_within_file_name_limits() {
        let long = "d/".repeat(300);
        assert!(file_stem(&long, "A.java").len() < 200);
    }
}
