// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The committed per-project baseline: its schema, loading and writing it, and
//! comparing one run's errors against the errors it accepts.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::DiagnosticRecord;
use super::environment::Environment;

/// One error a baseline records, by project-relative file, 1-based line and
/// code (ADR-0381).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BaselineEntry {
    pub file: String,
    pub line: u32,
    pub code: String,
}

impl BaselineEntry {
    pub fn of(record: &DiagnosticRecord) -> Self {
        Self {
            file: record.file.clone(),
            line: record.line,
            code: record.code.clone(),
        }
    }
}

/// A directory in the snapshot that is **not part of the project's build** —
/// excluded before any comparison happens.
///
/// This says the file is not a measurement of Vlie at all: lombok's
/// `test/transform/resource/after-ecj` holds ecj AST dumps that are not valid
/// Java (`<clinit>() {}`), and its `before`/`after-delombok`/`after-ecj`
/// directories hold three copies of every fixture under one default package,
/// so any cross-file rule sees them as redeclarations. `vlie check` still
/// analyzes them — `bootstrap_workspace`'s whole-tree catch-all is deliberate
/// (see `project-model.md` § Catch-All Coverage vs. Diagnostic Fidelity) — but
/// counting them measures the corpus snapshot's layout, not the analyzer.
///
/// Keep these rare and specific. A prefix that stops matching anything is
/// reported, so a directory that is renamed or removed upstream cannot
/// quietly keep hiding diagnostics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExcludedPath {
    /// Project-relative directory prefix, matched against the `file` field
    /// after the cache-directory prefix is stripped.
    pub prefix: String,
    /// Why these files are not part of the project's build. Required — an
    /// exclusion without a justification is indistinguishable from hiding a
    /// regression.
    pub reason: String,
}

/// `tests/check-corpus/<name>/baseline.json` — committed, hand-reviewed.
///
/// The false-positive tolerance is 0, so the baseline names each error it
/// accepts and a run fails on any error it doesn't name (ADR-0381). A count
/// would let a new false positive pass whenever another with the same code
/// went away. A baseline written in the older count form loads with no
/// entries, so every error fails until the baseline is regenerated.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Baseline {
    /// Every accepted error, sorted.
    #[serde(default)]
    pub entries: Vec<BaselineEntry>,
    /// Directories in the snapshot that are not part of the project's build.
    /// See [`ExcludedPath`].
    #[serde(default)]
    pub excluded_paths: Vec<ExcludedPath>,
    /// The environment that recorded `entries`, stamped by `--update-baseline`.
    /// A baseline written before environments were recorded has none, which
    /// compares as unknown (`REQ-3761`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<Environment>,
}

impl Baseline {
    /// The accepted errors per code, for attribution in the report.
    pub(super) fn by_code(&self) -> BTreeMap<String, usize> {
        let mut by_code = BTreeMap::new();
        for entry in &self.entries {
            *by_code.entry(entry.code.clone()).or_default() += 1;
        }
        by_code
    }
}

pub fn baseline_path(root: &Path, project_name: &str) -> PathBuf {
    root.join("tests")
        .join("check-corpus")
        .join(project_name)
        .join("baseline.json")
}

fn parse_baseline(path: &Path, text: &str) -> Result<Baseline> {
    let baseline: Baseline = serde_json::from_str(text)
        .with_context(|| format!("failed to parse {}", path.display()))?;
    if let Some(excluded) = baseline
        .excluded_paths
        .iter()
        .find(|e| e.reason.trim().is_empty())
    {
        anyhow::bail!(
            "{}: excluded path '{}' needs a non-empty reason (REQ-3753)",
            path.display(),
            excluded.prefix
        );
    }
    Ok(baseline)
}

/// The baseline at `path`, or `None` when nothing is there. Any other
/// failure, an unreadable, malformed or invalid file or a dangling link, is
/// an error, so a baseline the loader rejects is never silently replaced.
pub fn load_existing_baseline(path: &Path) -> Result<Option<Baseline>> {
    match std::fs::read_to_string(path) {
        Ok(text) => parse_baseline(path, &text).map(Some),
        Err(error)
            if error.kind() == std::io::ErrorKind::NotFound && path.symlink_metadata().is_err() =>
        {
            Ok(None)
        }
        Err(error) => Err(error).with_context(|| format!("failed to read {}", path.display())),
    }
}

pub fn write_baseline(path: &Path, baseline: &Baseline) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(baseline)?;
    std::fs::write(path, json + "\n")?;
    Ok(())
}

/// One project's outcome against its baseline.
pub struct Comparison {
    /// Every error outside `excluded_paths`.
    pub counted: Vec<DiagnosticRecord>,
    /// Errors the baseline doesn't name, each a failure.
    pub added: Vec<DiagnosticRecord>,
    /// Baseline entries the run no longer reports.
    pub fixed: Vec<BaselineEntry>,
    /// How many diagnostics each `excluded_paths` prefix dropped, in baseline
    /// order. A zero means the prefix matched nothing — reported, so an
    /// exclusion cannot outlive the directory that justified it.
    pub excluded_counts: Vec<usize>,
}

pub fn compare(diagnostics: &[DiagnosticRecord], baseline: &Baseline) -> Comparison {
    let mut counted = Vec::new();
    let mut excluded_counts = vec![0usize; baseline.excluded_paths.len()];

    for d in diagnostics {
        // Not-part-of-the-build directories come first: a file that is not a
        // measurement of the analyzer needs no entry.
        if let Some(i) = baseline
            .excluded_paths
            .iter()
            .position(|e| is_under(&d.file, &e.prefix))
        {
            excluded_counts[i] += 1;
            continue;
        }
        counted.push(d.clone());
    }

    // A baseline cannot distinguish occurrences of one identity. Match them
    // in a deterministic column/message order even if the CLI reorders them.
    counted.sort_unstable_by(|a, b| {
        (&a.file, a.line, &a.code, a.column, &a.message)
            .cmp(&(&b.file, b.line, &b.code, b.column, &b.message))
    });
    // Compared as multisets, because one line can carry the same code twice.
    let mut remaining: BTreeMap<BaselineEntry, usize> = BTreeMap::new();
    for entry in &baseline.entries {
        *remaining.entry(entry.clone()).or_default() += 1;
    }
    let mut added = Vec::new();
    for d in &counted {
        let entry = BaselineEntry::of(d);
        match remaining.get_mut(&entry) {
            Some(count) if *count > 0 => *count -= 1,
            // Keep the unmatched occurrence, including its message and column,
            // for the run artifact. Baseline subtraction uses only identity.
            _ => added.push(d.clone()),
        }
    }
    let fixed = remaining
        .into_iter()
        .flat_map(|(entry, count)| std::iter::repeat_n(entry, count))
        .collect();

    Comparison {
        counted,
        added,
        fixed,
        excluded_counts,
    }
}

/// Whether `file` lies under the directory `prefix`.
///
/// Matched on path segments, not as a substring, so `src/test` never captures
/// a sibling `src/testing`.
pub fn is_under(file: &str, prefix: &str) -> bool {
    let prefix = prefix.trim_end_matches('/');
    file.strip_prefix(prefix)
        .is_some_and(|rest| rest.starts_with('/'))
}
