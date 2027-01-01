// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask test-jobs`: the test jobs of a CI run.
//!
//! A pull request gets the tests its change can break most directly
//! (`ChangeScope::pull_request_crates`), and every other run gets all of
//! them. No list of crates or fixtures is kept by hand: the crates come from
//! the tests nextest lists in the binaries CI built, and the fixtures from the
//! gold trees. A crate names what its tests start in its own manifest, under
//! `[package.metadata.vlie]`. The same list decides which test archives are
//! written (`archives`).
//!
//! A crate that starts a tool has a job of its own, or several when its manifest
//! splits its tests (`split`). The others share jobs of
//! about the same number of tests, apart by whether they read a JDK, so a job
//! downloads no JDK that none of its tests opens. The gold fixtures are dealt
//! out in turn, which spreads each topic over all of the gold jobs.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde::{Deserialize, Serialize};

use super::changes::rust_diff;
use super::graph::WorkspaceGraph;
use super::scope::ChangeScope;
use super::{EditScope, TESTSUITE, archives, selection};
use vlie_xtask_core::workspace::workspace_root;

pub(super) mod split;

use split::{TestSplit, crate_jobs};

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
    /// Directory to write the test archive of each crate with a job to, as
    /// `nextest-<crate>.tar.zst`. The workspace's tests must be built.
    #[arg(long)]
    pub archives: Option<PathBuf>,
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
    /// Whether tests that start it run builds, which take minutes.
    pub fn is_build_tool(self) -> bool {
        match self {
            Self::Android | Self::Bazel | Self::Gradle | Self::Gradle5 | Self::Maven => true,
            Self::Gold | Self::Jdk | Self::Jdk11 | Self::Kotlinc | Self::Rust => false,
        }
    }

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

/// The most jobs of the gold fixtures, and how many each gets before another
/// one starts.
const GOLD_JOBS: usize = 8;
const FIXTURES_PER_JOB: usize = 150;

/// A crate whose tests run, with what they need.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CrateTests {
    pub(super) krate: String,
    tools: Vec<TestTool>,
    /// The number of its tests, which stands for the time they take.
    tests: usize,
    /// How its tests are spread over several jobs, if they are.
    split: Option<TestSplit>,
}

/// The tests of the workspace, as nextest lists them.
#[derive(Deserialize)]
pub(super) struct TestList {
    #[serde(rename = "rust-suites")]
    suites: BTreeMap<String, Suite>,
    #[serde(rename = "rust-build-meta", default)]
    build: BuildMeta,
    #[serde(skip)]
    explicit_programs: BTreeMap<String, PathBuf>,
}

#[derive(Default, Deserialize)]
struct BuildMeta {
    #[serde(rename = "target-directory", default)]
    target_directory: PathBuf,
    /// The programs of each package, by the package's id.
    #[serde(rename = "non-test-binaries", default)]
    programs: BTreeMap<String, Vec<Program>>,
}

#[derive(Deserialize)]
struct Program {
    name: String,
    /// The path from the target directory.
    path: String,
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
    fn crates(&self) -> BTreeMap<&str, usize> {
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

    /// The ids of the test binaries of the package `krate`.
    pub(super) fn binaries(&self, krate: &str) -> BTreeSet<&str> {
        self.suites
            .iter()
            .filter(|(_, suite)| suite.package == krate)
            .map(|(id, _)| id.as_str())
            .collect()
    }

    /// Add the executable paths Cargo reported when building the regular
    /// binaries separately from the tests.
    pub(super) fn record_programs(&mut self, programs: &BTreeMap<String, PathBuf>) -> Result<()> {
        ensure!(
            programs.is_empty() || self.build.target_directory.is_absolute(),
            "nextest listed no target directory"
        );
        for (name, path) in programs {
            let relative = path
                .strip_prefix(&self.build.target_directory)
                .with_context(|| {
                    format!(
                        "{name} is outside the nextest target directory: {}",
                        path.display()
                    )
                })?;
            self.explicit_programs
                .insert(name.clone(), relative.to_owned());
        }
        Ok(())
    }

    /// The path of the built program `name` from the target directory.
    pub(super) fn program(&self, name: &str) -> Option<&str> {
        if let Some(path) = self.explicit_programs.get(name) {
            return path.to_str();
        }
        let mut programs = self.build.programs.values().flatten();
        let program = programs.find(|program| program.name == name)?;
        Some(&program.path)
    }

    #[cfg(test)]
    pub(super) fn suites(&self) -> impl Iterator<Item = &str> {
        self.suites.keys().map(String::as_str)
    }
}

/// A full run reaches every package through its own runnable tests, the
/// dependencies and programs of those tests, or the gold runners. A package
/// without runnable tests never needs an empty nextest job.
fn validate_test_coverage(list: &TestList, graph: &WorkspaceGraph) -> Result<()> {
    let mut roots: BTreeSet<_> = list.crates().into_keys().map(str::to_owned).collect();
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
pub(super) fn tested_crates(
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
            split: graph.test_splits.get(krate).cloned(),
        })
        .collect()
}

