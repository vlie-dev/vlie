// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fmt;
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::Path;

use anyhow::{Context, Result};
use rustc_hash::FxHashSet;
use serde::{Deserialize, Serialize};
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, Severity};

use super::javac::{JavacComparison, JavacOutcome, POSITION_TOLERANCE};

// ── Allowlist (schema v1) ──────────────────────────────────────────────────────

/// Prefix match object `{ "prefix": "..." }`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AllowPrefix {
    prefix: String,
}

/// A suppression entry `match` field: exact path or prefix.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum AllowMatch {
    Exact(String),
    Prefix(AllowPrefix),
}

impl AllowMatch {
    /// The `match` value as an entry key for messages: the exact path, or `prefix:<prefix>`.
    fn describe(&self) -> String {
        match self {
            Self::Exact(path) => path.clone(),
            Self::Prefix(AllowPrefix { prefix }) => format!("prefix:{prefix}"),
        }
    }

    fn is_valid(&self) -> bool {
        let path = match self {
            Self::Exact(path) => path,
            Self::Prefix(AllowPrefix { prefix }) => prefix,
        };
        let Some((root, rest)) = path.split_once('/') else {
            return false;
        };
        if !matches!(root, "java" | "kotlin") || rest.contains(['\\', '\0']) {
            return false;
        }
        // A prefix can end on a directory boundary, including the language root.
        if rest.is_empty() {
            return matches!(self, Self::Prefix(_));
        }
        let components = match self {
            Self::Exact(_) => rest,
            Self::Prefix(_) => rest.strip_suffix('/').unwrap_or(rest),
        };
        components
            .split('/')
            .all(|part| !matches!(part, "" | "." | ".."))
    }
}

/// One unified allowlist entry.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AllowEntry {
    #[serde(rename = "match")]
    match_: AllowMatch,
    unit: Option<String>,
    suppress: Vec<String>,
    #[serde(default)]
    reason: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AllowlistFile {
    schema_version: u32,
    entries: Vec<AllowEntry>,
}

impl AllowEntry {
    /// Whether the entry withholds a diagnostic of `code`, or, without a code,
    /// every diagnostic.
    pub(crate) fn suppresses(&self, code: Option<&str>) -> bool {
        self.suppress.iter().any(|suppression| {
            suppression == "diagnostics"
                || code.is_some_and(|code| suppression.strip_prefix("diagnostics:") == Some(code))
        })
    }

    /// The entry's `match`, as an exact path or `prefix:<prefix>`.
    pub(crate) fn describe(&self) -> String {
        self.match_.describe()
    }
}

fn is_valid_suppression(s: &str) -> bool {
    if s == "diagnostics" {
        return true;
    }
    if let Some(code) = s.strip_prefix("diagnostics:") {
        let bytes = code.as_bytes();
        return bytes.len() == 6
            && matches!(bytes[0], b'J' | b'K')
            && bytes[1..].iter().all(u8::is_ascii_digit);
    }
    false
}

/// Unified allowlist loaded from `tests/corpus-allowlist.json`.
///
/// Exact-path entries beat prefix entries regardless of definition order.
/// Among same-type entries, first in definition order wins.
#[derive(Debug, Default)]
pub(crate) struct Allowlist {
    exact: Vec<AllowEntry>,
    prefix: Vec<AllowEntry>,
}

