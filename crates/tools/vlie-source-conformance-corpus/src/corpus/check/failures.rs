// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Failure artifacts: the files `corpus check` saves for a unit whose tree
//! fails a check, so the difference can be investigated without a re-run
//! (`REQ-8938`).

use std::io::Write as _;
use std::path::Path;

use anyhow::{Context, Result};

use rustc_hash::FxHashMap;

use super::report::UnitReport;
use crate::corpus::check_common::{CorpusProject, SourceUnit};

/// Brings the unit's files under `dir` in line with its final result: saves
/// the unit's source, the text its tree reconstructs (only when the round trip
/// failed), and the failure messages when `failures` is not empty, and removes
/// the files of an earlier run when the unit now passes.
pub fn record(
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

/// Brings the failure artifacts of each reported unit in line with its final
/// result (`REQ-8938`); a write error is a warning, not a failed check.
pub fn save_all(
    dir: &Path,
    project: &CorpusProject,
    reports: &[UnitReport],
    reconstructed: &FxHashMap<String, String>,
) {
    for report in reports {
        let Some(unit) = project.units.iter().find(|u| u.name == report.name) else {
            continue;
        };
        let failures: Vec<String> = report
            .roundtrip_failure
            .iter()
            .chain(&report.structural_failures)
            .cloned()
            .collect();
        if let Err(error) = record(
            dir,
            project,
            unit,
            reconstructed.get(&report.name).map(String::as_str),
            &failures,
        ) {
            let _ = writeln!(std::io::stderr(), "warning: {error:#}");
        }
    }
}

/// A file name unique to the project and unit: every character outside
/// `[A-Za-z0-9._-]` becomes `_`, and a hash of the exact names keeps two
/// names that sanitize alike apart.
pub fn file_stem(project_path: &str, unit_name: &str) -> String {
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