/// The fixtures of each gold job, by the job's name. Fixtures that follow each
/// other are about one rule and cost about the same, so they are dealt out in
/// turn.
fn gold_jobs(fixtures: &BTreeSet<String>) -> Vec<(String, Vec<&str>)> {
    let count = fixtures.len().div_ceil(FIXTURES_PER_JOB).min(GOLD_JOBS);
    (0..count)
        .map(|index| {
            let share = fixtures.iter().skip(index).step_by(count);
            (
                format!("{}-of-{count}", index + 1),
                share.map(String::as_str).collect(),
            )
        })
        .collect()
}

fn write_list<'a>(dir: &Path, name: &str, lines: impl IntoIterator<Item = &'a str>) -> Result<()> {
    let path = dir.join(format!("{name}.txt"));
    let text: String = lines.into_iter().flat_map(|line| [line, "\n"]).collect();
    std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))
}

/// The tests of a run.
struct Selected {
    crates: Vec<CrateTests>,
    fixtures: BTreeSet<String>,
    layers: bool,
}

impl Selected {
    /// Tests of what a pull request can affect.
    fn for_change(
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

    fn everything(root: &Path, list: &TestList, graph: &WorkspaceGraph) -> Result<Self> {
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

/// Lists the jobs as `name=value` lines, and writes the fixture lists and the
/// archives that `args` names.
pub fn plan(args: &TestJobsArgs) -> Result<String> {
    plan_with_programs(args, &BTreeMap::new())
}

/// Plans the jobs using the executable paths from the separate Cargo build
/// of the normal programs, which nextest's test build may not report.
///
/// # Errors
///
/// Workspace metadata, test listing, executable paths, or archive generation
/// are invalid or cannot be read or written.
pub fn plan_with_programs(
    args: &TestJobsArgs,
    programs: &BTreeMap<String, PathBuf>,
) -> Result<String> {
    let root = workspace_root()?;
    let graph = WorkspaceGraph::load(&root)?.with_inputs(&root)?;
    let text = std::fs::read_to_string(&args.tests)
        .with_context(|| format!("reading {}", args.tests.display()))?;
    let mut list: TestList =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", args.tests.display()))?;
    list.record_programs(programs)?;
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

    let gold = gold_jobs(&selected.fixtures);
    std::fs::create_dir_all(&args.gold)
        .with_context(|| format!("creating {}", args.gold.display()))?;
    for (name, share) in &gold {
        write_list(&args.gold, name, share.iter().copied())?;
    }
    if let Some(dir) = &args.archives {
        archives::write(&root, &list, &graph, &selected.crates, dir)?;
    }

    let gold: Vec<_> = gold.iter().map(|(name, _)| name).collect();
    Ok(format!(
        "gold={}\nlayers={}\nedits={}\ncrates={}\n",
        serde_json::to_string(&gold)?,
        selected.layers,
        edits.as_env(),
        serde_json::to_string(&crate_jobs(selected.crates))?,
    ))
}

#[cfg(test)]
pub(super) mod tests {
    use serde_json::json;

    use super::*;

    pub(in super::super) fn workspace() -> (PathBuf, WorkspaceGraph) {
        let root = workspace_root().expect("workspace root");
        let graph = WorkspaceGraph::load(&root).expect("the workspace's manifests");
        (root, graph)
    }

    /// A list with two binaries for each package of `graph`, one test each,
    /// and a program named after each package.
    pub(in super::super) fn listing(graph: &WorkspaceGraph) -> TestList {
        let suites: serde_json::Map<_, _> = graph
            .all_packages
            .iter()
            .flat_map(|package| ["", "::it"].map(|binary| (package, format!("{package}{binary}"))))
            .map(|(package, id)| {
                let suite = json!({
                    "package-name": package,
                    "testcases": {"works": {"ignored": false, "filter-match": {"status": "matches"}}},
                });
                (id, suite)
            })
            .collect();
        let programs: serde_json::Map<_, _> = graph
            .all_packages
            .iter()
            .map(|name| {
                let program = json!({"name": name, "path": format!("debug/{name}")});
                (format!("path+file:///{name}#0.0.0"), json!([program]))
            })
            .collect();
        serde_json::from_value(json!({
            "rust-suites": suites,
            "rust-build-meta": { "non-test-binaries": programs },
        }))
        .expect("a test list")
    }

    fn scope(graph: &WorkspaceGraph, files: &[&str]) -> ChangeScope {
        let files = files.iter().map(|file| (*file).to_owned()).collect();
        ChangeScope::classify(graph, files, true)
    }

    fn names(crates: &[CrateTests]) -> Vec<&str> {
        crates.iter().map(|c| c.krate.as_str()).collect()
    }

    #[test]
    fn a_change_gets_the_tests_of_the_crates_it_selects() {
        let (_, graph) = workspace();
        let list = listing(&graph);
        let selected = |files: &[&str]| -> Vec<String> {
            let selected = scope(&graph, files).pull_request_crates(&graph);
            let tested = tested_crates(&list, &graph, Some(&selected));
            names(&tested).into_iter().map(str::to_owned).collect()
        };
        // The client and the engine start each other. Every existing caller
        // must be present even if additional indirect consumers are selected.
        for (path, required) in [
            (
                "src/main.rs",
                &[
                    "vlie",
                    "vlie-oracle-tests",
                    "vlied",
                    "vlied-engine",
                    "vlied-output",
                    "vlied-tests",
                ][..],
            ),
            (
                "crates/app/vlied/src/lib.rs",
                &[
                    "vlie",
                    "vlie-bench",
                    "vlie-oracle-tests",
                    "vlie-test-mocks",
                    "vlied",
                    "vlied-tests",
                ][..],
            ),
            (
                ".github/actions/upload-files/upload.mjs",
                &["vlie-xtask", "vlie-xtask-release", "vlie-xtask-tests"][..],
            ),
        ] {
            let crates = selected(&[path]);
            for krate in required {
                assert!(
                    crates.iter().any(|name| name == krate),
                    "{path}: {krate}: {crates:?}"
                );
            }
        }
        assert!(selected(&["guide/src/index.md"]).is_empty());
        let xtask = selected(&["crates/tools/vlie-xtask/src/main.rs"]);
        assert!(
            xtask.iter().any(|name| name == "vlie-xtask-tests"),
            "{xtask:?}"
        );
        assert!(
            xtask.iter().any(|name| name == "vlie-xtask-release"),
            "{xtask:?}"
        );
        // The crates that use the declaration index transitively, including
        // those whose tests start build tools, and the diagnostics suite.
        let def = selected(&["crates/frontend/vlie-declaration-index/src/lib.rs"]);
        for krate in [
            "vlie-declaration-index",
            "vlie-declaration-tests",
            "vlie-name-resolution",
            "vlie-testsuite",
        ] {
            assert!(def.iter().any(|name| name == krate), "{krate}: {def:?}");
        }
        let declaration_change = scope(
            &graph,
            &["crates/frontend/vlie-declaration-index/src/lib.rs"],
        );
        assert_eq!(
            def.into_iter().collect::<BTreeSet<_>>(),
            declaration_change.pull_request_crates(&graph)
        );
        let everything = scope(&graph, &[".config/nextest.toml"]).pull_request_crates(&graph);
        assert_eq!(everything, graph.all_packages);
    }

    /// The lock file is no crate's own, and any crate can use what it moved.
    #[test]
    fn a_dependency_change_tests_every_crate() {
        let (root, graph) = workspace();
        let list = listing(&graph);
        let select = |file: &str| {
            Selected::for_change(&root, &list, &graph, &scope(&graph, &[file]), "").expect("tests")
        };
        for file in ["Cargo.lock", "Cargo.toml"] {
            let selected = select(file);
            assert_eq!(
                names(&selected.crates).len(),
                graph.all_packages.len(),
                "{file}"
            );
            assert_eq!(
                selected.fixtures,
                selection::all(&root).expect("fixtures"),
                "{file}"
            );
            assert!(selected.layers, "{file}");
        }
        assert!(select("guide/src/index.md").crates.is_empty());
    }

    /// The suite's own tests use these crates, though no fixture depends on them.
    #[test]
    fn the_suite_is_tested_with_the_crates_it_uses() {
        let (_, graph) = workspace();
        for (krate, path) in [
            (
                "vlie-ide-code-actions",
                "crates/ide/vlie-ide-code-actions/src/lib.rs",
            ),
            (
                "vlie-test-support",
                "tests/crates/vlie-test-support/src/lib.rs",
            ),
        ] {
            let scope = scope(&graph, &[path]);
            assert!(!scope.run_meta_testsuite, "{krate}");
            assert!(
                scope.pull_request_crates(&graph).contains("vlie-testsuite"),
                "{krate}"
            );
        }
    }

    #[test]
    fn a_crate_whose_tests_never_run_gets_no_job() {
        let (_, graph) = workspace();
        let suite = |package: &str, statuses: &[&str]| {
            let tests: serde_json::Map<_, _> = statuses
                .iter()
                .enumerate()
                .map(|(n, status)| (format!("t{n}"), json!({"filter-match": {"status": status}})))
                .collect();
            json!({"package-name": package, "testcases": tests})
        };
        let list = serde_json::from_value(json!({"rust-suites": {
            "vlie-config": suite("vlie-config", &["mismatch", "matches"]),
            "vlie-ipc": suite("vlie-ipc", &["mismatch"]),
            "vlie-mcp": suite("vlie-mcp", &[]),
            "vlie-testsuite::layers": {"package-name": "vlie-testsuite", "status": "skipped"},
        }}))
        .expect("a test list");
        assert_eq!(names(&tested_crates(&list, &graph, None)), ["vlie-config"]);
    }

    #[test]
    fn testless_dependencies_are_accounted_for_but_orphans_are_reported() {
        use super::super::graph::tests::package;

        let packages = || {
            vec![
                package("library", &[]),
                package("test-driver", &["library"]),
            ]
        };
        let graph = WorkspaceGraph::new(packages());
        let list = serde_json::from_value(json!({"rust-suites": {
            "test-driver": {
                "package-name": "test-driver",
                "testcases": {"works": {"filter-match": {"status": "matches"}}},
            },
            "orphan": {
                "package-name": "orphan",
                "testcases": {"ignored": {"ignored": true, "filter-match": {"status": "matches"}}},
            },
        }}))
        .expect("a test list");
        validate_test_coverage(&list, &graph).expect("the test covers its library");
        let mut packages = packages();
        packages.push(package("orphan", &[]));
        let graph = WorkspaceGraph::new(packages);
        let error = validate_test_coverage(&list, &graph).expect_err("unmapped package");
        assert!(error.to_string().contains("orphan"));
        assert_eq!(names(&tested_crates(&list, &graph, None)), ["test-driver"]);
    }

    /// Whether `matches` holds for the text of a source file below `dir`.

    #[test]
    fn a_few_fixtures_get_one_job() {
        let fixtures = BTreeSet::from(["a", "b"].map(str::to_owned));
        assert_eq!(
            gold_jobs(&fixtures),
            [("1-of-1".to_owned(), vec!["a", "b"])]
        );
        assert!(gold_jobs(&BTreeSet::new()).is_empty());
    }
}
