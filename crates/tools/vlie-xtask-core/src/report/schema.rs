// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The shape of `report.json`, version 1.
//!
//! Fields may be added within a version. A field that is removed, renamed, or
//! gets another meaning needs a new version.
//!
//! These suites have a reserved place, and no output until they run:
//!
//! - The Java probes of polyglot projects, with work counts at `--jobs 1`:
//!   more `check` records in `sections.kotlin-probes`.
//! - The gates of `bench format`, `bench parse`, and `bench attach`: the
//!   section `micro-gates`, whose records have these kinds.
//! - The bytes that `bench workspace` retains for each file: a figure of the
//!   section `memory`.
//! - A build with PGO, BOLT or both against the plain one in every release:
//!   `sections.pgo-compare`, which only a run that measures it has.
//! - The change of a pull request against its base on one runner: the
//!   comparison of `performance`, with the base as the previous snapshot.
//! - The sizes of the hot syntax, HIR, and type structs: `count` figures of the
//!   section `struct-sizes`.

use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};

use super::inputs::{Conditions, Unit};

pub(super) const SCHEMA_VERSION: u32 = 1;

/// Pipeline whose jobs and artifacts are reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pipeline {
    /// Per-change verification.
    Ci,
    /// Nightly verification.
    Nightly,
    /// Preparation before a release tag.
    Prepare,
    /// The release publishing pipeline.
    Release,
}

/// The run that the report is about.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// Commit under verification.
    pub commit: Option<String>,
    /// Workflow run identifier.
    pub id: Option<String>,
    /// Link to the workflow run.
    pub url: Option<String>,
    /// Event that started the run.
    pub event: Option<String>,
    /// When the report was written, in UTC.
    pub time: String,
}

#[derive(Debug, Serialize)]
pub(super) struct Report {
    pub(super) schema_version: u32,
    pub(super) pipeline: Pipeline,
    pub(super) status: Status,
    pub(super) run: Run,
    /// Whether a nightly run had nothing to check, because the last night
    /// passed on the same commit.
    pub(super) idle: bool,
    /// The jobs that the failures come from, and `report` for one that is the
    /// report's own. Empty when nothing failed.
    pub(super) failed: BTreeSet<String>,
    /// Everything that needs attention, failures first.
    pub(super) findings: Vec<Finding>,
    pub(super) jobs: Vec<Job>,
    pub(super) artifacts: Vec<Artifact>,
    pub(super) binaries: Vec<Binary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) cache: Option<CacheUse>,
    pub(super) sections: Sections,
    pub(super) performance: Performance,
    /// The figures of the coverage reports, as Markdown. The artifact
    /// `coverage-report` has them in full.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) coverage: Option<String>,
}

/// How a figure or a whole run stands. The order is the order of severity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Status {
    Pass,
    Warn,
    Fail,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Section {
    Jobs,
    Binaries,
    Cache,
    Corpus,
    Oracle,
    LspBudgets,
    KotlinProbes,
    Memory,
    References,
    FirstUse,
    PgoCompare,
    BuildInfo,
    Signing,
    Performance,
    Coverage,
}

impl fmt::Display for Section {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Jobs => "jobs",
            Self::Binaries => "binaries",
            Self::Cache => "cache",
            Self::Corpus => "corpus",
            Self::Oracle => "oracle",
            Self::LspBudgets => "lsp-budgets",
            Self::KotlinProbes => "kotlin-probes",
            Self::Memory => "memory",
            Self::References => "references",
            Self::FirstUse => "first-use",
            Self::PgoCompare => "pgo-compare",
            Self::BuildInfo => "build-info",
            Self::Signing => "signing",
            Self::Performance => "performance",
            Self::Coverage => "coverage",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Finding {
    pub(super) severity: Status,
    pub(super) section: Section,
    pub(super) message: String,
    #[serde(skip)]
    pub(super) cause: Cause,
}

/// Where a finding comes from, which tells whose failure it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Cause {
    /// The report has no sound input, so it can't vouch for the run.
    Report,
    /// The job with this name didn't succeed.
    Job(String),
    /// The job of the section measured or compared something, and this is what
    /// came out.
    Verdict,
    /// What the job of the section uploads is missing or malformed. That
    /// follows from a job that failed, and is unsound after one that didn't.
    Artifact,
}