impl Allowlist {
    /// Reads and validates the allowlist at `path`.
    ///
    /// Fails when the file is unreadable, is not valid allowlist JSON, or holds an
    /// entry whose `reason` is missing or blank, so a broken allowlist never
    /// degrades into an empty one.
    pub(crate) fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("failed to read allowlist {}", path.display()))?;
        Self::parse(&raw).with_context(|| format!("invalid allowlist {}", path.display()))
    }

    fn parse(raw: &str) -> Result<Self> {
        let file: AllowlistFile = serde_json::from_str(raw).context("malformed allowlist JSON")?;
        if file.schema_version != 1 {
            anyhow::bail!(
                "unsupported allowlist schema_version {} (expected 1)",
                file.schema_version
            );
        }
        let mut exact = Vec::new();
        let mut prefix = Vec::new();
        for entry in file.entries {
            if !entry.match_.is_valid() {
                anyhow::bail!(
                    "invalid corpus path in allowlist entry {}",
                    entry.match_.describe()
                );
            }
            if entry.reason.trim().is_empty() {
                anyhow::bail!(
                    "allowlist entry {} has an empty `reason`",
                    entry.match_.describe()
                );
            }
            if entry.suppress.is_empty() {
                anyhow::bail!(
                    "allowlist entry {} has an empty `suppress` list",
                    entry.match_.describe()
                );
            }
            for sup in &entry.suppress {
                if !is_valid_suppression(sup) {
                    anyhow::bail!(
                        "allowlist entry {} has invalid suppression `{sup}`",
                        entry.match_.describe()
                    );
                }
            }
            match entry.match_ {
                AllowMatch::Exact(_) => exact.push(entry),
                AllowMatch::Prefix(_) => prefix.push(entry),
            }
        }
        Ok(Self { exact, prefix })
    }

    /// Warn about every entry [`Self::stale_entries`] reports for this scan (`REQ-3710`).
    pub(crate) fn warn_stale(&self, seen_paths: &FxHashSet<String>, scope: &str) {
        for key in self.stale_entries(seen_paths, scope) {
            let _ = writeln!(
                std::io::stderr(),
                "warning: stale allowlist entry has no matching project: {key}"
            );
        }
    }

    /// The entries, as [`AllowMatch::describe`] keys, that matched no project in
    /// `seen_paths` although the scan covered their paths.
    ///
    /// `scope` is the scanned path relative to the cache root: empty for the
    /// whole cache, `<dir>/` for a directory, or a file's own path. An entry outside
    /// it is never stale, because a scoped scan doesn't look at its paths.
    fn stale_entries(&self, seen_paths: &FxHashSet<String>, scope: &str) -> Vec<String> {
        let is_dir_scope = scope.is_empty() || scope.ends_with('/');
        self.exact
            .iter()
            .chain(self.prefix.iter())
            .filter(|entry| {
                let (in_scope, matched) = match &entry.match_ {
                    AllowMatch::Exact(path) => {
                        let in_scope = if is_dir_scope {
                            path.starts_with(scope)
                        } else {
                            path == scope
                        };
                        (in_scope, seen_paths.contains(path.as_str()))
                    }
                    AllowMatch::Prefix(AllowPrefix { prefix }) => {
                        let in_scope = if is_dir_scope {
                            prefix.starts_with(scope) || scope.starts_with(prefix.as_str())
                        } else {
                            scope.starts_with(prefix.as_str())
                        };
                        (
                            in_scope,
                            seen_paths.iter().any(|p| p.starts_with(prefix.as_str())),
                        )
                    }
                };
                in_scope && !matched
            })
            .map(|entry| entry.match_.describe())
            .collect()
    }

    /// The entry that applies to this project and unit. An exact entry takes
    /// precedence over a prefix entry.
    pub(crate) fn find_entry(
        &self,
        project_path: &str,
        unit_name: Option<&str>,
    ) -> Option<&AllowEntry> {
        for entry in self.exact.iter().chain(self.prefix.iter()) {
            let path_matches = match &entry.match_ {
                AllowMatch::Exact(path) => path == project_path,
                AllowMatch::Prefix(AllowPrefix { prefix }) => {
                    project_path.starts_with(prefix.as_str())
                }
            };
            if !path_matches {
                continue;
            }
            let unit_matches = match (&entry.unit, unit_name) {
                (Some(eu), Some(un)) => eu == un,
                (Some(_), None) => false,
                (None, _) => true,
            };
            if unit_matches {
                return Some(entry);
            }
        }
        None
    }
}

/// What `skipped_reason` starts with for a file that could not be read.
pub(crate) const READ_ERROR: &str = "read error:";

// ── Report types (schema v4) ──────────────────────────────────────────────────

