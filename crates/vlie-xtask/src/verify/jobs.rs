// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask test-jobs`: the test jobs of a CI run.
//!
//! A pull request gets the tests its change can break most directly
//! ([`ChangeScope::pull_request_crates`]), and every other run gets all of
//! them. No list of crates or fixtures is kept by hand: the crates come from
//! the tests nextest lists in the binaries CI built, and the fixtures from the
//! gold trees. A crate names what its tests start in its own manifest, under
//! `[package.metadata.vlie]`. The same list decides which test archives are
//! written (`archives`).
//!
//! A crate that starts a tool has a job of its own. The others share jobs of
//! about the same number of tests, apart by whether they read a JDK, so a job
//! downloads no JDK that none of its tests opens. The gold fixtures are dealt
//! out in turn, which spreads each topic over all of the gold jobs.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde::{Deserialize, Serialize};

use super::changes::rust_diff;
use super::graph::WorkspaceGraph;
use super::scope::ChangeScope;
use super::{EditScope, archives, selection};
use crate::workspace::workspace_root;

/// Arguments for `cargo xtask test-jobs`.
#[derive(Args)]
pub(crate) struct TestJobsArgs {
    /// What `cargo nextest list --workspace --message-format json` printed.
    #[arg(long)]
    pub(crate) tests: PathBuf,
    /// Keep to what the commits since this Git reference can affect. Without
    /// it, every test runs.
    #[arg(long)]
    pub(crate) base: Option<String>,
    /// Directory to write the fixture list of each gold job to, for
    /// `VLIE_GOLD_ONLY`.
    #[arg(long)]
    pub(crate) gold: PathBuf,
    /// Directory to write the test archive of each crate with a job to, as
    /// `nextest-<crate>.tar.zst`. The workspace's tests must be built.
    #[arg(long)]
    pub(crate) archives: Option<PathBuf>,
}

/// A tool only some crates' tests start, which their jobs install.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum TestTool {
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
    pub(super) fn is_build_tool(self) -> bool {
        match self {
            Self::Android | Self::Bazel | Self::Gradle | Self::Gradle5 | Self::Maven => true,
            Self::Gold | Self::Jdk | Self::Jdk11 | Self::Kotlinc | Self::Rust => false,
        }
    }

    /// The name of its pin in the root `mise.toml`, for one that has a pin.
    fn mise(self) -> Option<&'static str> {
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
    fn sync_toolchain(self) -> Option<&'static str> {
        match self {
            Self::Gradle5 => Some("gradle"),
            Self::Jdk11 => Some("java"),
            _ => None,
        }
    }
}

/// The most jobs that the crates without a tool of their own share.
const SHARED_JOBS: usize = 3;
/// The same for the crates that read a JDK and start no tool.
const SHARED_JDK_JOBS: usize = 4;
/// A job that crates share gets about this many tests before another starts, so
/// a small change doesn't start several machines.
const TESTS_PER_JOB: usize = 250;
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
}

/// A job that runs the tests of some crates.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub(super) struct CrateJob {
    name: String,
    /// The crates, separated by spaces.
    pub(super) crates: String,
    tools: BTreeSet<TestTool>,
    /// The tools to install, by their names in `mise.toml`.
    mise: String,
    /// The tools to install from `tests/toolchains/sync`.
    sync: String,
}

impl CrateJob {
    fn new(name: String, mut crates: Vec<CrateTests>) -> Self {
        crates.sort_by(|a, b| a.krate.cmp(&b.krate));
        let tools: BTreeSet<_> = crates.iter().flat_map(|c| c.tools.clone()).collect();
        let named = |pin: fn(TestTool) -> Option<&'static str>| {
            let names: Vec<_> = tools.iter().filter_map(|tool| pin(*tool)).collect();
            names.join(" ")
        };
        let names: Vec<_> = crates.iter().map(|c| c.krate.as_str()).collect();
        Self {
            name,
            crates: names.join(" "),
            mise: named(TestTool::mise),
            sync: named(TestTool::sync_toolchain),
            tools,
        }
    }
}

/// The tests of the workspace, as nextest lists them.
#[derive(Deserialize)]
pub(super) struct TestList {
    #[serde(rename = "rust-suites")]
    suites: BTreeMap<String, Suite>,
    #[serde(rename = "rust-build-meta", default)]
    build: BuildMeta,
}

#[derive(Default, Deserialize)]
struct BuildMeta {
    /// The programs of each package, by the package's id.
    #[serde(rename = "non-test-binaries")]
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
                .filter(|test| test.filter.status == "matches")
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

    /// The path of the built program `name` from the target directory.
    pub(super) fn program(&self, name: &str) -> Option<&str> {
        let mut programs = self.build.programs.values().flatten();
        let program = programs.find(|program| program.name == name)?;
        Some(&program.path)
    }

