// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the report reads from the files of the other tools. Each type names the
//! fields that the report uses, and an unknown field is ignored.

use std::collections::BTreeMap;

use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};

/// A job in the `needs` context.
#[derive(Debug, Deserialize)]
pub(super) struct NeededJob {
    pub(super) result: String,
    #[serde(default)]
    pub(super) outputs: BTreeMap<String, String>,
}

/// A record of `vlie-bench bench`.
#[derive(Debug, Deserialize)]
pub(super) struct Record {
    pub(super) kind: String,
    pub(super) label: String,
    /// Whether the benchmark fails on a missed budget.
    #[serde(default)]
    pub(super) gated: bool,
    pub(super) conditions: Conditions,
    pub(super) projects: Vec<Project>,
}

/// What a record was measured under.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Conditions {
    pub(super) revision: Option<String>,
    pub(super) profile: Option<String>,
    pub(super) machine: Option<String>,
    pub(super) runner_class: Option<String>,
    pub(super) cpu_model: Option<String>,
    pub(super) jobs: Option<String>,
    pub(super) cache: Option<String>,
    pub(super) load: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct Project {
    pub(super) name: String,
    pub(super) language: Option<String>,
    pub(super) invalid_reason: Option<String>,
    pub(super) figures: Vec<Figure>,
}

#[derive(Debug, Deserialize)]
pub(super) struct Figure {
    pub(super) name: String,
    pub(super) unit: Unit,
    /// One value for each run, and none when the measurement failed.
    pub(super) samples: Vec<f64>,
    pub(super) budget: Option<Budget>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Unit {
    Seconds,
    Bytes,
    Count,
    Percent,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub(super) struct Budget {
    pub(super) limit: f64,
    /// Whether a value equal to the limit meets it.
    pub(super) inclusive: bool,
}

/// `report.json` of `vlie-corpus check-corpus-report`.
#[derive(Debug, Deserialize)]
pub(super) struct CorpusRun {
    pub(super) projects: Vec<CorpusProject>,
    /// The projects that the run was asked to check, and whose job left no
    /// measurement.
    #[serde(default)]
    pub(super) without_result: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct CorpusProject {
    pub(super) name: String,
    pub(super) sync: String,
    pub(super) duration_secs: f64,
    pub(super) peak_rss_bytes: u64,
    pub(super) lines: u64,
    pub(super) counted: u64,
    pub(super) added: u64,
    #[serde(default)]
    pub(super) fixed: u64,
    pub(super) regressed: bool,
    pub(super) crashed: bool,
    #[serde(default = "yes")]
    pub(super) has_baseline: bool,
    /// The run only checked that two runs agree.
    #[serde(default)]
    pub(super) determinism: bool,
}

/// A record from before baselines were optional has one.
fn yes() -> bool {
    true
}

/// A report of `vlie-oracle oracle`: of the Kotlin compiler's test data, with
/// `summary`, or of the examples of `javac`, with `javac`. One flat type reads
/// both, as an untagged enum would hold the whole file, with every inferred
/// type, in memory.
#[derive(Debug, Deserialize)]
pub(super) struct OracleRun {
    #[serde(default)]
    pub(super) versions: BTreeMap<String, String>,
    pub(super) summary: Option<BTreeMap<String, u64>>,
    #[serde(default)]
    pub(super) failed_runs: Vec<IgnoredAny>,
    #[serde(default)]
    pub(super) invalid_comparisons: Vec<IgnoredAny>,
    pub(super) javac: Option<String>,
    #[serde(default)]
    pub(super) examples: u64,
    #[serde(default)]
    pub(super) keys: BTreeMap<String, KeyTally>,
    #[serde(default)]
    pub(super) level_false_positive: u64,
    #[serde(default)]
    pub(super) level_false_negative: u64,
    #[serde(default)]
    pub(super) warning_only_lines_with_vlie_error: u64,
}

#[derive(Debug, Deserialize)]
pub(super) struct KeyTally {
    pub(super) verdicts: BTreeMap<String, u64>,
}

/// The times of a build with optimization passes and of the plain one.
#[derive(Debug, Deserialize)]
pub(super) struct PgoTimes {
    pub(super) platform: String,
    pub(super) passes: Vec<String>,
    pub(super) runs: u32,
    pub(super) baseline_ms: f64,
    pub(super) optimized_ms: f64,
}

#[derive(Debug, Deserialize)]
pub(super) struct BuildInfoFile {
    pub(super) version: String,
    pub(super) build_id: String,
    pub(super) commit: String,
    /// The signing status by platform.
    pub(super) signing: BTreeMap<String, String>,
}

/// What a job says about its compiler cache: the output of
/// `sccache --show-stats --stats-format json`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct CacheFile {
    pub(super) name: Option<String>,
    pub(super) stats: Option<SccacheStats>,
    pub(super) cache_size: Option<u64>,
}

/// Compiling subjects from the coverage plan, including jobs that never
/// managed to upload cache statistics.
#[derive(Debug, Deserialize)]
pub(super) struct CachePlan {
    pub(super) jobs: Vec<CacheJob>,
}

#[derive(Debug, Deserialize)]
pub(super) struct CacheJob {
    pub(super) name: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct SccacheStats {
    pub(super) cache_hits: SccacheCounts,
    pub(super) cache_misses: SccacheCounts,
}

/// The requests by language.
#[derive(Debug, Deserialize)]
pub(super) struct SccacheCounts {
    pub(super) counts: BTreeMap<String, u64>,
}
