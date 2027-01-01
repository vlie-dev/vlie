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

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

/// The language category of a corpus probe project.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProbeLanguage {
    /// Pure-Java repository holding no `.kt` sources.
    Java,
    /// Pure-Kotlin repository holding no `.java` sources.
    Kotlin,
    /// Repository holding both `.java` and `.kt` sources.
    Mixed,
}

/// Locate the Vlie workspace root relative to this crate's manifest directory.
pub fn workspace_root() -> Result<PathBuf> {
    Ok(Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .context("locating workspace root from CARGO_MANIFEST_DIR")?
        .to_path_buf())
}

/// The `release` build of `vlie`, which the nightly gates measure.
pub fn release_binary(root: &Path) -> Result<PathBuf> {
    let binary = root.join("target/release/vlie");
    binary.canonicalize().with_context(|| {
        format!(
            "no vlie binary at {}; build it with cargo build --release -p vlie -p vlied",
            binary.display()
        )
    })
}

/// The `vlie` binary to measure and its profile: the `dist` build, or
/// `release` with a warning, because `release` builds fast for the
/// development loop and runs 10 to 20% slower, so the two figures aren't
/// interchangeable.
pub fn benchmark_binary(root: &Path) -> Result<(PathBuf, &'static str)> {
    let dist = root.join("target/dist/vlie");
    if dist.exists() {
        return Ok((dist, "dist"));
    }
    let release = root.join("target/release/vlie");
    if release.exists() {
        let _ = writeln!(
            std::io::stderr(),
            "warning: measuring the `release` binary — it is built for fast \
             iteration, not for speed.\n         For a quotable figure: cargo build \
             --profile dist -p vlie -p vlied"
        );
        return Ok((release, "release"));
    }
    bail!(
        "no vlie binary found at {} or {}\nbuild one first: cargo build --profile dist -p vlie -p vlied",
        dist.display(),
        release.display()
    )
}

/// The environment variable that names the class of the runner a benchmark
/// runs on.
const RUNNER_CLASS: &str = "VLIE_BENCH_RUNNER_CLASS";

/// The conditions a figure was measured under (REQ-3920).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conditions {
    /// The commit measured, with `-dirty` when the tree had changes.
    pub revision: String,
    /// The build profile of the code measured: `dist`, `release` or `debug`.
    pub profile: String,
    /// The machine: OS, architecture and core count.
    pub machine: String,
    /// The pool of interchangeable machines the run was given one of, such as
    /// a hosted CI runner image, or `None` on a machine of its own.
    #[serde(default)]
    pub runner_class: Option<String>,
    /// The processor model, or `None` where the OS reports none.
    #[serde(default)]
    pub cpu_model: Option<String>,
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
    pub fn current(profile: &str, jobs: Option<usize>, cold: bool) -> Self {
        Self {
            revision: revision(Path::new(env!("CARGO_MANIFEST_DIR"))),
            profile: profile.to_string(),
            machine: machine(),
            runner_class: std::env::var(RUNNER_CLASS)
                .ok()
                .filter(|class| !class.trim().is_empty()),
            cpu_model: processor_model(),
            jobs: jobs.map_or_else(|| "auto".to_string(), |n| n.to_string()),
            cache: if cold { "cold" } else { "warm" }.to_string(),
            load: sysinfo::System::load_average()
                .ok()
                .map(|load| format!("{:.2}, {:.2}, {:.2}", load.one, load.five, load.fifteen)),
        }
    }

    /// One line naming every condition, for a report header.
    pub fn describe(&self) -> String {
        let class = self
            .runner_class
            .as_deref()
            .map_or(String::new(), |class| format!(", runner class {class}"));
        format!(
            "revision {}, profile {}, {} jobs, {} stub cache, on {}, CPU {}{class}, load {}",
            self.revision,
            self.profile,
            self.jobs,
            self.cache,
            self.machine,
            self.cpu(),
            self.load.as_deref().unwrap_or("unknown")
        )
    }

    /// The processor model for a report.
    pub fn cpu(&self) -> &str {
        self.cpu_model.as_deref().unwrap_or("unknown")
    }

    /// Whether a figure measured under these conditions compares with one
    /// measured under `other`. Two runs of one runner class compare whatever
    /// processor each was given, because the class hands out several. Without
    /// a class the processor decides, like every other condition. The
    /// revision and the load never do.
    pub fn comparable_with(&self, other: &Self) -> bool {
        let same_pool = match (&self.runner_class, &other.runner_class) {
            (Some(class), Some(other)) => class == other,
            (None, None) => self.cpu_model == other.cpu_model,
            _ => false,
        };
        same_pool
            && self.machine == other.machine
            && self.profile == other.profile
            && self.jobs == other.jobs
            && self.cache == other.cache
    }
}

/// What a figure measures, which decides how `bench compare` treats it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    /// Wall time in seconds, compared under REQ-3918.
    Seconds,
    /// Memory in bytes, compared under REQ-3918.
    Bytes,
    /// Counted work, which has no noise and is reported when it changes.
    Count,
    /// A share of another figure in the record, which `bench compare` leaves
    /// to that figure.
    Percent,
}

