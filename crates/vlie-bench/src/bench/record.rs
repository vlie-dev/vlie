// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A benchmark run's figures, as written to `target/bench/` and read back by
//! `bench compare`.
//!
//! A run is never committed: a timing taken on one machine doesn't compare
//! with one taken on another, so the base and the change are measured in the
//! same session and only their comparison goes into the pull request
//! (ADR-0406). Every record names the conditions it was measured under
//! (REQ-3920), so two records with different conditions can be told apart.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

/// The conditions a figure was measured under (REQ-3920).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Conditions {
    /// The commit measured, with `-dirty` when the tree had changes.
    pub revision: String,
    /// The build profile of the code measured: `dist`, `release` or `debug`.
    pub profile: String,
    /// The machine: OS, architecture, processor and core count.
    pub machine: String,
    /// The analysis worker count, or `auto`.
    pub jobs: String,
    /// `cold` when the stub cache was cleared before every run, else `warm`.
    pub cache: String,
    /// The machine's 1, 5 and 15 minute load averages when the run began,
    /// which tells contention apart from work of the code measured.
    #[serde(default)]
    pub load: Option<String>,
}

impl Conditions {
    /// The conditions of a run measured now, in this checkout.
    pub(crate) fn current(profile: &str, jobs: Option<usize>, cold: bool) -> Self {
        Self {
            revision: revision(),
            profile: profile.to_string(),
            machine: machine(),
            jobs: jobs.map_or_else(|| "auto".to_string(), |n| n.to_string()),
            cache: if cold { "cold" } else { "warm" }.to_string(),
            load: sysinfo::System::load_average()
                .ok()
                .map(|load| format!("{:.2}, {:.2}, {:.2}", load.one, load.five, load.fifteen)),
        }
    }

    /// One line naming every condition, for a report header.
    pub(crate) fn describe(&self) -> String {
        format!(
            "revision {}, profile {}, {} jobs, {} stub cache, on {}, load {}",
            self.revision,
            self.profile,
            self.jobs,
            self.cache,
            self.machine,
            self.load.as_deref().unwrap_or("unknown")
        )
    }
}

/// What a figure measures, which decides how `bench compare` treats it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Unit {
    /// Wall time in seconds, compared under REQ-3918.
    Seconds,
    /// Memory in bytes, compared under REQ-3918.
    Bytes,
    /// Counted work, which has no noise and is reported when it changes.
    Count,
}

/// One figure of one project: every run's value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Figure {
    pub name: String,
    pub unit: Unit,
    pub samples: Vec<f64>,
}

impl Figure {
    pub(crate) fn new(name: impl Into<String>, unit: Unit, samples: Vec<f64>) -> Self {
        Self {
            name: name.into(),
            unit,
            samples,
        }
    }

    /// The minimum and spread of the runs, or `None` with no runs.
    pub(crate) fn stats(&self) -> Option<Stats> {
        Stats::of(&self.samples)
    }
}

/// One project's figures.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct ProjectRecord {
    /// Source languages of a known corpus probe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<super::probe::ProbeLanguage>,
    /// A failed measurement condition; invalid projects have no figures.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invalid_reason: Option<String>,
    pub name: String,
    pub figures: Vec<Figure>,
}

impl ProjectRecord {
    pub(crate) fn figure(&self, name: &str) -> Option<&Figure> {
        self.figures.iter().find(|f| f.name == name)
    }
}

/// A whole run of a local benchmark subcommand.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Record {
    /// Subcommand kind (for example `check`, `edit`, `lsp`, `lsp-gate`, `parse`).
    pub kind: String,
    /// The name the run was saved under, beside its revision.
    pub label: String,
    pub conditions: Conditions,
    pub projects: Vec<ProjectRecord>,
}

impl Record {
    /// Write the record to `target/bench/<revision>-<label>.json`, returning
    /// the path.
    pub(crate) fn save(&self, root: &Path) -> Result<PathBuf> {
        ensure!(
            !self.label.is_empty()
                && !self.label.contains('/')
                && !self.label.contains('\\')
                && !self.label.contains(".."),
            "invalid benchmark label {:?}: must be a non-empty file-name segment",
            self.label
        );
        let dir = root.join("target/bench");
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        let path = dir.join(format!("{}-{}.json", self.conditions.revision, self.label));
        let json = serde_json::to_string_pretty(self).context("serializing the bench record")?;
        std::fs::write(&path, json).with_context(|| format!("writing {}", path.display()))?;
        Ok(path)
    }

    /// Read a record from `name`: a path, or a file name under
    /// `target/bench/` with or without its `.json`.
    pub(crate) fn load(root: &Path, name: &str) -> Result<Self> {
        let direct = PathBuf::from(name);
        let path = if direct.exists() {
            direct
        } else {
            let file = if name.ends_with(".json") {
                name.to_string()
            } else {
                format!("{name}.json")
            };
            root.join("target/bench").join(file)
        };
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))
    }
}

/// The minimum of repeated runs and their spread (REQ-7060, REQ-7062).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Stats {
    pub min: f64,
    pub max: f64,
}

