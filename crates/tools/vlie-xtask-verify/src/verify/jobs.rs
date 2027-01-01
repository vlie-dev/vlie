// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask test-jobs`: the test jobs of a CI run.
//!
//! A pull request gets the tests its change can break most directly
//! (`ChangeScope::pull_request_crates`), and every other local inventory
//! validation checks all of them. The subject groups name their test packages,
//! and nextest's local listing proves each runnable test has exactly one
//! owner. A crate names what its tests start under `[package.metadata.vlie]`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde::{Deserialize, Serialize};

use super::changes::rust_diff;
use super::graph::WorkspaceGraph;
use super::scope::ChangeScope;
use super::{EditScope, TESTSUITE, selection};
use vlie_xtask_core::workspace::workspace_root;

pub mod split;
pub mod subjects;

/// Arguments for `cargo xtask test-jobs`.
#[derive(Args)]
pub struct TestJobsArgs {
    /// What `cargo nextest list --workspace --message-format json` printed.
    #[arg(long)]
    pub tests: PathBuf,
    /// Keep to what the commits since this Git reference can affect. Without
    /// it, every test runs.
    #[arg(long)]
    pub base: Option<String>,
    /// Directory to write the fixture list of each gold job to, for
    /// `VLIE_GOLD_ONLY`.
    #[arg(long)]
    pub gold: PathBuf,
}

/// A tool only some crates' tests start, which their jobs install.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TestTool {
    /// The Android fixture of the Bazel tests, built ahead of them.
    Android,
    Bazel,
    /// The JDKs of the javac releases that a fixture can name.
    Gold,
    Gradle,
    /// The oldest Gradle the sync supports, which runs on JDK 11.
    #[serde(rename = "gradle-5")]
    Gradle5,
    /// The default JDK and the Kotlin libraries of the test environment.
    Jdk,
    #[serde(rename = "jdk-11")]
    Jdk11,
    Kotlinc,
    /// Maven, with the plugins the offline tests build with.
    Maven,
    /// The Rust `rust-toolchain.toml` pins. Without it, rustup would download
    /// it in the middle of the first test that starts a Rust tool here.
    Rust,
}

impl TestTool {
    /// The name of its pin in the root `mise.toml`, for one that has a pin.
    pub fn mise(self) -> Option<&'static str> {
        match self {
            Self::Bazel => Some("bazel"),
            Self::Gradle => Some("gradle"),
            Self::Kotlinc => Some("kotlin"),
            Self::Maven => Some("maven"),
            Self::Android | Self::Gold | Self::Gradle5 | Self::Jdk | Self::Jdk11 | Self::Rust => {
                None
            }
        }
    }

    /// The name of its pin in `tests/toolchains/sync/mise.toml`.
    pub fn sync_toolchain(self) -> Option<&'static str> {
        match self {
            Self::Gradle5 => Some("gradle"),
            Self::Jdk11 => Some("java"),
            _ => None,
        }
    }
}

/// A crate whose tests run, with what they need.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrateTests {
    pub krate: String,
    pub tools: Vec<TestTool>,
    /// The number of its tests, which stands for the time they take.
    pub tests: usize,
}

/// The tests of the workspace, as nextest lists them.
#[derive(Deserialize)]
pub struct TestList {
    #[serde(rename = "rust-suites")]
    suites: BTreeMap<String, Suite>,
}

#[derive(Deserialize)]
struct Suite {
    #[serde(rename = "package-name")]
    package: String,
    #[serde(default)]
    testcases: BTreeMap<String, TestCase>,
}

#[derive(Deserialize)]
struct TestCase {
    #[serde(rename = "filter-match")]
    filter: FilterMatch,
    #[serde(default)]
    ignored: bool,
}

#[derive(Deserialize)]
struct FilterMatch {
    status: String,
}

impl TestList {
    /// The crates with a test a plain run starts, neither ignored nor left to
    /// the gold jobs by nextest's default filter, and how many each has.
    pub fn crates(&self) -> BTreeMap<&str, usize> {
        let mut crates = BTreeMap::new();
        for suite in self.suites.values() {
            let tests = suite
                .testcases
                .values()
                .filter(|test| !test.ignored && test.filter.status == "matches")
                .count();
            if tests > 0 {
                *crates.entry(suite.package.as_str()).or_default() += tests;
            }
        }
        crates
    }

    /// Package, runner binary ID and name of each test selected by the default filter.
    pub fn runnable_tests(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        self.suites.iter().flat_map(|(id, suite)| {
            suite
                .testcases
                .iter()
                .filter(|(_, test)| !test.ignored && test.filter.status == "matches")
                .map(move |(name, _)| (suite.package.as_str(), id.as_str(), name.as_str()))
        })
    }
}

/// A full run reaches every package through its own runnable tests, the
/// dependencies and programs of those tests, or the gold runners. A package
/// without runnable tests never needs an empty nextest job.
pub fn validate_test_coverage(list: &TestList, graph: &WorkspaceGraph) -> Result<()> {
    validate_package_coverage(
        list.crates().into_keys().map(str::to_owned).collect(),
        graph,
    )
}