impl Unit {
    /// `value` for a Markdown report, a time in milliseconds.
    pub fn show(self, value: f64) -> String {
        match self {
            Unit::Seconds => format!("{:.3} ms", value * 1000.0),
            Unit::Bytes => format!("{value:.0} bytes"),
            Unit::Count => format!("{value:.0}"),
            Unit::Percent => format!("{value:.2}%"),
        }
    }
}

/// The budget a figure is judged against, in the figure's unit.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bound {
    pub limit: f64,
    /// Whether a figure that equals `limit` meets the budget.
    pub inclusive: bool,
}

impl Bound {
    /// A budget met up to and including `limit`.
    pub const fn at_most(limit: f64) -> Self {
        Self {
            limit,
            inclusive: true,
        }
    }

    /// A budget met only under `limit`.
    pub const fn below(limit: f64) -> Self {
        Self {
            limit,
            inclusive: false,
        }
    }

    /// Whether `value` meets the budget.
    pub fn admits(self, value: f64) -> bool {
        if self.inclusive {
            value <= self.limit
        } else {
            value < self.limit
        }
    }
}

/// One figure of one project: every run's value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Figure {
    pub name: String,
    pub unit: Unit,
    /// Every run's value; empty when the measurement failed.
    pub samples: Vec<f64>,
    /// The tightest budget the figure is judged against, if it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<Bound>,
}

impl Figure {
    pub fn new(name: impl Into<String>, unit: Unit, samples: Vec<f64>) -> Self {
        Self {
            name: name.into(),
            unit,
            samples,
            budget: None,
        }
    }

    /// The figure with the budget it's judged against, if any.
    pub fn with_budget(mut self, budget: impl Into<Option<Bound>>) -> Self {
        self.budget = budget.into();
        self
    }

    /// The one value a budget judges: the minimum of the runs, or the maximum
    /// of a count, which has no noise. `None` with no runs.
    pub fn measured(&self) -> Option<f64> {
        let stats = self.stats()?;
        Some(match self.unit {
            Unit::Count => stats.max,
            Unit::Seconds | Unit::Bytes | Unit::Percent => stats.min,
        })
    }

    /// Whether the figure meets its budget, if it has one. A figure with no
    /// runs misses it.
    pub fn meets_budget(&self) -> bool {
        self.budget
            .is_none_or(|budget| self.measured().is_some_and(|value| budget.admits(value)))
    }

    /// The minimum and spread of the runs, or `None` with no runs.
    pub fn stats(&self) -> Option<Stats> {
        Stats::of(&self.samples)
    }
}

/// One project's figures.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectRecord {
    /// Source languages of a known corpus probe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<ProbeLanguage>,
    /// A failed measurement condition; invalid projects have no figures.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invalid_reason: Option<String>,
    pub name: String,
    pub figures: Vec<Figure>,
}

impl ProjectRecord {
    pub fn figure(&self, name: &str) -> Option<&Figure> {
        self.figures.iter().find(|f| f.name == name)
    }
}

/// A whole run of a local benchmark subcommand.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// Subcommand kind (for example `check`, `edit`, `lsp`, `lsp-gate`, `parse`).
    pub kind: String,
    /// The name the run was saved under, beside its revision.
    pub label: String,
    /// Whether the run fails when a figure misses its budget. An ungated
    /// record's budgets are goals the run only reports.
    #[serde(default)]
    pub gated: bool,
    pub conditions: Conditions,
    pub projects: Vec<ProjectRecord>,
}

