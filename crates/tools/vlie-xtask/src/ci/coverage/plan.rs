// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The jobs of a coverage run. The crates and their tools come from the
//! workspace and the fixtures from the gold trees, so no list of either is
//! kept.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::{Args, ValueEnum};
use serde::{Deserialize, Serialize};

use vlie_xtask_core::actions;
use vlie_xtask_core::workspace::workspace_root;
use vlie_xtask_verify::verify::graph::WorkspaceGraph;
use vlie_xtask_verify::verify::jobs::TestTool;
use vlie_xtask_verify::verify::scope::ChangeScope;
use vlie_xtask_verify::verify::selection;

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

#[derive(Args)]
pub(super) struct PlanArgs {
    /// `changed` measures the unit tests of the crates that the merge commit
    /// changes, and `full` everything.
    #[arg(long, env = "MODE")]
    mode: Mode,
    /// The file for the plan.
    #[arg(long)]
    out: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Mode {
    Changed,
    Full,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Plan {
    pub(super) commit: String,
    pub(super) tree: String,
    pub(super) mode: Mode,
    pub(super) jobs: Vec<Job>,
    /// Every crate of the workspace.
    pub(super) crates: BTreeMap<String, CrateInfo>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct CrateInfo {
    /// The folder from the root of the repository, empty at the root.
    pub(super) dir: String,
    /// A crate with the tools for tests, which is no part of the product.
    pub(super) test_crate: bool,
    /// The gold runners render their fixtures with its code.
    pub(super) analysis: bool,
    pub(super) integration_targets: Vec<String>,
}

impl CrateInfo {
    /// The folder of its sources from the root of the repository.
    pub(super) fn prefix(&self) -> String {
        if self.dir.is_empty() {
            "src/".to_owned()
        } else {
            format!("{}/", self.dir)
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Job {
    pub(super) name: String,
    #[serde(flatten)]
    pub(super) work: Work,
    /// The tools to install, by their names in `mise.toml`.
    pub(super) mise: String,
    /// The tools to install from `tests/toolchains/sync`.
    pub(super) sync: String,
    pub(super) tools: BTreeSet<TestTool>,
    /// The job whose compiler cache `main` keeps for the gold runners.
    #[serde(rename = "save-cache")]
    pub(super) save_cache: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(super) enum Work {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Suite {
    Diagnostics,
    Layers,
    Pipeline,
}

impl Suite {
    const ALL: [Self; 3] = [Self::Diagnostics, Self::Layers, Self::Pipeline];

    pub(super) fn name(self) -> &'static str {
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
        .partition(|krate| tools(krate).any(TestTool::is_build_tool));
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
    let own = slow
        .into_iter()
        .map(|krate| (format!("unit-{krate}"), vec![krate]));
    Ok(shared
        .chain(own)
        .map(|(name, crates)| {
            let tools = crates.iter().flat_map(|krate| tools(krate)).collect();
            Job::new(name, Work::Unit { crates }, tools)
        })
        .collect())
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
pub(super) fn fixtures(root: &Path, suite: Suite, language: &str) -> Result<Vec<String>> {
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
pub(super) fn make(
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
                test_crate: graph.test_crates.contains(name),
                analysis: graph.gold_crates.contains(name),
                integration_targets: graph
                    .integration_targets
                    .get(name)
                    .cloned()
                    .unwrap_or_default(),
            };
            (name.to_owned(), info)
        })
        .collect();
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
        planned.len() == selected.len() && planned.into_iter().collect::<BTreeSet<_>>() == *selected,
        "unit coverage jobs must measure every selected package exactly once"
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

pub(super) fn run(args: &PlanArgs) -> Result<()> {
    let root = workspace_root()?;
    let graph = WorkspaceGraph::load(&root)?.with_inputs(&root)?;
    let changed = match args.mode {
        Mode::Full => None,
        Mode::Changed => {
            let scope = ChangeScope::detect(&root, &graph, Some("HEAD^1"))?;
            ensure!(scope.git_available, "git cannot tell what changed");
            Some(scope.changed_crates(&graph))
        }
    };
    let plan = make(&root, &graph, changed.as_ref(), super::checked_out()?)?;
    std::fs::write(&args.out, serde_json::to_string_pretty(&plan)?)
        .with_context(|| format!("writing {}", args.out.display()))?;
    actions::output("tree", &plan.tree)?;
    actions::output("jobs", &serde_json::to_string(&plan.jobs)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, path: &str, text: &str) {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
        std::fs::write(path, text).expect("a file");
    }

    /// The names come from the manifests and the trees alone, so a crate that
    /// is added, and a test crate, appear by themselves.
    #[test]
    fn a_new_crate_and_a_new_test_crate_are_planned_by_themselves() {
        let checkout = tempfile::tempdir().expect("a folder");
        let root = checkout.path();
        write(
            root,
            "Cargo.toml",
            "[package]\nname = \"vlie\"\n[workspace]\n\
             members = [\"crates/new\", \"crates/tools\"]\n",
        );
        write(root, "crates/new/Cargo.toml", "[package]\nname = \"new\"\n");
        write(root, "crates/new/tests/it.rs", "");
        write(
            root,
            "crates/tools/Cargo.toml",
            "[package]\nname = \"tools\"\n[package.metadata.vlie]\ntest-crate = true\n\
             test-tools = [\"maven\"]\n",
        );
        for tree in ["diagnostics", "pipeline"] {
            write(root, &format!("tests/{tree}/java/01-a/A.java"), "");
        }
        write(root, "tests/layers/cst/kotlin/A.kt", "");
        write(root, "tests/layers/cst/kotlin/A.kt.cst.gold", "");
        let graph = WorkspaceGraph::load(root).expect("the manifests");
        let commit = || ("c".to_owned(), "t".to_owned());
        let plan = make(root, &graph, None, commit()).expect("a plan");
        assert!(plan.crates["tools"].test_crate);
        assert!(!plan.crates["new"].test_crate);
        assert_eq!(plan.crates["new"].integration_targets, ["it"]);
        let names: Vec<_> = plan.jobs.iter().map(|job| job.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "unit-1-of-1",
                "unit-tools",
                "gold-diagnostics-java-1-of-1",
                "gold-layers-kotlin-1-of-1",
                "gold-pipeline-java-1-of-1",
            ]
        );
        assert_eq!(
            plan.jobs[0].work,
            Work::Unit {
                crates: vec!["new".to_owned(), "vlie".to_owned()]
            }
        );
        let saving: Vec<_> = plan
            .jobs
            .iter()
            .filter(|job| job.save_cache)
            .map(|job| job.name.as_str())
            .collect();
        assert_eq!(saving, ["gold-diagnostics-java-1-of-1"]);

        let changed = ["new".to_owned()].into();
        let plan = make(root, &graph, Some(&changed), commit()).expect("a plan");
        assert_eq!(plan.mode, Mode::Changed);
        assert_eq!(plan.jobs.len(), 1, "no gold on a pull request");
    }

    #[test]
    fn many_crates_are_divided_among_a_few_jobs() {
        let graph = WorkspaceGraph::load(&workspace_root().expect("the root")).expect("a graph");
        let named = |count: usize| (0..count).map(|n| format!("c{n:02}")).collect();
        for (count, jobs) in [(0, 0), (4, 1), (5, 2), (33, 9), (100, 12)] {
            let crates: BTreeSet<String> = named(count);
            let planned = unit_jobs(&crates, &graph).expect("unit jobs");
            assert_eq!(planned.len(), jobs, "{count} crates");
            let mut measured = Vec::new();
            for job in &planned {
                let Work::Unit { crates } = &job.work else {
                    panic!("{} is no unit job", job.name);
                };
                assert!(crates.len() <= count.div_ceil(jobs), "{}", job.name);
                measured.extend(crates.iter().cloned());
            }
            measured.sort();
            assert_eq!(measured, Vec::from_iter(crates), "each crate once");
        }
    }

    #[test]
    fn coverage_jobs_balance_dependency_weight_instead_of_crate_count() {
        let weights = [("a", 12), ("b", 8), ("c", 5), ("d", 3), ("e", 2)]
            .map(|(name, weight)| (name.to_owned(), weight));
        assert_eq!(
            balance_unit_jobs(weights.into(), 2),
            [vec!["a", "d"], vec!["b", "c", "e"]]
        );
    }

    /// The repository's own trees and manifests give a job for every kind and
    /// language of fixtures, and name the tool crates.
    #[test]
    fn the_repository_is_planned_whole() {
        let root = workspace_root().expect("the root");
        let graph = WorkspaceGraph::load(&root).expect("the manifests");
        let plan = make(&root, &graph, None, (String::new(), String::new())).expect("a plan");
        let mut kinds = BTreeSet::new();
        let mut unit = BTreeSet::new();
        for job in &plan.jobs {
            match &job.work {
                Work::Unit { crates } => unit.extend(crates.iter().cloned()),
                Work::Gold {
                    suite, language, ..
                } => {
                    kinds.insert((*suite, language.clone()));
                }
            }
        }
        assert_eq!(unit, graph.all_packages);
        assert_eq!(kinds.len(), 6, "{kinds:?}");
        for tools in ["vlie-gold", "vlie-testsuite", "vlie-test-support"] {
            assert!(plan.crates[tools].test_crate, "{tools}");
        }
        assert!(plan.crates["vlie-inference-bodies"].analysis);
        assert!(!plan.crates["vlie-xtask"].analysis);
    }
}