/// Every workspace package must be reached by the configured test or gold
/// roots, including executable dependencies of tests.
pub fn validate_package_coverage(
    mut roots: BTreeSet<String>,
    graph: &WorkspaceGraph,
) -> Result<()> {
    let unknown: Vec<_> = roots.difference(&graph.all_packages).cloned().collect();
    ensure!(
        unknown.is_empty(),
        "unknown test packages: {}",
        unknown.join(", ")
    );
    if graph.all_packages.contains(TESTSUITE) {
        roots.insert(TESTSUITE.to_owned());
    }
    let mut reached = graph.tested_dependency_closure(&roots)?;
    reached.extend(graph.gold_crates.iter().cloned());
    let missing: Vec<_> = graph.all_packages.difference(&reached).cloned().collect();
    ensure!(
        missing.is_empty(),
        "workspace packages outside the full test plan: {}",
        missing.join(", ")
    );
    Ok(())
}

/// Each crate that has tests and is `selected`; `None` selects all of them.
pub fn tested_crates(
    list: &TestList,
    graph: &WorkspaceGraph,
    selected: Option<&BTreeSet<String>>,
) -> Vec<CrateTests> {
    list.crates()
        .into_iter()
        .filter(|(krate, _)| selected.is_none_or(|selected| selected.contains(*krate)))
        .map(|(krate, tests)| CrateTests {
            krate: krate.to_owned(),
            tools: graph.test_tools.get(krate).cloned().unwrap_or_default(),
            tests,
        })
        .collect()
}

fn write_list<'a>(dir: &Path, name: &str, lines: impl IntoIterator<Item = &'a str>) -> Result<()> {
    let path = dir.join(format!("{name}.txt"));
    let text: String = lines.into_iter().flat_map(|line| [line, "\n"]).collect();
    std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))
}

/// The tests of a run.
pub struct Selected {
    pub crates: Vec<CrateTests>,
    pub fixtures: BTreeSet<String>,
    pub layers: bool,
}

impl Selected {
    /// Tests of what a pull request can affect.
    pub fn for_change(
        root: &Path,
        list: &TestList,
        graph: &WorkspaceGraph,
        scope: &ChangeScope,
        diff: &str,
    ) -> Result<Self> {
        if scope.run_all_crates {
            return Self::everything(root, list, graph);
        }
        Ok(Self {
            crates: tested_crates(list, graph, Some(&scope.pull_request_crates(graph))),
            fixtures: selection::select(root, scope, diff)?,
            layers: scope.run_layers,
        })
    }

    pub fn everything(root: &Path, list: &TestList, graph: &WorkspaceGraph) -> Result<Self> {
        Ok(Self {
            crates: tested_crates(list, graph, None),
            fixtures: selection::all(root)?,
            layers: true,
        })
    }
}

/// Prints the jobs as `name=value` lines for `GITHUB_OUTPUT`.
pub fn run(args: &TestJobsArgs) -> Result<()> {
    let _ = write!(std::io::stdout(), "{}", plan(args)?);
    Ok(())
}

/// Lists the jobs as `name=value` lines and writes their fixture lists.
pub fn plan(args: &TestJobsArgs) -> Result<String> {
    let root = workspace_root()?;
    let graph = WorkspaceGraph::load(&root)?.with_inputs(&root)?;
    let text = std::fs::read_to_string(&args.tests)
        .with_context(|| format!("reading {}", args.tests.display()))?;
    let list: TestList =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", args.tests.display()))?;
    ensure!(
        !list.crates().is_empty(),
        "{} lists no test",
        args.tests.display()
    );
    validate_test_coverage(&list, &graph)?;

    let (selected, edits) = match &args.base {
        Some(base) => {
            let scope = ChangeScope::detect(&root, &graph, Some(base))?;
            ensure!(scope.git_available, "git cannot tell what changed");
            let diff = rust_diff(&root, Some(base));
            (
                Selected::for_change(&root, &list, &graph, &scope, &diff)?,
                EditScope::Stated,
            )
        }
        None => (Selected::everything(&root, &list, &graph)?, EditScope::Full),
    };

    let topics = subjects::gold_topics(&root)?;
    let mut gold = BTreeMap::<String, Vec<&str>>::new();
    for fixture in &selected.fixtures {
        let components: Vec<_> = fixture.split('/').collect();
        let name = if components[1] == "diagnostics" {
            format!(
                "{}-{}",
                components[2],
                subjects::topic_for(&topics, fixture)?.replace(' ', "-")
            )
        } else {
            format!("{}-{}", components[1], components[2])
        };
        gold.entry(name).or_default().push(fixture);
    }
    std::fs::create_dir_all(&args.gold)
        .with_context(|| format!("creating {}", args.gold.display()))?;
    for (name, share) in &gold {
        write_list(&args.gold, name, share.iter().copied())?;
    }

    let gold: Vec<_> = gold.keys().collect();
    Ok(format!(
        "gold={}\nlayers={}\nedits={}\ncrates={}\n",
        serde_json::to_string(&gold)?,
        selected.layers,
        edits.as_env(),
        serde_json::to_string(&subjects::jobs(
            &root,
            &list,
            &graph,
            &selected
                .crates
                .iter()
                .map(|krate| krate.krate.clone())
                .collect()
        )?)?,
    ))
}