#[derive(Debug, Serialize)]
pub(crate) struct CorpusReport {
    pub(crate) schema_version: u32,
    pub(crate) totals: ReportTotals,
    pub(crate) projects: Vec<ProjectReport>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ProjectReport {
    pub(crate) path: String,
    pub(crate) language: &'static str,
    pub(crate) units: Vec<UnitReport>,
    /// Units whose checks panicked; such a unit has no entry in `units`.
    pub(crate) unit_panics: Vec<FilePanic>,
    pub(crate) hir_panics: Vec<FilePanic>,
    pub(crate) hir_functions: usize,
    pub(crate) hir_unexpected_missing: u32,
    pub(crate) hir_arena_violations: u32,
    /// Vlie's parse verdict against `javac`'s, for a Java file the manifest judges.
    pub(crate) javac: Option<JavacComparison>,
    pub(crate) skipped_reason: Option<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct UnitReport {
    pub(crate) name: String,
    pub(crate) language: &'static str,
    pub(crate) diagnostics: Vec<DiagnosticRecord>,
    /// Diagnostics found but withheld from `diagnostics` by an allowlist entry.
    pub(crate) diagnostics_suppressed: usize,
    /// Offset of the earliest lexer or parser error, before any allowlist
    /// suppression.
    pub(crate) first_parse_error: Option<u32>,
    /// Every lexer and parser error is withheld by an allowlist entry.
    pub(crate) parse_errors_allowlisted: bool,
    /// `ERROR` nodes in the unit's tree.
    pub(crate) error_nodes: usize,
    pub(crate) roundtrip_failure: Option<String>,
    pub(crate) structural_failures: Vec<String>,
    pub(crate) skipped_reason: Option<String>,
}

#[derive(Default, Debug, Serialize)]
pub(crate) struct ReportTotals {
    pub(crate) projects: usize,
    pub(crate) projects_skipped: usize,
    pub(crate) units: usize,
    pub(crate) units_skipped: usize,
    pub(crate) read_errors: usize,
    pub(crate) panics: usize,
    pub(crate) failed_units: usize,
    /// Unsuppressed diagnostics that a default compiler run reports.
    pub(crate) diagnostics: usize,
    pub(crate) diagnostics_suppressed: usize,
    /// Files (projects) holding at least one unsuppressed diagnostic that a default
    /// compiler run reports.
    pub(crate) diagnostic_files: usize,
    /// Files (projects) holding at least one unsuppressed error-level diagnostic that a
    /// default compiler run reports.
    pub(crate) diagnostic_error_files: usize,
    /// Unsuppressed diagnostics that a default compiler run does not report.
    pub(crate) opt_in_diagnostics: usize,
    /// Files (projects) holding at least one unsuppressed opt-in diagnostic.
    pub(crate) opt_in_diagnostic_files: usize,
    pub(crate) hir_functions: usize,
    pub(crate) hir_panics: usize,
    pub(crate) hir_unexpected_missing: usize,
    pub(crate) hir_arena_violations: usize,
    /// Java files compared with the `javac` parse-only manifest.
    pub(crate) javac_compared: usize,
    /// Parse errors on a file `javac` accepts, excluding allowlisted files.
    pub(crate) javac_false_positives: usize,
    /// Parse errors on a file `javac` accepts that the allowlist lists as invalid.
    pub(crate) javac_allowlisted: usize,
    /// Files `javac` rejects that Vlie parses without error.
    pub(crate) javac_false_negatives: usize,
    /// Files both reject, with first error positions beyond the tolerance.
    pub(crate) javac_position_mismatches: usize,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct DiagnosticRecord {
    pub(crate) stage: DiagnosticStage,
    pub(crate) code: String,
    pub(crate) message: String,
    pub(crate) start: u32,
    pub(crate) end: u32,
    #[serde(skip)]
    pub(crate) is_error: bool,
    /// Whether a default compiler run reports this diagnostic.
    #[serde(skip)]
    pub(crate) enabled_by_default: bool,
}

#[derive(Copy, Clone, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DiagnosticStage {
    Lexer,
    Parser,
    SyntaxAnalysis,
    HirLowering,
}

#[derive(Debug, Serialize)]
pub(crate) struct FilePanic {
    pub(crate) path: String,
    pub(crate) unit: String,
    pub(crate) stage: &'static str,
    pub(crate) reason: String,
}

// ── Report builders ────────────────────────────────────────────────────────────

/// Records `diagnostics` that all came from one pass, tagged with that pass's `stage`.
pub(crate) fn diagnostic_records(
    diagnostics: &[Diagnostic],
    stage: DiagnosticStage,
) -> Vec<DiagnosticRecord> {
    diagnostics
        .iter()
        .map(|diagnostic| DiagnosticRecord::from_diagnostic(diagnostic, stage))
        .collect()
}

impl DiagnosticRecord {
    pub(crate) fn from_diagnostic(diagnostic: &Diagnostic, stage: DiagnosticStage) -> Self {
        Self {
            stage,
            code: diagnostic.code().to_string(),
            message: diagnostic.message().into_owned(),
            start: diagnostic.range.start().into(),
            end: diagnostic.range.end().into(),
            is_error: diagnostic.kind.default_severity() == Severity::Error,
            enabled_by_default: diagnostic.kind.enabled_by_default(),
        }
    }
}

pub(crate) fn language_label(language: Language) -> &'static str {
    match language {
        Language::Java => "java",
        Language::Kotlin => "kotlin",
        Language::KotlinScript => "kotlin-script",
        _ => "unknown",
    }
}

pub(crate) fn write_json_report(path: &Path, report: &CorpusReport) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(report).context("failed to serialize corpus report")?;
    fs::write(path, json).with_context(|| format!("failed to write {}", path.display()))?;
    let _ = writeln!(std::io::stdout(), "\nWrote detailed report to {}", path.display());
    Ok(())
}

