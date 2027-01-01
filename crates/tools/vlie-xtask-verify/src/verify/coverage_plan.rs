// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The jobs of a coverage run. The crates and their tools come from the
//! workspace and the fixtures from the gold trees, so no list of either is
//! kept.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};

use super::graph::WorkspaceGraph;
use super::jobs::TestTool;
use super::scope::ChangeScope;
use super::selection;
use vlie_xtask_core::workspace::git;

const LANGUAGES: [&str; 2] = ["java", "kotlin"];
/// The most jobs of one kind and language of fixtures, and how many fixtures
/// each gets before another one starts.
const GOLD_JOBS: usize = 8;
const FIXTURES_PER_JOB: usize = 150;
/// Each crate is built and measured on its own. In CI run 53122666182, the
/// eight shared unit jobs took between 18 and 29 minutes, with individual
/// crate measurements ranging from seconds to over seven minutes. Spread
/// the dependency-heavy packages across more jobs as the workspace grows.
const UNIT_JOBS: usize = 12;
const CRATES_PER_JOB: usize = 4;

/// Which packages and fixtures a coverage run measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Changed,
    Full,
}

/// The published coverage job plan and package inventory.
#[derive(Debug, Serialize, Deserialize)]
pub struct Plan {
    pub commit: String,
    pub tree: String,
    pub mode: Mode,
    pub jobs: Vec<Job>,
    /// Every crate of the workspace.
    pub crates: BTreeMap<String, CrateInfo>,
}

/// The role and source location of one workspace package.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct CrateInfo {
    /// The folder from the root of the repository, empty at the root.
    pub dir: String,
    /// A crate with the tools for tests, which is no part of the product.
    pub test_crate: bool,
    /// The gold runners render their fixtures with its code.
    pub analysis: bool,
    pub integration_targets: Vec<String>,
    /// Production dependencies exercised by this package’s tests.
    #[serde(default)]
    pub test_dependencies: BTreeSet<String>,
}

impl CrateInfo {
    /// The folder of its sources from the root of the repository.
    pub fn prefix(&self) -> String {
        if self.dir.is_empty() {
            "src/".to_owned()
        } else {
            format!("{}/", self.dir)
        }
    }
}

/// A single coverage job, with its work and tools.
#[derive(Debug, Serialize, Deserialize)]
pub struct Job {
    pub name: String,
    #[serde(flatten)]
    pub work: Work,
    /// The tools to install, by their names in `mise.toml`.
    pub mise: String,
    /// The tools to install from `tests/toolchains/sync`.
    pub sync: String,
    pub tools: BTreeSet<TestTool>,
    /// The same filter and partition used by the ordinary crate test jobs.
    #[serde(default)]
    pub filter: String,
    #[serde(default)]
    pub partition: String,
    /// The job whose compiler cache `main` keeps for the gold runners.
    #[serde(rename = "save-cache")]
    pub save_cache: bool,
}

/// The work a job measures.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Work {
    /// The unit tests of these crates.
    Unit { crates: Vec<String> },
    /// A share of the fixtures of one gold tree and language.
    Gold {
        suite: Suite,
        language: String,
        shard: usize,
        shards: usize,
    },
}

/// One gold fixture runner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Suite {
    Diagnostics,
    Layers,
    Pipeline,
}

impl Suite {
    const ALL: [Self; 3] = [Self::Diagnostics, Self::Layers, Self::Pipeline];

    pub fn name(self) -> &'static str {
        match self {
            Self::Diagnostics => "diagnostics",
            Self::Layers => "layers",
            Self::Pipeline => "pipeline",
        }
    }
}

impl Job {
    fn new(name: String, work: Work, tools: BTreeSet<TestTool>) -> Self {
        let named = |pin: fn(TestTool) -> Option<&'static str>| {
            let names: Vec<_> = tools.iter().filter_map(|tool| pin(*tool)).collect();
            names.join(" ")
        };
        Self {
            name,
            work,
            mise: named(TestTool::mise),
            sync: named(TestTool::sync_toolchain),
            tools,
            filter: String::new(),
            partition: String::new(),
            save_cache: false,
        }
    }
}