    #[cfg(test)]
    pub(super) fn suites(&self) -> impl Iterator<Item = &str> {
        self.suites.keys().map(String::as_str)
    }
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
        })
        .collect()
}

/// The jobs that run the tests of `crates`, each crate in one of them.
fn crate_jobs(crates: Vec<CrateTests>) -> Vec<CrateJob> {
    let mut jobs = Vec::new();
    let mut plain = Vec::new();
    let mut with_jdk = Vec::new();
    for krate in crates {
        match krate.tools.as_slice() {
            [] => plain.push(krate),
            [TestTool::Jdk] => with_jdk.push(krate),
            _ => jobs.push(CrateJob::new(krate.krate.clone(), vec![krate])),
        }
    }
    jobs.extend(shared_jobs("Crates", plain, SHARED_JOBS));
    jobs.extend(shared_jobs("Crates with a JDK", with_jdk, SHARED_JDK_JOBS));
    jobs
}

/// Spreads `crates` over at most `most` jobs: the crate with the most tests
/// first, each to the job with the fewest so far.
fn shared_jobs(name: &str, mut crates: Vec<CrateTests>, most: usize) -> Vec<CrateJob> {
    let tests: usize = crates.iter().map(|c| c.tests).sum();
    let count = tests.div_ceil(TESTS_PER_JOB).min(most).min(crates.len());
    if count == 0 {
        return Vec::new();
    }
    crates.sort_by(|a, b| b.tests.cmp(&a.tests).then_with(|| a.krate.cmp(&b.krate)));
    let mut shares: Vec<(usize, Vec<CrateTests>)> = vec![(0, Vec::new()); count];
    for krate in crates {
        // The first of equal ones, so the same list always gives the same jobs.
        if let Some((tests, share)) = shares.iter_mut().min_by_key(|(tests, _)| *tests) {
            *tests += krate.tests;
            share.push(krate);
        }
    }
    shares
        .into_iter()
        .enumerate()
        .map(|(index, (_, share))| CrateJob::new(format!("{name} {} of {count}", index + 1), share))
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
    /// What the change of a pull request can break most directly.
    fn for_change(
        root: &Path,
        list: &TestList,
        graph: &WorkspaceGraph,
        mut scope: ChangeScope,
        diff: &str,
    ) -> Result<Self> {
        scope.widen_for_dependencies(graph);
        Ok(Self {
            crates: tested_crates(list, graph, Some(&scope.pull_request_crates(graph))),
            fixtures: selection::select(root, &scope, diff)?,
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

    /// Whether a job reads the JDKs of the javac releases: a fixture of either
    /// gold tree can name one.
    fn reads_gold_jdks(&self) -> bool {
        !self.fixtures.is_empty()
            || self.layers
            || self
                .crates
                .iter()
                .any(|krate| krate.tools.contains(&TestTool::Gold))
    }
}

/// Prints the jobs as `name=value` lines for `GITHUB_OUTPUT`.
pub(crate) fn run(args: &TestJobsArgs) -> Result<()> {
    print!("{}", plan(args)?);
    Ok(())
}

/// Lists the jobs as `name=value` lines, and writes the fixture lists and the
/// archives that `args` names.
pub(crate) fn plan(args: &TestJobsArgs) -> Result<String> {
    let root = workspace_root()?;
    let graph = WorkspaceGraph::load(&root)?;
    let text = std::fs::read_to_string(&args.tests)
        .with_context(|| format!("reading {}", args.tests.display()))?;
    let list: TestList =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", args.tests.display()))?;
    ensure!(
        !list.crates().is_empty(),
        "{} lists no test",
        args.tests.display()
    );

    let (selected, edits) = match &args.base {
        Some(base) => {
            let scope = ChangeScope::detect(&root, &graph, Some(base))?;
            ensure!(scope.git_available, "git cannot tell what changed");
            let diff = rust_diff(&root, Some(base));
            (
                Selected::for_change(&root, &list, &graph, scope, &diff)?,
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
        "gold-jdks={}\ngold={}\nlayers={}\nedits={}\ncrates={}\n",
        selected.reads_gold_jdks(),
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

    fn crates(jobs: &[CrateJob]) -> Vec<&str> {
        jobs.iter().flat_map(|job| job.crates.split(' ')).collect()
    }

    #[test]
    fn a_full_run_tests_every_crate_in_one_job() {
        let (_, graph) = workspace();
        let list = listing(&graph);
        let tested = tested_crates(&list, &graph, None);
        let expected: Vec<_> = graph.all_packages.iter().map(String::as_str).collect();
        assert_eq!(names(&tested), expected);
        let jobs = crate_jobs(tested);
        let mut run = crates(&jobs);
        run.sort_unstable();
        assert_eq!(run, expected);
    }

    /// Neither a JDK nor a tool is installed for a crate that starts none.
    #[test]
    fn a_job_installs_only_what_its_crates_name() {
        let (_, graph) = workspace();
        let jobs = crate_jobs(tested_crates(&listing(&graph), &graph, None));
        for job in &jobs {
            for krate in job.crates.split(' ') {
                let named = graph.test_tools.get(krate).cloned().unwrap_or_default();
                let named: BTreeSet<_> = named.into_iter().collect();
                assert_eq!(job.tools, named, "{krate} in {}", job.name);
            }
        }
        let of = |krate: &str| {
            let mut jobs = jobs.iter();
            jobs.find(|job| job.crates == krate)
                .expect("a job of its own")
        };
        let project = of("vlie-project");
        assert_eq!(project.name, "vlie-project");
        assert_eq!(project.mise, "bazel gradle maven");
        assert_eq!(project.sync, "gradle java");
        assert_eq!(of("vlie-oracle").mise, "kotlin");
        assert_eq!(of("vlie-xtask").mise, "");
    }

    #[test]
    fn crates_share_jobs_of_about_the_same_size() {
        let krate = |name: &str, tests| CrateTests {
            krate: name.to_owned(),
            tools: Vec::new(),
            tests,
        };
        let list = [
            krate("a", 900),
            krate("b", 500),
            krate("c", 400),
            krate("d", 300),
            krate("e", 200),
        ];
        let shares = |crates: &[CrateTests]| -> Vec<(String, String)> {
            let jobs = shared_jobs("Crates", crates.to_vec(), 3);
            jobs.into_iter().map(|job| (job.name, job.crates)).collect()
        };
        let expected = [
            ("Crates 1 of 3", "a"),
            ("Crates 2 of 3", "b e"),
            ("Crates 3 of 3", "c d"),
        ];
        let expected = expected.map(|(name, crates)| (name.to_owned(), crates.to_owned()));
        assert_eq!(shares(&list), expected);
        // A few tests start one machine, not three.
        let few = [krate("a", 20), krate("b", 30)];
        assert_eq!(
            shares(&few),
            [("Crates 1 of 1".to_owned(), "a b".to_owned())]
        );
        assert!(shares(&[]).is_empty());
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
        // The client and the engine start each other.
        assert_eq!(selected(&["src/main.rs"]), ["vlie", "vlied"]);
        // The benchmarks start the engine through its library.
        assert_eq!(
            selected(&["crates/vlied/src/lib.rs"]),
            ["vlie", "vlie-bench", "vlied"]
        );
        assert_eq!(
            selected(&[".github/actions/upload-files/upload.mjs"]),
            ["vlie-xtask"]
        );
        assert!(selected(&["guide/src/SUMMARY.md"]).is_empty());
        // The crates that use an analysis crate, and the suite over its
        // diagnostics, but not those whose tests run builds.
        let def = selected(&["crates/vlie-def/src/lib.rs"]);
        for krate in ["vlie-def", "vlie-resolve", "vlie-testsuite"] {
            assert!(def.iter().any(|name| name == krate), "{krate}: {def:?}");
        }
        for krate in ["vlie-project", "vlie-workspace"] {
            assert!(def.iter().all(|name| name != krate), "{krate}: {def:?}");
        }
        let everything = scope(&graph, &[".config/nextest.toml"]).pull_request_crates(&graph);
        assert_eq!(everything, graph.all_packages);
    }

    /// The lock file is no crate's own, and any crate can use what it moved.
    #[test]
    fn a_dependency_change_tests_every_crate() {
        let (root, graph) = workspace();
        let list = listing(&graph);
        let select = |file: &str| {
            Selected::for_change(&root, &list, &graph, scope(&graph, &[file]), "").expect("tests")
        };
        for file in ["Cargo.lock", "Cargo.toml"] {
            let selected = select(file);
            assert_eq!(
                names(&selected.crates).len(),
                graph.all_packages.len(),
                "{file}"
            );
            assert!(!selected.fixtures.is_empty() && selected.layers, "{file}");
        }
        assert!(select("guide/src/SUMMARY.md").crates.is_empty());
    }

    /// The suite's own tests use these crates, though no fixture depends on them.
    #[test]
    fn the_suite_is_tested_with_the_crates_it_uses() {
        let (_, graph) = workspace();
        for krate in ["vlie-service", "vlie-test-support"] {
            let scope = scope(&graph, &[&format!("crates/{krate}/src/lib.rs")]);
            assert!(!scope.run_meta_testsuite, "{krate}");
            assert!(
                scope.pull_request_crates(&graph).contains("vlie-testsuite"),
                "{krate}"
            );
        }
    }

    #[test]
    fn the_jdks_of_the_javac_releases_are_prepared_for_whoever_reads_them() {
        let (root, graph) = workspace();
        let list = listing(&graph);
        let reads = |file: &str| {
            Selected::for_change(&root, &list, &graph, scope(&graph, &[file]), "")
                .expect("tests")
                .reads_gold_jdks()
        };
        assert!(reads("tests/layers/hir/java/A.java"));
        assert!(reads("crates/vlie-gold/src/lib.rs"));
        assert!(!reads("crates/vlie-config/src/lib.rs"));
        let alone = Selected {
            crates: tested_crates(
                &list,
                &graph,
                Some(&BTreeSet::from(["vlie-gold".to_owned()])),
            ),
            fixtures: BTreeSet::new(),
            layers: false,
        };
        assert!(alone.reads_gold_jdks());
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
    fn only_the_bazel_sync_tests_prepare_android() {
        let (_, graph) = workspace();
        let with = |tool| -> Vec<&str> {
            let crates = graph.test_tools.iter();
            crates
                .filter(|(_, tools)| tools.contains(&tool))
                .map(|(krate, _)| krate.as_str())
                .collect()
        };
        assert_eq!(with(TestTool::Android), ["vlie-project"]);
        assert_eq!(with(TestTool::Bazel), ["vlie-project", "vlie-workspace"]);
        // Its tests start the `cargo` and the `rustfmt` the repository pins.
        assert_eq!(with(TestTool::Rust), ["vlie-xtask"]);
    }

    /// A test that needs the JDK or the Kotlin libraries fails in CI without
    /// them, or passes with the wrong ones, and a crate gets them only when its
    /// manifest says so. The harness of the gold fixtures puts both on the
    /// class path of every source it reads.
    #[test]
    fn a_crate_that_reads_a_jdk_names_it() {
        let (root, graph) = workspace();
        for package in &graph.all_packages {
            let dirs: Vec<_> = match package.as_str() {
                // It implements the check, and this crate searches for it.
                "vlie-common" | "vlie-xtask" => continue,
                "vlie" => vec![root.join("src"), root.join("tests/it")],
                name => ["src", "tests"]
                    .map(|dir| root.join("crates").join(name).join(dir))
                    .to_vec(),
            };
            let tools = graph.test_tools.get(package).cloned().unwrap_or_default();
            if package == "vlie-gold" || dirs.iter().any(|dir| any_source(dir, reads_a_jdk)) {
                assert!(
                    tools.contains(&TestTool::Jdk),
                    "{package} names no jdk in [package.metadata.vlie]"
                );
            }
        }
        // Only the harness itself is tested with fixtures of other releases.
        assert_eq!(
            graph.test_tools["vlie-gold"],
            [TestTool::Gold, TestTool::Jdk]
        );
    }

    /// Whether `matches` holds for the text of a source file below `dir`.
    fn any_source(dir: &Path, matches: fn(&str) -> bool) -> bool {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return false;
        };
        entries.flatten().any(|entry| {
            let path = entry.path();
            if path.is_dir() {
                return any_source(&path, matches);
            }
            path.extension().is_some_and(|extension| extension == "rs")
                && std::fs::read_to_string(&path).is_ok_and(|text| matches(&text))
        })
    }

    fn reads_a_jdk(text: &str) -> bool {
        const HELPERS: [&str; 4] = [
            "GoldWriter::",
            "jdk_jar_entry()",
            "detect_jdk()",
            "detect_kotlin_stdlib()",
        ];
        HELPERS.iter().any(|helper| text.contains(helper)) || {
            let mut checks = text.split("lacks(").skip(1);
            checks.any(|rest| {
                let what = rest.trim_start().get(..60).unwrap_or(rest);
                ["JDK", "Kotlin", "kotlin-stdlib", "ct.sym"]
                    .iter()
                    .any(|name| what.contains(name))
            })
        }
    }

    #[test]
    fn the_gold_jobs_hold_every_fixture_once() {
        let (root, _) = workspace();
        let fixtures = selection::all(&root).expect("fixtures");
        let jobs = gold_jobs(&fixtures);
        assert_eq!(jobs.len(), GOLD_JOBS);
        let mut dealt: Vec<_> = jobs.iter().flat_map(|(_, share)| share).copied().collect();
        dealt.sort_unstable();
        assert_eq!(
            dealt,
            fixtures.iter().map(String::as_str).collect::<Vec<_>>()
        );
        let sizes = jobs.iter().map(|(_, share)| share.len());
        let (least, most) = (sizes.clone().min(), sizes.max());
        assert!(
            most.zip(least)
                .is_some_and(|(most, least)| most - least <= 1)
        );
    }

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