impl Finding {
    pub(super) fn fail(section: Section, message: impl Into<String>) -> Self {
        Self::new(Status::Fail, section, message)
    }

    pub(super) fn warn(section: Section, message: impl Into<String>) -> Self {
        Self::new(Status::Warn, section, message)
    }

    pub(super) fn new(severity: Status, section: Section, message: impl Into<String>) -> Self {
        Self {
            severity,
            section,
            message: message.into(),
            cause: Cause::Report,
        }
    }

    pub(super) fn caused_by(self, cause: Cause) -> Self {
        Self { cause, ..self }
    }
}

#[derive(Debug, Serialize)]
pub(super) struct Job {
    pub(super) name: String,
    /// `success`, `failure`, `cancelled`, or `skipped`.
    pub(super) result: String,
}

/// An artifact that the report reads.
#[derive(Debug, Serialize)]
pub(super) struct Artifact {
    pub(super) name: String,
    pub(super) section: Section,
    pub(super) status: ArtifactStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum ArtifactStatus {
    Read,
    /// The job that uploads it ran, and it isn't there.
    Missing,
    /// The run didn't need the job that uploads it.
    Skipped,
    /// One of its files doesn't parse, or it lacks one.
    Malformed,
}

#[derive(Debug, Serialize)]
pub(super) struct Binary {
    pub(super) platform: String,
    /// `debug`, `release`, or `dist`.
    pub(super) profile: &'static str,
    /// `vlie` or `vlied`.
    pub(super) name: &'static str,
    pub(super) bytes: u64,
}

#[derive(Debug, Default, Serialize)]
pub(super) struct CacheUse {
    pub(super) compiler: Vec<CompilerCache>,
}

/// What the compiler cache saved one job.
#[derive(Debug, Serialize)]
pub(super) struct CompilerCache {
    pub(super) name: String,
    pub(super) hits: Option<u64>,
    pub(super) misses: Option<u64>,
    pub(super) bytes: Option<u64>,
}

/// What the parts of the run found. A part that gave nothing is absent.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(super) struct Sections {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) corpus: Vec<Corpus>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) oracle: Vec<Oracle>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) lsp_budgets: Vec<Measurement>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) kotlin_probes: Vec<Measurement>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) memory: Vec<Measurement>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) references: Vec<Measurement>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) first_use: Vec<Trial>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) pgo_compare: Vec<PgoCompare>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) build_info: Option<BuildInfo>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) signing: Vec<Signing>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) attestation: Option<Attestation>,
}

/// The corpus check of one language.
#[derive(Debug, Serialize)]
pub(super) struct Corpus {
    pub(super) language: String,
    pub(super) projects: usize,
    pub(super) lines: u64,
    pub(super) duration_secs: f64,
    /// The highest peak of one project.
    pub(super) peak_rss_bytes: u64,
    /// The errors outside the known false positives.
    pub(super) errors: u64,
    /// The errors that no baseline names.
    pub(super) added: u64,
    pub(super) fixed: u64,
    pub(super) crashed: Vec<String>,
    pub(super) regressed: Vec<String>,
    pub(super) without_baseline: Vec<String>,
    pub(super) unsynced: Vec<String>,
    /// The projects whose job left no measurement. No figure has them.
    pub(super) without_result: Vec<String>,
}