/// A job for each crate whose tests run builds, which take minutes. The others
/// share jobs by estimated build work, using the current dependency graph
/// rather than fixed weights for named packages.
fn unit_jobs(selected: &BTreeSet<String>, graph: &WorkspaceGraph) -> Result<Vec<Job>> {
    let tools = |krate: &str| graph.test_tools.get(krate).into_iter().flatten().copied();
    let (slow, quick): (Vec<_>, Vec<_>) = selected
        .iter()
        .cloned()
        .partition(|krate| graph.test_splits.contains_key(krate) || tools(krate).any(TestTool::is_build_tool));
    let shards = quick.len().div_ceil(CRATES_PER_JOB).min(UNIT_JOBS);
    let weights = quick
        .into_iter()
        .map(|krate| {
            // Each measurement has its own report, and the nextest build
            // includes test dependencies and executable targets. A larger
            // closure estimates more compilation/linking work. The runner
            // also reuses artifacts between packages in the same job.
            let dependencies = graph.tested_dependency_closure(&BTreeSet::from([krate.clone()]))?;
            Ok((krate, 1 + dependencies.len()))
        })
        .collect::<Result<Vec<_>>>()?;
    let shared = balance_unit_jobs(weights, shards)
        .into_iter()
        .enumerate()
        .map(|(index, share)| (format!("unit-{}-of-{shards}", index + 1), share));
    let mut jobs: Vec<_> = shared.map(|(name, crates)| {
        let tools = crates.iter().flat_map(|krate| tools(krate)).collect();
        Job::new(name, Work::Unit { crates }, tools)
    }).collect();
    for krate in slow {
        let work = || Work::Unit { crates: vec![krate.clone()] };
        if let Some(split) = graph.test_splits.get(&krate) {
            let mut rest = String::new();
            if let Some(group) = &split.group {
                rest = format!("not ({})", group.filter);
                let mut job = Job::new(format!("unit-{krate}-{}", group.name), work(), group.test_tools.iter().copied().collect());
                job.filter = group.filter.clone();
                jobs.push(job);
            }
            let count = split.jobs.get();
            for part in 1..=count {
                let mut job = Job::new(format!("unit-{krate}-{part}-of-{count}"), work(), split.tools.iter().copied().collect());
                job.filter = rest.clone();
                if count > 1 { job.partition = format!("slice:{part}/{count}"); }
                jobs.push(job);
            }
        } else {
            jobs.push(Job::new(format!("unit-{krate}"), work(), tools(&krate).collect()));
        }
    }
    Ok(jobs)
}

fn balance_unit_jobs(mut weights: Vec<(String, usize)>, shards: usize) -> Vec<Vec<String>> {
    weights.sort_by(|(a, aw), (b, bw)| bw.cmp(aw).then_with(|| a.cmp(b)));
    let mut shares = vec![(0, Vec::new()); shards];
    for (krate, weight) in weights {
        if let Some((total, share)) = shares.iter_mut().min_by_key(|(total, _)| *total) {
            *total += weight;
            share.push(krate);
        }
    }
    shares.into_iter().map(|(_, share)| share).collect()
}

/// The fixtures of one gold tree and language, as the gold runners name them.
pub fn fixtures(root: &Path, suite: Suite, language: &str) -> Result<Vec<String>> {
    if suite == Suite::Layers {
        let tree = root.join("tests/layers");
        let mut found = Vec::new();
        for layer in std::fs::read_dir(&tree).context("listing tests/layers")? {
            let folder = layer?.path().join(language);
            if folder.is_dir() {
                sources(&folder, &mut found)?;
            }
        }
        found.sort();
        return Ok(found);
    }
    let prefix = format!("tests/{}/{language}/", suite.name());
    let all = selection::all(root)?;
    Ok(all
        .into_iter()
        .filter(|path| path.starts_with(&prefix))
        .collect())
}

fn sources(folder: &Path, found: &mut Vec<String>) -> Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            sources(&path, found)?;
        } else if path
            .extension()
            .is_some_and(|e| ["java", "kt", "kts"].iter().any(|known| e == *known))
        {
            found.push(path.to_string_lossy().into_owned());
        }
    }
    Ok(())
}