// ── Report printing ────────────────────────────────────────────────────────────

/// How many entries of each failure list the text report prints.
const LISTED: usize = 25;

/// The text report `corpus check` prints. A list it cuts short ends with the
/// number of entries it leaves out; the JSON report holds them all.
pub(crate) fn render_report(report: &CorpusReport) -> Result<String, fmt::Error> {
    let mut out = String::new();
    writeln!(out, "\n=== Corpus Check Results ===\n")?;
    render_totals(&mut out, &report.totals)?;
    render_failures(&mut out, report)?;
    render_diagnostics(&mut out, report)?;
    Ok(out)
}

fn render_totals(out: &mut String, t: &ReportTotals) -> fmt::Result {
    writeln!(out, "Projects:                {}", t.projects)?;
    writeln!(out, "Projects skipped:        {}", t.projects_skipped)?;
    writeln!(out, "Units:                   {}", t.units)?;
    writeln!(out, "Units skipped:           {}", t.units_skipped)?;
    writeln!(out, "Read errors:             {}", t.read_errors)?;
    writeln!(out, "Panics:                  {}", t.panics)?;
    writeln!(out, "Failed units:            {}", t.failed_units)?;
    writeln!(out, "Diagnostics:             {}", t.diagnostics)?;
    writeln!(out, "Diagnostic files:        {}", t.diagnostic_files)?;
    if t.diagnostic_error_files > 0 {
        writeln!(out, "Diagnostic error files:  {}", t.diagnostic_error_files)?;
    }
    if t.opt_in_diagnostics > 0 {
        writeln!(
            out,
            "Opt-in diagnostics:      {} in {} files",
            t.opt_in_diagnostics, t.opt_in_diagnostic_files
        )?;
    }
    if t.diagnostics_suppressed > 0 {
        writeln!(out, "Diagnostics suppressed:  {}", t.diagnostics_suppressed)?;
    }
    writeln!(out, "HIR functions lowered:   {}", t.hir_functions)?;
    writeln!(out, "HIR panics:              {}", t.hir_panics)?;
    writeln!(out, "HIR unexpected Missing:  {}", t.hir_unexpected_missing)?;
    writeln!(out, "HIR arena violations:    {}", t.hir_arena_violations)?;
    writeln!(out, "javac files compared:    {}", t.javac_compared)?;
    writeln!(out, "javac false positives:   {}", t.javac_false_positives)?;
    writeln!(out, "javac false negatives:   {}", t.javac_false_negatives)?;
    writeln!(
        out,
        "javac position mismatches (> {POSITION_TOLERANCE} bytes): {}",
        t.javac_position_mismatches
    )?;
    if t.javac_allowlisted > 0 {
        writeln!(out, "javac allowlisted:       {}", t.javac_allowlisted)?;
    }
    Ok(())
}

fn render_failures(out: &mut String, report: &CorpusReport) -> fmt::Result {
    let panics: Vec<_> = report
        .projects
        .iter()
        .flat_map(|p| p.unit_panics.iter().chain(&p.hir_panics))
        .collect();
    render_list(out, "Panics", &panics, LISTED, |panic| {
        format!(
            "{} [{}] {}: {}",
            panic.path, panic.unit, panic.stage, panic.reason
        )
    })?;

    for (outcome, title) in [
        (JavacOutcome::FalsePositive, "javac false positives"),
        (
            JavacOutcome::AllowlistedFalsePositive,
            "javac false positives listed in the allowlist",
        ),
    ] {
        let hits: Vec<_> = report
            .projects
            .iter()
            .filter_map(|p| Some((p, p.javac.as_ref()?)))
            .filter(|(_, javac)| javac.outcome == outcome)
            .collect();
        render_list(out, title, &hits, LISTED, |(project, javac)| {
            format!(
                "{} vlie@{:?} javac@{:?} {}{}",
                project.path,
                javac.vlie_position,
                javac.javac_position,
                javac.javac_key.as_deref().unwrap_or("-"),
                javac
                    .allowlist_entry
                    .as_deref()
                    .map_or_else(String::new, |entry| format!(" [allowlist: {entry}]"))
            )
        })?;
    }

    let unread: Vec<_> = report
        .projects
        .iter()
        .filter_map(|p| Some((p, p.skipped_reason.as_deref()?)))
        .filter(|(_, reason)| reason.starts_with(READ_ERROR))
        .collect();
    render_list(out, "Read errors", &unread, LISTED, |(project, reason)| {
        format!("{}: {reason}", project.path)
    })?;

    let failures: Vec<_> = report
        .projects
        .iter()
        .flat_map(|p| p.units.iter().map(move |unit| (p, unit)))
        .flat_map(|(p, unit)| {
            let roundtrip = unit.roundtrip_failure.iter().map(|m| ("roundtrip", m));
            let structural = unit.structural_failures.iter().map(|m| ("structural", m));
            roundtrip
                .chain(structural)
                .map(move |(kind, message)| (p, unit, kind, message))
        })
        .collect();
    render_list(
        out,
        "Unit failures",
        &failures,
        LISTED,
        |(project, unit, kind, message)| {
            format!("{} [{}] {kind}: {message}", project.path, unit.name)
        },
    )
}

