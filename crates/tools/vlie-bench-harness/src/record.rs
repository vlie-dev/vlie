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
use vlie_core::process::{OsProcessRunner, ProcessRequest, ProcessRunner};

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

/// Locate the active Vlie workspace root via
/// [`vlie_xtask_core::workspace::workspace_root`], preferring the caller's
/// checkout from the current working directory, then the running executable,
/// and falling back to the compile-time manifest directory.
pub fn workspace_root() -> Result<PathBuf> {
    vlie_xtask_core::workspace::workspace_root()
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
    /// Keep only memory, counters and correctness figures for automated checks.
    pub fn retain_checks(&mut self) {
        for project in &mut self.projects {
            project
                .figures
                .retain(|figure| figure.unit != Unit::Seconds);
        }
    }

    /// Write to `out` the retained non-time figures of a checks-only run.
    pub fn write_checks(&self, out: &mut dyn std::io::Write) {
        for project in &self.projects {
            let _ = writeln!(out, "{}", project.name);
            for figure in &project.figures {
                let value = figure
                    .measured()
                    .map_or_else(|| "missing".to_owned(), |value| figure.unit.show(value));
                let _ = writeln!(out, "  {}: {value}", figure.name);
            }
        }
    }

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

/// The commit the checkout of `dir` is at, or `unknown`, marked `-dirty` when
/// the tree has uncommitted changes, so a figure taken on a working tree says
/// so. It's this checkout's whatever directory the benchmark runs from.
pub fn revision(dir: &Path) -> String {
    revision_with(&OsProcessRunner, dir)
}

/// [`revision`], asking `git` through `runner`.
pub fn revision_with(runner: &dyn ProcessRunner, dir: &Path) -> String {
    let git = |args: &[&str]| {
        let mut request = ProcessRequest::new("git");
        request.current_dir = Some(dir.to_path_buf());
        request.args = args.iter().map(Into::into).collect();
        runner.output(&request).ok().filter(|out| out.success)
    };
    let head = git(&["rev-parse", "--short=12", "HEAD"]).map_or_else(
        || "unknown".to_string(),
        |out| String::from_utf8_lossy(&out.stdout).trim().to_string(),
    );
    let dirty = git(&["status", "--porcelain", "--untracked-files=no"])
        .is_some_and(|out| !out.stdout.is_empty());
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