/// One shard of a comparison with a compiler.
#[derive(Debug, Serialize)]
pub(super) struct Oracle {
    /// The suite and the shard, as in `kotlin-1-of-8`.
    pub(super) shard: String,
    /// The compilers and their versions.
    pub(super) compilers: Vec<String>,
    pub(super) counts: Vec<Count>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(super) struct Count {
    pub(super) name: String,
    pub(super) value: u64,
}

/// A benchmark record without its figures, which `performance` has.
#[derive(Debug, Serialize)]
pub(super) struct Measurement {
    pub(super) kind: String,
    pub(super) label: String,
    /// Whether the benchmark fails on a missed budget.
    pub(super) gated: bool,
    pub(super) conditions: Conditions,
    pub(super) inputs: Vec<Input>,
}

#[derive(Debug, Serialize)]
pub(super) struct Input {
    pub(super) name: String,
    pub(super) language: Option<String>,
    /// Why the input wasn't measured.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) invalid_reason: Option<String>,
}

/// One first use of a fresh installation, in seconds since its start.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Trial {
    pub(super) project: String,
    /// `cold` or `cached`: the state of the build tool's caches.
    pub(super) cache: String,
    pub(super) install_s: Option<f64>,
    pub(super) first_syntax_s: Option<f64>,
    pub(super) sync_end_s: Option<f64>,
    pub(super) first_correct_semantic_s: Option<f64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) checks_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) installed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) trusted: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) sync_accept_event: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) sync_start_event: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) first_syntax_event: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) sync_end_event: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) first_correct_semantic_event: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) error: Option<String>,
}

#[derive(Debug, Serialize)]
pub(super) struct PgoCompare {
    pub(super) platform: String,
    /// The passes that the optimized build has: `PGO`, `BOLT`, or both.
    pub(super) passes: Vec<String>,
    pub(super) runs: u32,
    pub(super) baseline_ms: f64,
    pub(super) optimized_ms: f64,
    /// The optimized time over the baseline's: less than 1 is faster.
    pub(super) ratio: f64,
}

#[derive(Debug, Serialize)]
pub(super) struct BuildInfo {
    pub(super) version: String,
    pub(super) build_id: String,
    pub(super) commit: String,
}

#[derive(Debug, Serialize)]
pub(super) struct Signing {
    pub(super) platform: String,
    pub(super) status: String,
    /// What the check of the final archive said, where one ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) verification: Option<String>,
}

/// The results of the jobs that attest the assets and check the attestations.
#[derive(Debug, Serialize)]
pub(super) struct Attestation {
    pub(super) provenance: Option<String>,
    pub(super) sbom: Option<String>,
    pub(super) verification: Option<String>,
}

#[derive(Debug, Default, Serialize)]
pub(super) struct Performance {
    /// The run whose figures these are compared with.
    pub(super) previous: Option<Run>,
    /// What keeps a record from a comparison, and what to know about one.
    pub(super) notes: Vec<String>,
    pub(super) figures: Vec<FigureReport>,
}

/// A figure that has a budget, or whose change is watched without one.
#[derive(Debug, Serialize)]
pub(super) struct FigureReport {
    pub(super) section: Section,
    pub(super) record: String,
    pub(super) input: String,
    pub(super) name: String,
    pub(super) unit: Unit,
    /// Whether every miss fails the run. One without a value or of a limit of
    /// zero does in any record.
    pub(super) gated: bool,
    /// The least of the runs, or the most of a count. Null when the
    /// measurement failed.
    pub(super) value: Option<f64>,
    pub(super) runs: usize,
    /// The slowest run over the fastest, less 1.
    pub(super) spread_percent: Option<f64>,
    pub(super) limit: Option<f64>,
    /// Whether a value equal to the limit meets it.
    pub(super) limit_inclusive: Option<bool>,
    /// The part of the limit that is left. A limit of zero has none.
    pub(super) headroom_percent: Option<f64>,
    /// Whether the figure meets its budget. One without a budget does.
    pub(super) met: bool,
    pub(super) change: Option<Change>,
    pub(super) status: Status,
}

/// A figure against the previous snapshot.
#[derive(Debug, PartialEq, Serialize)]
pub(super) struct Change {
    pub(super) previous: f64,
    pub(super) delta_percent: f64,
    /// The largest of both spreads and 5 %: the least change that the runs can
    /// support.
    pub(super) threshold_percent: f64,
    /// Whether the figure rose by more than the threshold.
    pub(super) regression: bool,
}