fn render_diagnostics(out: &mut String, report: &CorpusReport) -> fmt::Result {
    let mut code_counts: BTreeMap<(&str, bool), usize> = BTreeMap::new();
    for diagnostic in report
        .projects
        .iter()
        .flat_map(|p| &p.units)
        .flat_map(|u| &u.diagnostics)
    {
        let key = (diagnostic.code.as_str(), diagnostic.enabled_by_default);
        *code_counts.entry(key).or_default() += 1;
    }
    let mut by_count: Vec<_> = code_counts.into_iter().collect();
    by_count.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    render_list(
        out,
        "Diagnostic distribution",
        &by_count,
        LISTED,
        |((code, default), count)| {
            let opt_in = if *default { "" } else { " (opt-in)" };
            format!("{:<10} {count}", format!("{code}{opt_in}"))
        },
    )?;

    let files: Vec<_> = report
        .projects
        .iter()
        .map(|p| {
            let diagnostics = p.units.iter().flat_map(|u| &u.diagnostics);
            (p, diagnostics.filter(|d| d.enabled_by_default).count())
        })
        .filter(|(_, count)| *count > 0)
        .collect();
    render_list(
        out,
        "Projects with diagnostics",
        &files,
        2 * LISTED,
        |(project, count)| format!("{} ({count})", project.path),
    )
}

