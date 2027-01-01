// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The per-run JSON artifact: what each project cost, produced and proved.
//!
//! The harness serves three jobs that want different data — **gate** (did
//! anything regress), **diagnosis** (what regressed, and where), and **trend**
//! (is the campaign converging). A single count against a single tolerance
//! serves the first adequately, the second barely, and the third not at all.
//!
//! This is what serves the second and third. One file per run, keyed by commit,
//! kept. Three things read it back: longest-processing-time scheduling, the
//! memory-derived concurrency cap, and the delta report — and it is the only way
//! to attribute a slowdown to a project and a commit rather than noticing that
//! the whole thing got slower.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::DiagnosticRecord;
use super::baseline::BaselineEntry;
use super::environment::Environment;

/// Where run artifacts are kept. Gitignored with the rest of the corpus cache:
/// these are local measurement history, not repository content.
pub const ARTIFACT_DIR: &str = "tests/.cache/check-corpus/.artifacts";

/// One whole harness run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunArtifact {
    /// Git commit the run measured, or `"unknown"` outside a repository.
    pub commit: String,
    /// Seconds since the Unix epoch. Sortable without a date dependency, which
    /// is all history needs.
    pub started_unix: u64,
    /// Projects checked at once.
    pub harness_jobs: usize,
    /// Whole-run wall time.
    pub duration_secs: f64,
    pub projects: Vec<ProjectArtifact>,
    #[serde(default)]
    pub observed_codes: std::collections::BTreeSet<String>,
}

/// How many diagnostics `vlie check` found at each severity, before it left
/// all but the errors out of its list.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeverityCounts {
    pub error: usize,
    pub warning: usize,
    pub information: usize,
    pub hint: usize,
}

impl std::fmt::Display for SeverityCounts {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            out,
            "{} error(s), {} warning(s), {} information, {} hint(s)",
            self.error, self.warning, self.information, self.hint
        )
    }
}

/// Whether a project has a resolved project model, and therefore a classpath.
///
/// This is a correctness fact before it is a performance one. Without a model
/// there is no classpath, external types do not resolve, and inference
/// short-circuits — so "0 new unknown" on an unsynced project is far weaker
/// evidence than the same result on a synced one, and a report that lets those
/// two read identically is misleading.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SyncStatus {
    /// `.vlie/project.json` is present: real dependencies resolved.
    Synced,
    /// No project model. Fast for the wrong reason.
    Unsynced,
}

