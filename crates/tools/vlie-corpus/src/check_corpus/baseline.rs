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
pub(crate) struct BaselineEntry {
    pub(crate) file: String,
    pub(crate) line: u32,
    pub(crate) code: String,
}

impl BaselineEntry {
    pub(super) fn of(record: &DiagnosticRecord) -> Self {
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
pub(super) struct ExcludedPath {
    /// Project-relative directory prefix, matched against the `file` field
    /// after the cache-directory prefix is stripped.
    pub(super) prefix: String,
    /// Why these files are not part of the project's build. Required — an
    /// exclusion without a justification is indistinguishable from hiding a
    /// regression.
    pub(super) reason: String,
}

/// `tests/check-corpus/<name>/baseline.json` — committed, hand-reviewed.
///
/// The false-positive tolerance is 0, so the baseline names each error it
/// accepts and a run fails on any error it doesn't name (ADR-0381). A count
/// would let a new false positive pass whenever another with the same code
/// went away. A baseline written in the older count form loads with no
/// entries, so every error fails until the baseline is regenerated.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct Baseline {
    /// Every accepted error, sorted.
    #[serde(default)]
    pub(super) entries: Vec<BaselineEntry>,
    /// Directories in the snapshot that are not part of the project's build.
    /// See [`ExcludedPath`].
    #[serde(default)]
    pub(super) excluded_paths: Vec<ExcludedPath>,
    /// The environment that recorded `entries`, stamped by `--update-baseline`.
    /// A baseline written before environments were recorded has none, which
    /// compares as unknown (`REQ-3761`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) environment: Option<Environment>,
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

pub(super) fn baseline_path(root: &Path, project_name: &str) -> PathBuf {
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
pub(super) fn load_existing_baseline(path: &Path) -> Result<Option<Baseline>> {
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

pub(super) fn write_baseline(path: &Path, baseline: &Baseline) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(baseline)?;
    std::fs::write(path, json + "\n")?;
    Ok(())
}

/// One project's outcome against its baseline.
pub(super) struct Comparison {
    /// Every error outside `excluded_paths`.
    pub(super) counted: Vec<DiagnosticRecord>,
    /// Errors the baseline doesn't name, each a failure.
    pub(super) added: Vec<DiagnosticRecord>,
    /// Baseline entries the run no longer reports.
    pub(super) fixed: Vec<BaselineEntry>,
    /// How many diagnostics each `excluded_paths` prefix dropped, in baseline
    /// order. A zero means the prefix matched nothing — reported, so an
    /// exclusion cannot outlive the directory that justified it.
    pub(super) excluded_counts: Vec<usize>,
}

pub(super) fn compare(diagnostics: &[DiagnosticRecord], baseline: &Baseline) -> Comparison {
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
pub(super) fn is_under(file: &str, prefix: &str) -> bool {
    let prefix = prefix.trim_end_matches('/');
    file.strip_prefix(prefix)
        .is_some_and(|rest| rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// REQ-8870: the committed baseline lives under the workspace root.
    #[test]
    fn baseline_path_is_workspace_relative() {
        let root = super::super::workspace_root();
        assert_eq!(
            baseline_path(&root, "example"),
            root.join("tests/check-corpus/example/baseline.json")
        );
    }

    /// REQ-9708: a committed baseline belongs to a project of the catalog and
    /// loads, so none is left that no run compares with.
    #[test]
    fn every_committed_baseline_is_a_projects_and_loads() {
        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR")
            .unwrap_or_else(|_| env!("CARGO_MANIFEST_DIR").to_owned());
        let root = Path::new(&manifest_dir).join("../../..");
        let mut count = 0;
        for entry in std::fs::read_dir(root.join("tests/check-corpus")).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            assert!(
                super::super::projects::all().any(|p| p.name == name),
                "{name} has a baseline and is no corpus project"
            );
            load_baseline(&baseline_path(&root, &name)).unwrap();
            count += 1;
        }
        assert!(count > 0);
    }

    #[test]
    fn baseline_path_accepts_an_explicit_root() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(
            baseline_path(root.path(), "example"),
            root.path().join("tests/check-corpus/example/baseline.json")
        );
    }

    fn diag_at(file: &str, line: u32, code: &str) -> DiagnosticRecord {
        DiagnosticRecord {
            file: file.to_string(),
            line,
            code: code.to_string(),
            severity: "error".to_string(),
            column: None,
            message: None,
        }
    }

    fn diag(file: &str, code: &str) -> DiagnosticRecord {
        diag_at(file, 1, code)
    }

    fn baseline_of(diagnostics: &[DiagnosticRecord]) -> Baseline {
        Baseline {
            entries: diagnostics.iter().map(BaselineEntry::of).collect(),
            excluded_paths: Vec::new(),
            environment: None,
        }
    }

    /// The baseline at `path`, which must exist.
    fn load_baseline(path: &Path) -> Result<Baseline> {
        load_existing_baseline(path).map(|b| b.expect("the file exists"))
    }

    fn write(dir: &Path, json: &str) -> PathBuf {
        let path = dir.join("baseline.json");
        std::fs::write(&path, json).unwrap();
        path
    }

    /// REQ-3753: every exclusion carries a reason that says something.
    #[test]
    fn a_blank_or_missing_reason_is_rejected_naming_the_file_and_prefix() {
        let dir = tempfile::tempdir().unwrap();
        for reason in ["\"\"", "\"   \\n\""] {
            let json = format!(
                r#"{{"entries": [], "excluded_paths": [{{"prefix": "gen/out", "reason": {reason}}}]}}"#
            );
            let path = write(dir.path(), &json);
            let error = format!("{:#}", load_baseline(&path).unwrap_err());
            assert!(error.contains("gen/out"), "{error}");
            assert!(error.contains("baseline.json"), "{error}");
        }
        let missing = write(
            dir.path(),
            r#"{"entries": [], "excluded_paths": [{"prefix": "gen/out"}]}"#,
        );
        assert!(load_baseline(&missing).is_err());
    }

    #[test]
    fn a_justified_exclusion_loads() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            dir.path(),
            r#"{"excluded_paths": [{"prefix": "gen", "reason": "generated by the build"}]}"#,
        );
        let baseline = load_baseline(&path).unwrap();
        assert_eq!(baseline.excluded_paths.len(), 1);
        assert!(baseline.environment.is_none(), "legacy baseline: unknown");
    }

    /// Only a missing file counts as no baseline; an invalid one stays an
    /// error so an update cannot overwrite it.
    #[test]
    fn an_invalid_baseline_is_an_error_and_only_a_missing_one_is_none() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            load_existing_baseline(&dir.path().join("none.json"))
                .unwrap()
                .is_none()
        );
        #[cfg(unix)]
        {
            let dangling = dir.path().join("dangling.json");
            std::os::unix::fs::symlink(dir.path().join("gone.json"), &dangling).unwrap();
            assert!(load_existing_baseline(&dangling).is_err());
        }
        let bad = write(dir.path(), "{ not json");
        assert!(load_existing_baseline(&bad).is_err());
        let blank = write(
            dir.path(),
            r#"{"excluded_paths": [{"prefix": "gen", "reason": " "}]}"#,
        );
        assert!(load_existing_baseline(&blank).is_err());
    }

    #[test]
    fn a_run_matching_the_baseline_adds_nothing() {
        let diagnostics = vec![diag("Foo.java", "J06004"), diag("Bar.kt", "K12001")];
        let result = compare(&diagnostics, &baseline_of(&diagnostics));
        assert_eq!(result.counted.len(), 2);
        assert!(result.added.is_empty());
        assert!(result.fixed.is_empty());
    }

    /// The case a count band missed: one false positive fixed and another
    /// with the same code added leave the count unchanged.
    #[test]
    fn a_new_error_fails_even_when_the_count_is_unchanged() {
        let before = vec![diag_at("A.java", 3, "J06004")];
        let after = vec![diag_at("B.java", 7, "J06004")];
        let result = compare(&after, &baseline_of(&before));
        assert_eq!(result.counted.len(), 1);
        assert_eq!(
            result
                .added
                .iter()
                .map(BaselineEntry::of)
                .collect::<Vec<_>>(),
            vec![BaselineEntry {
                file: "B.java".to_string(),
                line: 7,
                code: "J06004".to_string(),
            }]
        );
        assert_eq!(result.fixed.len(), 1);
    }

    #[test]
    fn a_repeated_error_on_one_line_is_counted_each_time() {
        let before = vec![diag_at("A.java", 3, "J06004")];
        let after = vec![
            diag_at("A.java", 3, "J06004"),
            diag_at("A.java", 3, "J06004"),
        ];
        let result = compare(&after, &baseline_of(&before));
        assert_eq!(result.added.len(), 1);
    }

    #[test]
    fn an_older_count_baseline_loads_with_no_entries() {
        let old = r#"{"diagnostic_count": 3, "tolerance": 5, "known_codes": ["J06004"]}"#;
        let baseline: Baseline = serde_json::from_str(old).unwrap();
        let result = compare(&[diag("Foo.java", "J06004")], &baseline);
        assert_eq!(
            result.added.len(),
            1,
            "every error fails until the baseline is regenerated"
        );
    }

    fn excluded(prefix: &str) -> ExcludedPath {
        ExcludedPath {
            prefix: prefix.to_string(),
            reason: "not part of the project's build".to_string(),
        }
    }

    #[test]
    fn compare_drops_every_diagnostic_under_an_excluded_path() {
        let diagnostics = vec![
            diag("test/resource/after-ecj/A.java", "J01027"),
            diag("test/resource/after-ecj/B.java", "J01019"),
            diag("src/core/Real.java", "J06004"),
        ];
        let mut b = baseline_of(&diagnostics[2..]);
        b.excluded_paths = vec![excluded("test/resource/after-ecj")];
        let result = compare(&diagnostics, &b);
        assert_eq!(result.counted.len(), 1, "only the real source file counts");
        assert_eq!(result.counted[0].file, "src/core/Real.java");
        assert_eq!(result.excluded_counts, vec![2]);
        assert!(
            result.added.is_empty(),
            "an excluded file's error must not register as an added error"
        );
    }

    #[test]
    fn compare_reports_an_excluded_path_that_matched_nothing() {
        // A prefix whose directory was renamed or removed upstream would
        // otherwise keep silently hiding whatever moves into its place.
        let diagnostics = vec![diag("src/core/Real.java", "J06004")];
        let mut b = baseline_of(&diagnostics);
        b.excluded_paths = vec![excluded("test/gone")];
        let result = compare(&diagnostics, &b);
        assert_eq!(result.excluded_counts, vec![0]);
        assert_eq!(result.counted.len(), 1);
    }

    #[test]
    fn excluded_path_matches_whole_segments_not_substrings() {
        assert!(is_under("src/test/A.java", "src/test"));
        assert!(is_under("src/test/A.java", "src/test/"));
        assert!(
            !is_under("src/testing/A.java", "src/test"),
            "a sibling directory sharing a name prefix must not be swept in"
        );
        assert!(
            !is_under("src/test", "src/test"),
            "the prefix names a directory, so it never matches a file of that exact name"
        );
    }

    #[test]
    fn an_entry_matches_only_its_own_file_line_and_code() {
        let baseline = baseline_of(&[diag_at("Foo.java", 3, "J06004")]);
        for other in [
            diag_at("Foo.java", 3, "J06005"),
            diag_at("Foo.java", 4, "J06004"),
            diag_at("Bar.java", 3, "J06004"),
        ] {
            let result = compare(&[other], &baseline);
            assert_eq!(result.added.len(), 1);
            assert_eq!(result.fixed.len(), 1);
        }
    }
}