impl Stats {
    pub(crate) fn of(samples: &[f64]) -> Option<Self> {
        let mut values = samples.iter().copied().filter(|v| v.is_finite());
        let first = values.next()?;
        let (min, max) = values.fold((first, first), |(lo, hi), v| (lo.min(v), hi.max(v)));
        Some(Self { min, max })
    }

    /// The spread between the slowest and fastest run, as a fraction of the
    /// fastest.
    pub(crate) fn spread(&self) -> f64 {
        if self.min <= 0.0 {
            return 0.0;
        }
        (self.max - self.min) / self.min
    }
}

/// The commit this checkout is at, marked `-dirty` when the tree has
/// uncommitted changes, so a figure taken on a working tree says so.
fn revision() -> String {
    let head = Command::new("git")
        .args(["rev-parse", "--short=12", "HEAD"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .unwrap_or_else(|| "unknown".to_string());
    let dirty = Command::new("git")
        .args(["status", "--porcelain", "--untracked-files=no"])
        .output()
        .ok()
        .is_some_and(|out| out.status.success() && !out.stdout.is_empty());
    if dirty { format!("{head}-dirty") } else { head }
}

/// The machine, as far as a figure needs it to be compared: OS, architecture,
/// processor model where the OS reports one, and core count.
fn machine() -> String {
    let cores = std::thread::available_parallelism().map_or(0, |n| n.get());
    let model = processor_model().unwrap_or_else(|| "unknown processor".to_string());
    format!(
        "{} {} {model}, {cores} cores",
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

fn processor_model() -> Option<String> {
    if cfg!(target_os = "macos") {
        let out = Command::new("sysctl")
            .args(["-n", "machdep.cpu.brand_string"])
            .output()
            .ok()?;
        let model = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return (!model.is_empty()).then_some(model);
    }
    let cpuinfo = std::fs::read_to_string("/proc/cpuinfo").ok()?;
    cpuinfo
        .lines()
        .find(|line| line.starts_with("model name"))
        .and_then(|line| line.split_once(':'))
        .map(|(_, model)| model.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_take_the_minimum_and_the_spread_against_it() {
        let stats = Stats::of(&[1.2, 1.0, 1.1]).unwrap();
        assert_eq!(stats.min, 1.0);
        assert!((stats.spread() - 0.2).abs() < 1e-9);
    }

    fn record(load: Option<&str>) -> Record {
        Record {
            kind: "lsp".into(),
            label: "test".into(),
            conditions: Conditions {
                revision: "0123456789ab".into(),
                profile: "release".into(),
                machine: "linux x86_64 test, 4 cores".into(),
                jobs: "auto".into(),
                cache: "warm".into(),
                load: load.map(str::to_owned),
            },
            projects: vec![ProjectRecord {
                language: None,
                invalid_reason: None,
                name: "p (java)".into(),
                figures: vec![Figure::new("index", Unit::Seconds, vec![1.5, 1.25])],
            }],
        }
    }

    #[test]
    fn project_record_retains_language_and_invalid_reason() {
        let mut measured = record(None);
        measured.projects[0].language = Some(super::super::probe::ProbeLanguage::Kotlin);
        measured.projects[0].invalid_reason = Some("cold condition failed".to_string());
        measured.projects[0].figures.clear();
        let json = serde_json::to_string(&measured).unwrap();
        assert!(json.contains(r#""language":"kotlin""#));
        let decoded: Record = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, measured);
    }

    /// REQ-3920: a saved record reads back with the load it was measured
    /// under, and the report header names it.
    #[test]
    fn a_saved_record_keeps_its_load() {
        let root = tempfile::tempdir().unwrap();
        let measured = record(Some("0.50, 1.25, 2.00"));
        let path = measured.save(root.path()).unwrap();
        assert_eq!(
            path,
            root.path().join("target/bench/0123456789ab-test.json")
        );
        let loaded = Record::load(root.path(), "0123456789ab-test").unwrap();
        assert_eq!(loaded, measured);
        assert_eq!(
            loaded.conditions.describe(),
            "revision 0123456789ab, profile release, auto jobs, warm stub cache, \
             on linux x86_64 test, 4 cores, load 0.50, 1.25, 2.00"
        );
    }

    /// REQ-3920: a record saved without a load still reads, and its header
    /// says that the load is unknown.
    #[test]
    fn a_record_without_a_load_reads_as_unknown() {
        let mut saved = serde_json::to_value(record(Some("0.50, 1.25, 2.00"))).unwrap();
        let removed = saved["conditions"].as_object_mut().unwrap().remove("load");
        assert!(removed.is_some());
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("old.json");
        std::fs::write(&path, saved.to_string()).unwrap();
        let loaded = Record::load(root.path(), path.to_str().unwrap()).unwrap();
        assert_eq!(loaded, record(None));
        assert!(loaded.conditions.describe().ends_with(", load unknown"));
    }

    #[test]
    fn stats_of_no_runs_is_none() {
        assert_eq!(Stats::of(&[]), None);
    }

    #[test]
    fn save_rejects_empty_or_path_traversal_labels() {
        let root = tempfile::tempdir().unwrap();
        for bad in ["", "../escape", "a/b", r"a\b"] {
            let mut rec = record(None);
            rec.label = bad.to_string();
            assert!(rec.save(root.path()).is_err(), "label: {bad:?}");
        }
    }
}