/// One project's measured result.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectArtifact {
    pub name: String,
    /// The commit whose run measured this project. `latest.json` keeps each
    /// project's last measurement, so its projects can come from several runs.
    #[serde(default)]
    pub commit: String,
    pub sync: SyncStatus,
    #[serde(default)]
    pub model_incomplete: bool,
    /// A determinism check compares two streams without counting against a baseline.
    #[serde(default)]
    pub determinism: bool,
    #[serde(default)]
    pub exclusions: Vec<ExclusionReport>,
    /// Wall time to check the project's pinned commit out, or to find it there.
    #[serde(default)]
    pub download_secs: f64,
    /// Wall time to sync the project's model, or to find a current one.
    #[serde(default)]
    pub sync_secs: f64,
    /// Wall time for this project's `vlie check`, excluding download and sync.
    /// A result from the cache keeps the time of the check that measured it.
    pub duration_secs: f64,
    /// Peak resident set of the `vlie check` subprocess, in bytes; `0` when the
    /// platform reported none. A result from the cache keeps the measured one.
    pub peak_rss_bytes: u64,
    /// Whether the result was served from the content-addressed cache.
    pub cache_hit: bool,
    /// Source lines the project reported analyzing.
    pub lines: u64,
    /// Errors counted, without those under the baseline's `excluded_paths`.
    pub counted: usize,
    /// Every diagnostic the check found, those under the baseline's
    /// `excluded_paths` included. Only the errors have a baseline and decide
    /// the verdict. `None` for a crash and for an older artifact.
    #[serde(default)]
    pub severities: Option<SeverityCounts>,
    /// Counted errors per diagnostic code.
    pub by_code: BTreeMap<String, usize>,
    /// Distinct `(file, code)` pairs.
    ///
    /// Largely insensitive to cascade depth within a file: one unresolved
    /// import can produce hundreds of downstream errors, which the raw count
    /// reads as hundreds of problems and a human reads as one. A change that
    /// moves the raw count sharply while this stays flat is a cascade shifting,
    /// not a new class of defect.
    pub distinct_file_code: usize,
    /// Distinct codes firing at all.
    pub distinct_codes: usize,
    /// The files carrying the most errors, most first.
    ///
    /// Concentration is the strongest triage signal available and it costs a
    /// sort: if 400 of 604 errors live in three files, that is one bug with a
    /// reproducer attached, not four hundred.
    pub top_files: Vec<(String, usize)>,
    /// Files with at least one syntax-theme error.
    ///
    /// On real, valid, compiling code this should be near zero. Anything else
    /// is a parser gap silently degrading every downstream analysis.
    pub parse_failure_files: usize,
    /// Resolution-theme errors per thousand lines — a direct proxy for
    /// classpath completeness, and the quantitative form of [`SyncStatus`].
    pub unresolved_per_kloc: f64,
    /// Errors the baseline doesn't name.
    pub added: usize,
    pub regressed: bool,
    /// Whether the project was not measured: `vlie check` crashed, or the
    /// project couldn't be downloaded, checked or compared.
    pub crashed: bool,
    /// What the child wrote when it crashed, or why the project couldn't be
    /// measured, so a crash arrives with its diagnosis attached instead of
    /// requiring a manual re-run.
    pub panic: Option<String>,
    /// Whether the project has a baseline file. Without one every error it
    /// reports needs a verdict before a baseline can record it.
    #[serde(default = "has_baseline_by_default")]
    pub has_baseline: bool,
    /// The errors the project's baseline records.
    #[serde(default)]
    pub baseline: usize,
    /// Every error the baseline doesn't name, by file, line and code, so a
    /// regression arrives with the places to look at, not only a count.
    #[serde(default)]
    pub added_entries: Vec<BaselineEntry>,
    /// Unmatched occurrences in the same order as `added_entries`, including
    /// their messages and columns when supplied. Older artifacts omit details.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added_diagnostics: Vec<DiagnosticRecord>,
    /// Baseline errors this run no longer reports.
    #[serde(default)]
    pub fixed: usize,
    /// Those errors, by file, line and code.
    #[serde(default)]
    pub fixed_entries: Vec<BaselineEntry>,
    /// The environment that measured this project, kept through merges so a
    /// partial run never relabels another machine's measurement. `None` for an
    /// artifact written before environments were recorded, or on a machine
    /// without an identity: unknown never proves a match (`REQ-3761`).
    #[serde(default)]
    pub environment: Option<Environment>,
    /// Why the project's baseline is stale for this run: it was recorded in
    /// another or an unknown environment. The exact-entry gate still applies.
    #[serde(default)]
    pub baseline_stale: Option<String>,
    /// `vlie check`'s exit code, or `None` when a signal ended it or it gave
    /// no usable result.
    #[serde(default)]
    pub exit_code: Option<i32>,
    /// The signal that ended `vlie check`, such as 9 when the kernel's
    /// out-of-memory killer stopped it.
    #[serde(default)]
    pub signal: Option<i32>,
    /// Why the project's sync failed or its model doesn't load. The check
    /// then runs with no classpath, or against an earlier model where
    /// `sync` is still synced, so this is the first thing to read.
    #[serde(default)]
    pub sync_error: Option<String>,
    /// The builds a sync that otherwise succeeded recorded as failed, as
    /// `path: error`; their modules' dependencies are missing.
    #[serde(default)]
    pub failed_builds: Vec<String>,
    /// The builds that succeeded but could not resolve every dependency, as
    /// `path: report`, one line per module.
    #[serde(default)]
    pub unresolved_builds: Vec<String>,
}

/// Added or fixed errors a report lists by location before it counts the
/// rest; every one stays in the artifact.
pub(crate) const LISTED_ENTRIES: usize = 50;

/// An artifact written before projects recorded `has_baseline` came from a
/// run that required one.
fn has_baseline_by_default() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExclusionReport {
    pub prefix: String,
    pub reason: String,
    pub count: usize,
}

impl std::fmt::Display for ExclusionReport {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.count == 0 {
            write!(
                out,
                "excluded path '{}' matched no diagnostics — remove it from the baseline ({})",
                self.prefix, self.reason
            )
        } else {
            write!(
                out,
                "excluded {} diagnostic(s) under '{}' — {}",
                self.count, self.prefix, self.reason
            )
        }
    }
}

impl ProjectArtifact {
    /// Whether `vlie check` ran to an end of its own, a crash included.
    fn ran(&self) -> bool {
        self.exit_code.is_some() || self.signal.is_some()
    }

    pub fn measured(&self) -> bool {
        !self.crashed && !self.determinism
    }

    /// Whether the project has a model that lacks part of its build.
    pub(crate) fn partly_synced(&self) -> bool {
        self.sync == SyncStatus::Synced
            && (self.model_incomplete
                || !self.failed_builds.is_empty()
                || !self.unresolved_builds.is_empty())
    }