/// Appends `title` with its total and the first `limit` of `items`, then how
/// many are left out. Appends nothing for an empty list.
fn render_list<T>(
    out: &mut String,
    title: &str,
    items: &[T],
    limit: usize,
    line: impl Fn(&T) -> String,
) -> fmt::Result {
    if items.is_empty() {
        return Ok(());
    }
    writeln!(out, "\n{title} ({}):", items.len())?;
    for item in items.iter().take(limit) {
        writeln!(out, "  {}", line(item))?;
    }
    if items.len() > limit {
        writeln!(out, "  ... and {} more", items.len() - limit)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(path: &str, units: Vec<UnitReport>, skipped: Option<&str>) -> ProjectReport {
        ProjectReport {
            path: path.to_string(),
            language: "java",
            units,
            unit_panics: Vec::new(),
            hir_panics: Vec::new(),
            hir_functions: 0,
            hir_unexpected_missing: 0,
            hir_arena_violations: 0,
            javac: None,
            skipped_reason: skipped.map(str::to_string),
        }
    }

    fn failing_unit(name: &str) -> UnitReport {
        UnitReport {
            name: name.to_string(),
            language: "java",
            diagnostics: Vec::new(),
            diagnostics_suppressed: 0,
            first_parse_error: None,
            parse_errors_allowlisted: false,
            error_nodes: 0,
            roundtrip_failure: Some("first diff at byte 3".to_string()),
            structural_failures: vec!["gap".to_string()],
            skipped_reason: None,
        }
    }

    fn rendered(projects: Vec<ProjectReport>) -> String {
        render_report(&CorpusReport {
            schema_version: 4,
            totals: ReportTotals::default(),
            projects,
        })
        .unwrap()
    }

    #[test]
    fn a_shortened_failure_list_says_how_many_it_leaves_out() {
        let failures = |count: usize| {
            let projects = (0..count)
                .map(|i| project(&format!("java/{i}.java"), vec![failing_unit("u")], None))
                .collect();
            rendered(projects)
        };
        // Two failures a unit: 20 units hold 40, of which 25 are listed.
        let text = failures(20);
        assert_eq!(text.lines().filter(|l| l.contains("java/")).count(), 25);
        assert!(text.contains("... and 15 more"), "{text}");
        assert!(!failures(12).contains("more"));
    }

    #[test]
    fn a_file_that_cannot_be_read_is_named() {
        let text = rendered(vec![
            project("java/A.java", Vec::new(), Some("read error: denied")),
            project("java/B.java", Vec::new(), Some("kts-only-bundle")),
        ]);
        assert!(text.contains("java/A.java: read error: denied"), "{text}");
        assert!(!text.contains("java/B.java"), "{text}");
    }

    fn suppresses(
        allowlist: &Allowlist,
        path: &str,
        unit: Option<&str>,
        code: Option<&str>,
    ) -> bool {
        let entry = allowlist.find_entry(path, unit);
        entry.is_some_and(|entry| entry.suppresses(code))
    }

    fn allowlist_from_json(json: &str) -> Allowlist {
        Allowlist::parse(json).unwrap()
    }

    fn write_allowlist(dir: &tempfile::TempDir, json: &str) -> std::path::PathBuf {
        let path = dir.path().join("corpus-allowlist.json");
        std::fs::write(&path, json).unwrap();
        path
    }

    #[test]
    fn load_reads_a_valid_allowlist() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_allowlist(
            &dir,
            r#"{"schema_version": 1, "entries": [
                {"match": "kotlin/foo.kt", "suppress": ["diagnostics"], "reason": "intentionally invalid"}
            ]}"#,
        );
        let al = Allowlist::load(&path).unwrap();
        assert!(suppresses(&al, "kotlin/foo.kt", None, None));
    }

    #[test]
    fn load_rejects_non_cache_paths_in_both_match_forms() {
        let dir = tempfile::tempdir().unwrap();
        for path in [
            "j",
            "java",
            "kotlinx/a.kt",
            "/java/a.java",
            "C:/java/a.java",
            "java/a\\b",
            "java/../a",
            "kotlin/a/./b",
            "java//a",
            "java/a/..",
        ] {
            for matcher in [serde_json::json!(path), serde_json::json!({"prefix": path})] {
                let json = serde_json::json!({
                    "schema_version": 1,
                    "entries": [{"match": matcher, "suppress": ["diagnostics:K00001"], "reason": "test"}]
                });
                let file = write_allowlist(&dir, &json.to_string());
                assert!(Allowlist::load(&file).is_err(), "{json}");
            }
        }
    }

    #[test]
    fn load_rejects_a_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let err = Allowlist::load(&dir.path().join("absent.json")).unwrap_err();
        assert!(format!("{err:#}").contains("failed to read allowlist"));
    }

    #[test]
    fn load_rejects_malformed_json() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_allowlist(&dir, "{ not json");
        let err = Allowlist::load(&path).unwrap_err();
        assert!(format!("{err:#}").contains("malformed allowlist JSON"));
    }

    #[test]
    fn load_rejects_an_entry_without_reason() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_allowlist(
            &dir,
            r#"{"schema_version": 1, "entries": [
                {"match": "kotlin/foo.kt", "suppress": ["diagnostics"]}
            ]}"#,
        );
        let err = Allowlist::load(&path).unwrap_err();
        assert!(format!("{err:#}").contains("reason"));
    }

    #[test]
    fn load_rejects_an_entry_with_blank_reason() {
        let dir = tempfile::tempdir().unwrap();
        for reason in ["", "   ", r" \t\n "] {
            let json = format!(
                r#"{{"schema_version": 1, "entries": [
                    {{"match": {{"prefix": "kotlin/"}}, "suppress": ["diagnostics:K00001"], "reason": "{reason}"}}
                ]}}"#
            );
            let path = write_allowlist(&dir, &json);
            let err = Allowlist::load(&path).unwrap_err();
            let message = format!("{err:#}");
            assert!(message.contains("empty `reason`"), "{message}");
            assert!(message.contains("prefix:kotlin/"), "{message}");
        }
    }

    #[test]
    fn load_rejects_unknown_fields_missing_entries_bad_version_and_invalid_suppressions() {
        let dir = tempfile::tempdir().unwrap();
        let cases = [
            (
                "typo in entries field",
                r#"{"schema_version": 1, "entires": []}"#,
            ),
            ("missing entries", r#"{"schema_version": 1}"#),
            ("missing schema_version", r#"{"entries": []}"#),
            (
                "wrong schema_version",
                r#"{"schema_version": 2, "entries": []}"#,
            ),
            (
                "unknown field on entry",
                r#"{"schema_version": 1, "entries": [
                    {"match": "kotlin/a.kt", "suppress": ["diagnostics"], "reason": "ok", "extra": true}
                ]}"#,
            ),
            (
                "unknown field on prefix match",
                r#"{"schema_version": 1, "entries": [
                    {"match": {"prefix": "kotlin/", "extra": 1}, "suppress": ["diagnostics"], "reason": "ok"}
                ]}"#,
            ),
            (
                "empty suppress list",
                r#"{"schema_version": 1, "entries": [
                    {"match": "kotlin/a.kt", "suppress": [], "reason": "ok"}
                ]}"#,
            ),
            (
                "invalid suppression name",
                r#"{"schema_version": 1, "entries": [
                    {"match": "kotlin/a.kt", "suppress": ["diag"], "reason": "ok"}
                ]}"#,
            ),
            (
                "invalid code suppression",
                r#"{"schema_version": 1, "entries": [
                    {"match": "kotlin/a.kt", "suppress": ["diagnostics:X999"], "reason": "ok"}
                ]}"#,
            ),
            (
                "empty match path",
                r#"{"schema_version": 1, "entries": [
                    {"match": "", "suppress": ["diagnostics"], "reason": "ok"}
                ]}"#,
            ),
        ];
        for (label, json) in cases {
            let path = write_allowlist(&dir, json);
            assert!(
                Allowlist::load(&path).is_err(),
                "expected Err for {label}: {json}"
            );
        }
    }

    #[test]
    fn repository_allowlist_loads() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/corpus-allowlist.json");
        Allowlist::load(&path).unwrap();
    }

    #[test]
    fn one_allowlist_file_exists() {
        let tests_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests");
        let mut allowlists: Vec<String> = std::fs::read_dir(&tests_dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("corpus-allowlist"))
            .collect();
        allowlists.sort();
        assert_eq!(allowlists, ["corpus-allowlist.json"]);
    }

    #[test]
    fn exact_match_suppresses_diagnostics() {
        let al = allowlist_from_json(
            r#"{
            "schema_version": 1,
            "entries": [{"match": "kotlin/foo.kt", "suppress": ["diagnostics"], "reason": "test"}]
        }"#,
        );
        assert!(suppresses(&al, "kotlin/foo.kt", None, None));
        assert!(!suppresses(&al, "kotlin/bar.kt", None, None));
    }

    #[test]
    fn prefix_match_suppresses_diagnostics() {
        let al = allowlist_from_json(
            r#"{
            "schema_version": 1,
            "entries": [{"match": {"prefix": "kotlin/compiler/testData/"}, "suppress": ["diagnostics"], "reason": "test"}]
        }"#,
        );
        assert!(suppresses(
            &al,
            "kotlin/compiler/testData/foo.kt",
            None,
            None
        ));
        assert!(!suppresses(&al, "kotlin/other/foo.kt", None, None));
    }

    #[test]
    fn exact_beats_prefix_regardless_of_order() {
        let al = allowlist_from_json(
            r#"{
            "schema_version": 1,
            "entries": [
                {"match": {"prefix": "kotlin/"}, "suppress": ["diagnostics"], "reason": "prefix"},
                {"match": "kotlin/foo.kt", "suppress": ["diagnostics:K00001"], "reason": "exact"}
            ]
        }"#,
        );
        // The exact match narrows suppression to one diagnostic code.
        assert!(suppresses(&al, "kotlin/foo.kt", None, Some("K00001")));
        assert!(!suppresses(&al, "kotlin/foo.kt", None, None));
    }

    #[test]
    fn unit_filter_limits_suppression() {
        let al = allowlist_from_json(
            r#"{
            "schema_version": 1,
            "entries": [{"match": "kotlin/foo.kt", "unit": "bar.kt", "suppress": ["diagnostics"], "reason": "test"}]
        }"#,
        );
        assert!(suppresses(&al, "kotlin/foo.kt", Some("bar.kt"), None));
        assert!(!suppresses(&al, "kotlin/foo.kt", Some("other.kt"), None));
        assert!(!suppresses(&al, "kotlin/foo.kt", None, None));
    }

    #[test]
    fn code_specific_suppression() {
        let al = allowlist_from_json(
            r#"{
            "schema_version": 1,
            "entries": [{"match": "kotlin/foo.kt", "suppress": ["diagnostics:K01020"], "reason": "test"}]
        }"#,
        );
        assert!(suppresses(&al, "kotlin/foo.kt", None, Some("K01020")));
        assert!(!suppresses(&al, "kotlin/foo.kt", None, Some("K01021")));
        assert!(!suppresses(&al, "kotlin/foo.kt", None, None));
    }

    #[test]
    fn warn_stale_identifies_unused_entries() {
        let al = allowlist_from_json(
            r#"{
            "schema_version": 1,
            "entries": [
                {"match": "kotlin/exists.kt", "suppress": ["diagnostics"], "reason": "test"},
                {"match": "kotlin/gone.kt", "suppress": ["diagnostics"], "reason": "test"}
            ]
        }"#,
        );
        let mut seen = FxHashSet::default();
        seen.insert("kotlin/exists.kt".to_string());
        assert_eq!(al.stale_entries(&seen, ""), ["kotlin/gone.kt"]);
    }

    #[test]
    fn stale_entries_ignore_paths_outside_a_scoped_scan() {
        let al = allowlist_from_json(
            r#"{
            "schema_version": 1,
            "entries": [
                {"match": "java/a/Gone.java", "suppress": ["diagnostics"], "reason": "test"},
                {"match": "kotlin/b/gone.kt", "suppress": ["diagnostics"], "reason": "test"},
                {"match": "kotlin/bx/gone.kt", "suppress": ["diagnostics"], "reason": "test"},
                {"match": {"prefix": "java/"}, "suppress": ["diagnostics"], "reason": "test"},
                {"match": {"prefix": "kotlin/b/"}, "suppress": ["diagnostics"], "reason": "test"},
                {"match": {"prefix": "kotlin/c/"}, "suppress": ["diagnostics"], "reason": "test"}
            ]
        }"#,
        );
        let seen = FxHashSet::from_iter(["kotlin/c/here.kt".to_string()]);

        // A directory scan reports only the entries under it.
        assert_eq!(
            al.stale_entries(&seen, "kotlin/b/"),
            ["kotlin/b/gone.kt", "prefix:kotlin/b/"]
        );
        assert_eq!(
            al.stale_entries(&seen, "kotlin/"),
            ["kotlin/b/gone.kt", "kotlin/bx/gone.kt", "prefix:kotlin/b/"]
        );
        // A prefix that covers the scanned directory is in scope too.
        assert_eq!(
            al.stale_entries(&FxHashSet::default(), "java/a/"),
            ["java/a/Gone.java", "prefix:java/"]
        );
        // A single-file scan reports only that file's own entries, never a
        // sibling file whose path merely shares a string prefix.
        let al_shared = allowlist_from_json(
            r#"{
            "schema_version": 1,
            "entries": [
                {"match": "java/A.java", "suppress": ["diagnostics"], "reason": "test"},
                {"match": "java/A.java.java", "suppress": ["diagnostics"], "reason": "test"}
            ]
        }"#,
        );
        assert_eq!(
            al_shared.stale_entries(&FxHashSet::default(), "java/A.java"),
            ["java/A.java"]
        );
        assert_eq!(
            al.stale_entries(&FxHashSet::default(), "kotlin/b/gone.kt"),
            ["kotlin/b/gone.kt", "prefix:kotlin/b/"]
        );
        // The whole cache puts every entry in scope.
        assert_eq!(al.stale_entries(&seen, "").len(), 5);
    }

    /// REQ-3708: `Allowlist::load` returns an error (rather than calling
    /// `std::process::exit`) when an entry's `reason` is empty, whitespace-only,
    /// or omitted.
    #[test]
    fn load_rejects_missing_or_empty_reason_without_exiting() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("corpus-allowlist.json");

        assert!(Allowlist::load(&path).is_err());

        for bad in [
            r#"{"schema_version": 1, "entries": [{"match": "java/A.java", "suppress": ["diagnostics:K00001"], "reason": ""}]}"#,
            r#"{"schema_version": 1, "entries": [{"match": "java/A.java", "suppress": ["diagnostics:K00001"], "reason": "   "}]}"#,
            r#"{"schema_version": 1, "entries": [{"match": "java/A.java", "suppress": ["diagnostics:K00001"]}]}"#,
        ] {
            fs::write(&path, bad).unwrap();
            let err = Allowlist::load(&path).expect_err("empty or missing reason must error");
            assert!(format!("{err:#}").contains("reason"), "{bad}: {err:#}");
        }

        fs::write(
            &path,
            r#"{"schema_version": 1, "entries": [{"match": "java/A.java", "suppress": ["diagnostics:K00001"], "reason": "known grammar divergence"}]}"#,
        )
        .unwrap();
        let loaded = Allowlist::load(&path).expect("valid allowlist must load");
        assert!(suppresses(&loaded, "java/A.java", None, Some("K00001")));
    }
}
