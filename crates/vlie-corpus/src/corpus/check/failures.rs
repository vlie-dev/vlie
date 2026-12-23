// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Failure artifacts: the files `corpus check` saves for a unit whose tree
//! fails a check, so the difference can be investigated without a re-run
//! (`REQ-8938`).

use std::path::Path;

use anyhow::{Context, Result};

use crate::corpus::check_common::{CorpusProject, SourceUnit};

/// Saves the unit's source, the text its tree reconstructs, and the failure
/// messages under `dir`, in files named after the project and the unit.
///
/// The reconstructed text is `None` when the round trip held. Each call
/// overwrites the files of an earlier run for the same unit.
pub(super) fn save(
    dir: &Path,
    project: &CorpusProject,
    unit: &SourceUnit,
    reconstructed: Option<&str>,
    failures: &[String],
) -> Result<()> {
    std::fs::create_dir_all(dir)
        .with_context(|| format!("failed to create failures directory {}", dir.display()))?;
    let stem = file_stem(&project.path, &unit.name);
    let write = |suffix: &str, text: &str| -> Result<()> {
        let path = dir.join(format!("{stem}.{suffix}"));
        std::fs::write(&path, text)
            .with_context(|| format!("failed to write failure artifact {}", path.display()))
    };
    write("source", &unit.source)?;
    if let Some(text) = reconstructed {
        write("reconstructed", text)?;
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

    #[test]
    fn saves_source_reconstruction_and_failures() {
        let dir = tempfile::tempdir().unwrap();
        let (project, unit) = fixture();
        save(
            dir.path(),
            &project,
            &unit,
            Some("fun a() {"),
            &["first diff at byte 9".to_string(), "CONTIG x".to_string()],
        )
        .unwrap();
        let stem = file_stem(&project.path, &unit.name);
        let read = |suffix: &str| {
            std::fs::read_to_string(dir.path().join(format!("{stem}.{suffix}"))).unwrap()
        };
        assert_eq!(read("source"), "fun a() {}");
        assert_eq!(read("reconstructed"), "fun a() {");
        assert_eq!(read("failures.txt"), "first diff at byte 9\nCONTIG x");
    }

    #[test]
    fn omits_the_reconstruction_when_the_round_trip_held() {
        let dir = tempfile::tempdir().unwrap();
        let (project, unit) = fixture();
        save(dir.path(), &project, &unit, None, &["CONTIG x".to_string()]).unwrap();
        let stem = file_stem(&project.path, &unit.name);
        assert!(dir.path().join(format!("{stem}.source")).is_file());
        assert!(!dir.path().join(format!("{stem}.reconstructed")).exists());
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