/// The jobs of the gold fixtures.
fn gold_jobs(root: &Path) -> Result<Vec<Job>> {
    let mut jobs = Vec::new();
    for suite in Suite::ALL {
        for language in LANGUAGES {
            let count = fixtures(root, suite, language)?.len();
            if count == 0 {
                continue;
            }
            // The layer runner takes no list of fixtures, so it isn't split.
            let shards = if suite == Suite::Layers {
                1
            } else {
                count.div_ceil(FIXTURES_PER_JOB).min(GOLD_JOBS)
            };
            for shard in 1..=shards {
                let work = Work::Gold {
                    suite,
                    language: language.to_owned(),
                    shard,
                    shards,
                };
                let name = format!("gold-{}-{language}-{shard}-of-{shards}", suite.name());
                let tools = [TestTool::Jdk, TestTool::Gold].into();
                jobs.push(Job::new(name, work, tools));
            }
        }
    }
    Ok(jobs)
}

/// The plan of a run that measures the unit tests of `changed`, or of every
/// crate and every fixture without it.
fn make(
    root: &Path,
    graph: &WorkspaceGraph,
    changed: Option<&BTreeSet<String>>,
    (commit, tree): (String, String),
) -> Result<Plan> {
    let crates: BTreeMap<_, _> = graph
        .crate_dirs()
        .map(|(dir, name)| {
            let info = CrateInfo {
                dir: dir.to_owned(),
                test_crate: dir.starts_with("tests/crates/") || graph.test_crates.contains(name),
                analysis: graph.gold_crates.contains(name),
                test_dependencies: graph.tested_dependency_closure(&BTreeSet::from([name.to_owned()]))?,
                integration_targets: graph
                    .integration_targets
                    .get(name)
                    .cloned()
                    .unwrap_or_default(),
            };
            Ok((name.to_owned(), info))
        })
        .collect::<Result<_>>()?;
    let selected = changed.unwrap_or(&graph.all_packages);
    let mut jobs = unit_jobs(selected, graph)?;
    let planned: Vec<_> = jobs
        .iter()
        .flat_map(|job| match &job.work {
            Work::Unit { crates } => crates.as_slice(),
            Work::Gold { .. } => &[],
        })
        .cloned()
        .collect();
    ensure!(
        planned.into_iter().collect::<BTreeSet<_>>() == *selected,
        "unit coverage jobs must cover every selected package"
    );
    if changed.is_none() {
        jobs.extend(gold_jobs(root)?);
    }
    // The gold jobs share most of what they build, so the first of them saves
    // the cache of all. A unit job builds its own crates alone, so a push to
    // `main` fills theirs.
    let gold = jobs
        .iter_mut()
        .find(|job| matches!(job.work, Work::Gold { .. }));
    if let Some(job) = gold {
        job.save_cache = true;
    }
    Ok(Plan {
        commit,
        tree,
        mode: if changed.is_some() {
            Mode::Changed
        } else {
            Mode::Full
        },
        jobs,
        crates,
    })
}

/// The commit and tree that a plan describes.
pub fn checked_out(root: &Path) -> Result<(String, String)> {
    let output = git(root, ["rev-parse", "HEAD", "HEAD^{tree}"])?;
    let output = String::from_utf8(output)?;
    let mut lines = output.lines().map(str::to_owned);
    match (lines.next(), lines.next()) {
        (Some(commit), Some(tree)) => Ok((commit, tree)),
        _ => anyhow::bail!("git can't name the commit"),
    }
}

/// Plans coverage for the checkout using the same dependency selection as CI.
/// Changed mode measures only the selected unit packages; full mode also
/// allocates every gold fixture.
pub fn from_checkout(root: &Path, mode: Mode) -> Result<Plan> {
    let graph = WorkspaceGraph::load(root)?;
    let changed = match mode {
        Mode::Full => None,
        Mode::Changed => {
            let scope = ChangeScope::detect(root, &graph, Some("HEAD^1"))?;
            ensure!(scope.git_available, "git cannot tell what changed");
            Some(scope.changed_crates(&graph))
        }
    };
    make(root, &graph, changed.as_ref(), checked_out(root)?)
}