    pub(crate) fn sync_label(&self) -> &'static str {
        if self.sync == SyncStatus::Unsynced {
            "NOT SYNCED — no classpath"
        } else if self.partly_synced() {
            "partly synced"
        } else {
            "synced"
        }
    }

    /// How `vlie check` ended when it crashed, in the words both the run's
    /// output and the report use.
    pub(crate) fn ending(&self) -> String {
        match (self.signal, self.exit_code) {
            // The kernel's out-of-memory killer sends SIGKILL, and nothing
            // else in a corpus run does.
            (Some(9), _) => "`vlie check` was killed by SIGKILL, most likely out of memory".into(),
            (Some(signal), _) => format!("`vlie check` was killed by signal {signal}"),
            (None, Some(code)) => format!("`vlie check` exited with code {code}"),
            (None, None) => "`vlie check` gave no usable result".into(),
        }
    }
}

pub fn observed_codes(projects: &[ProjectArtifact]) -> std::collections::BTreeSet<String> {
    projects
        .iter()
        .flat_map(|p| p.by_code.keys().cloned())
        .collect()
}

impl RunArtifact {
    /// Write this run under [`ARTIFACT_DIR`], keyed by commit, and update
    /// `latest.json` with this run's projects over `previous`.
    pub fn write(&self, root: &Path, previous: Option<&Self>) -> Result<PathBuf> {
        let dir = root.join(ARTIFACT_DIR);
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        // Two files: the commit's for history, `latest` for the next run's
        // scheduling and delta report, which must not have to guess.
        let path = dir.join(format!("{}.json", self.commit));
        std::fs::write(&path, serde_json::to_string_pretty(self)? + "\n")?;
        let latest = match previous {
            Some(previous) => self.merged_over(previous),
            None => self.clone(),
        };
        // Replaced whole: an interrupted write would lose every project's last
        // measurement, and with it the bound on concurrent projects.
        let text = serde_json::to_string_pretty(&latest)? + "\n";
        vlie_runtime::fs::write_atomic(&dir.join("latest.json"), |file| {
            file.write_all(text.as_bytes())
        })?;
        Ok(path)
    }

    /// This run with every project of `previous` it didn't check added, so
    /// `latest.json` holds each project's last measurement. Written as this
    /// run alone, a run of one project left the next run's delta report
    /// calling every other project new and its scheduler without their
    /// durations. A project whose check never ran keeps its last measurement
    /// too: the failure has no duration and no peak memory to replace it with.
    pub fn merged_over(&self, previous: &Self) -> Self {
        let mut merged = self.clone();
        let known: std::collections::BTreeSet<&str> =
            previous.projects.iter().map(|p| p.name.as_str()).collect();
        merged
            .projects
            .retain(|p| p.ran() || !known.contains(p.name.as_str()));
        let checked: std::collections::BTreeSet<String> =
            merged.projects.iter().map(|p| p.name.clone()).collect();
        merged.projects.extend(
            previous
                .projects
                .iter()
                .filter(|p| !checked.contains(&p.name))
                .cloned(),
        );
        merged.observed_codes = observed_codes(&merged.projects);
        merged
    }

    /// Every project's last measurement, if a run was recorded. A record that
    /// doesn't load counts as none, with a warning, because the run then has
    /// no durations, no memory bound and nothing to compare with.
    pub fn previous(root: &Path) -> Option<Self> {
        let path = root.join(ARTIFACT_DIR).join("latest.json");
        let raw = match std::fs::read(&path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
            Err(error) => {
                let _ = writeln!(
                    std::io::stderr(),
                    "Warning: ignoring the last run in {}: {error}",
                    path.display()
                );
                return None;
            }
        };
        let mut run: Self = match serde_json::from_slice(&raw) {
            Ok(run) => run,
            Err(error) => {
                let _ = writeln!(
                    std::io::stderr(),
                    "Warning: ignoring the last run in {}: {error}",
                    path.display()
                );
                return None;
            }
        };
        // An artifact written before projects recorded their commit took
        // every project in the one run it names.
        for project in &mut run.projects {
            if project.commit.is_empty() {
                project.commit.clone_from(&run.commit);
            }
        }
        run.observed_codes = observed_codes(&run.projects);
        Some(run)
    }

    /// Each project's last measurement made in `current`'s environment, for
    /// comparisons that mean something only between like measurements. A
    /// project measured elsewhere, or with no recorded identity, is left out
    /// without discarding the others.
    pub fn comparable_with(&self, current: Option<&Environment>) -> Self {
        let mut comparable = self.clone();
        comparable
            .projects
            .retain(|p| Environment::compare(p.environment.as_ref(), current).is_comparable());
        comparable.observed_codes = observed_codes(&comparable.projects);
        comparable
    }

    /// This run's projects by name, for delta reporting.
    pub fn by_name(&self) -> BTreeMap<&str, &ProjectArtifact> {
        self.projects.iter().map(|p| (p.name.as_str(), p)).collect()
    }
}

/// Workspace commit, or `"unknown"` when the root has no repository.
pub fn current_commit(root: &Path) -> String {
    std::process::Command::new("git")
        .current_dir(root)
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string())
}

pub(crate) fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