impl Record {
    /// Write the record to `target/bench/<revision>-<label>.json`, returning
    /// the path.
    pub fn save(&self, root: &Path) -> Result<PathBuf> {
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
    pub fn load(root: &Path, name: &str) -> Result<Self> {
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
pub struct Stats {
    pub min: f64,
    pub max: f64,
}

impl Stats {
    pub fn of(samples: &[f64]) -> Option<Self> {
        let mut values = samples.iter().copied().filter(|v| v.is_finite());
        let first = values.next()?;
        let (min, max) = values.fold((first, first), |(lo, hi), v| (lo.min(v), hi.max(v)));
        Some(Self { min, max })
    }

    /// The spread between the slowest and fastest run, as a fraction of the
    /// fastest.
    pub fn spread(&self) -> f64 {
        if self.min <= 0.0 {
            return 0.0;
        }
        (self.max - self.min) / self.min
    }
}

/// The commit the checkout of `dir` is at, marked `-dirty` when the tree has
/// uncommitted changes, so a figure taken on a working tree says so. It's this
/// checkout's whatever directory the benchmark runs from.
fn revision(dir: &Path) -> String {
    let head = Command::new("git")
        .current_dir(dir)
        .args(["rev-parse", "--short=12", "HEAD"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .unwrap_or_else(|| "unknown".to_string());
    let dirty = Command::new("git")
        .current_dir(dir)
        .args(["status", "--porcelain", "--untracked-files=no"])
        .output()
        .ok()
        .is_some_and(|out| out.status.success() && !out.stdout.is_empty());
    if dirty { format!("{head}-dirty") } else { head }
}

/// The machine beside its processor model: OS, architecture and core count.
fn machine() -> String {
    let cores = std::thread::available_parallelism().map_or(0, |n| n.get());
    format!(
        "{} {}, {cores} cores",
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
            gated: false,
            conditions: Conditions {
                revision: "0123456789ab".into(),
                profile: "release".into(),
                machine: "linux x86_64, 4 cores".into(),
                runner_class: None,
                cpu_model: Some("test".into()),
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
        measured.projects[0].language = Some(ProbeLanguage::Kotlin);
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
             on linux x86_64, 4 cores, CPU test, load 0.50, 1.25, 2.00"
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

    /// REQ-3920: the runner class and the processor model are fields of their
    /// own, and a budget keeps its bound beside the figure.
    #[test]
    fn a_saved_record_keeps_its_runner_class_and_budgets() {
        let mut measured = record(None);
        measured.gated = true;
        measured.conditions.runner_class = Some("hosted".into());
        measured.projects[0].figures = vec![
            Figure::new("p95 hover", Unit::Seconds, vec![0.01]).with_budget(Bound::below(0.05)),
            Figure::new("growth", Unit::Percent, vec![]).with_budget(Bound::at_most(10.0)),
        ];
        let root = tempfile::tempdir().unwrap();
        let path = measured.save(root.path()).unwrap();
        assert_eq!(
            Record::load(root.path(), path.to_str().unwrap()).unwrap(),
            measured
        );

        let json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(json["gated"], true);
        assert_eq!(json["conditions"]["runner_class"], "hosted");
        assert_eq!(json["conditions"]["cpu_model"], "test");
        assert_eq!(json["conditions"]["machine"], "linux x86_64, 4 cores");
        let figures = &json["projects"][0]["figures"];
        assert_eq!(
            figures[0]["budget"],
            serde_json::json!({"limit": 0.05, "inclusive": false})
        );
        assert_eq!(figures[1]["unit"], "percent");
        assert!(
            measured
                .conditions
                .describe()
                .contains("CPU test, runner class hosted, load")
        );
    }

    /// A record whose machine still holds the processor and the runner class
    /// loads with neither, and only a record with the same text compares.
    #[test]
    fn a_record_without_a_processor_field_loads() {
        let mut saved = serde_json::to_value(record(None)).unwrap();
        saved.as_object_mut().unwrap().remove("gated");
        let conditions = saved["conditions"].as_object_mut().unwrap();
        conditions.remove("runner_class");
        conditions.remove("cpu_model");
        conditions["machine"] = "hosted: linux x86_64 test, 4 cores".into();
        let loaded: Record = serde_json::from_value(saved).unwrap();
        assert!(!loaded.gated);
        assert_eq!(loaded.conditions.runner_class, None);
        assert_eq!(loaded.conditions.cpu_model, None);
        assert!(loaded.conditions.comparable_with(&loaded.conditions));
        assert!(!loaded.conditions.comparable_with(&record(None).conditions));
    }

    #[test]
    fn the_runner_class_stands_for_the_processor_model() {
        let base = record(None).conditions;
        let mut other = base.clone();
        other.cpu_model = Some("another".into());
        assert!(!base.comparable_with(&other));

        let hosted = |conditions: &Conditions, class: &str| Conditions {
            runner_class: Some(class.into()),
            ..conditions.clone()
        };
        assert!(hosted(&base, "a").comparable_with(&hosted(&other, "a")));
        assert!(!hosted(&base, "a").comparable_with(&hosted(&base, "b")));
        assert!(!hosted(&base, "a").comparable_with(&base));
        let mut resized = hosted(&base, "a");
        resized.machine = "linux x86_64, 2 cores".into();
        assert!(!hosted(&base, "a").comparable_with(&resized));
    }

    #[test]
    fn a_budget_judges_the_fastest_run_and_the_highest_count() {
        let time =
            |samples| Figure::new("t", Unit::Seconds, samples).with_budget(Bound::below(0.05));
        assert!(time(vec![0.09, 0.04]).meets_budget());
        assert!(!time(vec![0.09, 0.05]).meets_budget());
        assert!(!time(vec![]).meets_budget());
        let count =
            |samples| Figure::new("c", Unit::Count, samples).with_budget(Bound::at_most(0.0));
        assert!(count(vec![0.0, 0.0]).meets_budget());
        assert!(!count(vec![0.0, 1.0]).meets_budget());
        assert!(Figure::new("none", Unit::Count, vec![]).meets_budget());
    }

    /// The revision is that of the directory asked for, not of the one the
    /// benchmark runs from, which can be another project's checkout.
    #[test]
    fn a_revision_is_that_of_the_checkout_asked_for() {
        let outside = tempfile::tempdir().unwrap();
        assert_eq!(revision(outside.path()), "unknown");
        assert_ne!(revision(Path::new(env!("CARGO_MANIFEST_DIR"))), "unknown");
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
