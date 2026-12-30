// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask test-jobs`: the test jobs of a CI run, one for each crate and
//! one for each topic of the gold tests.
//!
//! A pull request gets the jobs of what `verify --fast` selects, and every
//! other run gets all of them. No list of crates or topics is kept by hand:
//! the crates come from the tests nextest lists in the binaries CI built, and
//! the topics from the folders of the gold fixtures. A crate names the tools
//! its tests start in its own manifest, under `[package.metadata.vlie]`. The
//! same list decides which test archives are written (`archives`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use serde::{Deserialize, Serialize};

use super::changes::rust_diff;
use super::{ChangeScope, EditScope, Tier, WorkspaceGraph, archives, selection};
use crate::workspace::workspace_root;

/// Arguments for `cargo xtask test-jobs`.
#[derive(Args)]
pub(crate) struct TestJobsArgs {
    /// What `cargo nextest list --workspace --message-format json` printed.
    #[arg(long)]
    tests: PathBuf,
    /// Keep to what the commits since this Git reference can affect. Without
    /// it, every test runs.
    #[arg(long)]
    base: Option<String>,
    /// Directory to write the fixture list of each gold job to, for
    /// `VLIE_GOLD_ONLY`.
    #[arg(long)]
    gold: PathBuf,
    /// Directory to write the test archive of each crate job to, as
    /// `nextest-<crate>.tar.zst`. The workspace's tests must be built.
    #[arg(long)]
    archives: Option<PathBuf>,
}

/// A tool only some crates' tests start, which their jobs install.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum TestTool {
    /// The Android fixture of the Bazel tests, built ahead of them.
    Android,
    Bazel,
    Gradle,
    /// The oldest Gradle the sync supports, which runs on JDK 11.
    #[serde(rename = "gradle-5")]
    Gradle5,
    #[serde(rename = "jdk-11")]
    Jdk11,
    Kotlinc,
    /// Maven, with the plugins the offline tests build with.
    Maven,
    /// The Rust `rust-toolchain.toml` pins. Without it, rustup would download
    /// it in the middle of the first test that starts a Rust tool here.
    Rust,
}

/// The job that runs the tests of one crate.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub(super) struct CrateJob {
    #[serde(rename = "crate")]
    pub(super) krate: String,
    tools: Vec<TestTool>,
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
    /// The crates with a test a plain run starts: neither ignored nor left to
    /// the gold jobs by nextest's default filter.
    fn crates(&self) -> BTreeSet<&str> {
        self.suites
            .values()
            .filter(|suite| {
                suite
                    .testcases
                    .values()
                    .any(|test| test.filter.status == "matches")
            })
            .map(|suite| suite.package.as_str())
            .collect()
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

/// One job for each crate that has tests and is `selected`; `None` selects
/// all of them.
pub(super) fn crate_jobs(
    list: &TestList,
    graph: &WorkspaceGraph,
    selected: Option<&BTreeSet<String>>,
) -> Vec<CrateJob> {
    list.crates()
        .into_iter()
        .filter(|krate| selected.is_none_or(|selected| selected.contains(*krate)))
        .map(|krate| CrateJob {
            krate: krate.to_owned(),
            tools: graph.test_tools.get(krate).cloned().unwrap_or_default(),
        })
        .collect()
}

/// The fixtures of each topic, a folder of `tests/diagnostics/<language>/` or
/// `tests/pipeline/<language>/`. Java and Kotlin share a topic.
fn gold_topics(fixtures: &BTreeSet<String>) -> Result<BTreeMap<String, Vec<&str>>> {
    let mut topics: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for fixture in fixtures {
        let parts: Vec<_> = fixture.split('/').collect();
        let topic = match parts.as_slice() {
            ["tests", "diagnostics", _, topic, _] => (*topic).to_owned(),
            ["tests", "pipeline", _, topic, _] => format!("pipeline-{topic}"),
            _ => bail!("{fixture} is in no topic of the gold tests"),
        };
        topics.entry(topic).or_default().push(fixture);
    }
    Ok(topics)
}

fn write_list<'a>(dir: &Path, name: &str, lines: impl IntoIterator<Item = &'a str>) -> Result<()> {
    let path = dir.join(format!("{name}.txt"));
    let text: String = lines.into_iter().flat_map(|line| [line, "\n"]).collect();
    std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))
}

/// Prints the jobs as `name=value` lines for `GITHUB_OUTPUT`.
pub(crate) fn run(args: &TestJobsArgs) -> Result<()> {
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

    let (crates, fixtures, layers, edits) = match &args.base {
        Some(base) => {
            let scope = ChangeScope::detect(&root, &graph, Some(base))?;
            ensure!(scope.git_available, "git cannot tell what changed");
            let fixtures = selection::select(&root, &scope, &rust_diff(&root, Some(base)))?;
            (
                crate_jobs(&list, &graph, Some(&scope.fast_crates())),
                fixtures,
                scope.run_layers,
                EditScope::Stated,
            )
        }
        None => (
            crate_jobs(&list, &graph, None),
            selection::all(&root)?,
            true,
            EditScope::Full,
        ),
    };

    let topics = gold_topics(&fixtures)?;
    std::fs::create_dir_all(&args.gold)
        .with_context(|| format!("creating {}", args.gold.display()))?;
    for (topic, of_topic) in &topics {
        write_list(&args.gold, topic, of_topic.iter().copied())?;
    }
    if let Some(dir) = &args.archives {
        archives::write(&root, &list, &graph, &crates, dir)?;
    }

    println!("crates={}", serde_json::to_string(&crates)?);
    println!(
        "topics={}",
        serde_json::to_string(&topics.keys().collect::<Vec<_>>())?
    );
    println!("layers={layers}");
    println!("edits={}", edits.as_env());
    Ok(())
}

impl ChangeScope {
    /// Every crate whose tests `verify --fast` runs: those of its crate test
    /// step, and `vlie-testsuite`, which has a step of its own.
    fn fast_crates(&self) -> BTreeSet<String> {
        let mut crates = self.test_crates(Tier::Fast);
        if self.run_meta_testsuite {
            crates.insert(super::TESTSUITE.to_owned());
        }
        crates
    }
}

#[cfg(test)]
pub(super) mod tests {
    use serde_json::json;

    use super::super::{CargoMetadata, MetaPackage};
    use super::*;

    /// The workspace's own manifests, read without Cargo: CI replays these
    /// tests from an archive on a machine without the toolchain.
    pub(in super::super) fn workspace() -> (PathBuf, WorkspaceGraph) {
        let root = workspace_root().expect("workspace root");
        let manifest = |dir: &Path| -> toml::Table {
            let text = std::fs::read_to_string(dir.join("Cargo.toml")).expect("a manifest");
            toml::from_str(&text).expect("a valid manifest")
        };
        let members = manifest(&root)["workspace"]["members"].clone();
        let members: Vec<String> = members.try_into().expect("member paths");
        let packages = std::iter::once(String::new())
            .chain(members)
            .map(|member| {
                let dir = root.join(member);
                let mut package = manifest(&dir)["package"].clone();
                let metadata = package
                    .as_table_mut()
                    .and_then(|table| table.remove("metadata"))
                    .map(|tables| tables.try_into().expect("metadata tables"));
                MetaPackage {
                    name: package["name"].as_str().expect("a name").to_owned(),
                    manifest_path: dir.join("Cargo.toml"),
                    dependencies: vec![],
                    metadata,
                }
            })
            .collect();
        let graph = WorkspaceGraph::from_metadata(&root, CargoMetadata { packages });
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

    fn names(jobs: &[CrateJob]) -> Vec<&str> {
        jobs.iter().map(|job| job.krate.as_str()).collect()
    }

    /// A job runs the tests of the package it is named after, so each test
    /// runs once when each package has one job.
    #[test]
    fn a_full_run_has_one_job_for_every_crate_with_tests() {
        let (_, graph) = workspace();
        let list = listing(&graph);
        let jobs = crate_jobs(&list, &graph, None);
        let expected: Vec<_> = graph.all_packages.iter().map(String::as_str).collect();
        assert_eq!(names(&jobs), expected);
        for suite in list.suites.values() {
            let of_suite = jobs.iter().filter(|job| job.krate == suite.package);
            assert_eq!(of_suite.count(), 1, "{}", suite.package);
        }
    }

    #[test]
    fn a_change_gets_the_jobs_of_the_crates_it_selects() {
        let (_, graph) = workspace();
        let list = listing(&graph);
        for (files, expected) in [
            (vec!["crates/vlie-config/src/lib.rs"], vec!["vlie-config"]),
            // The client and the engine start each other.
            (vec!["crates/vlied/src/lib.rs"], vec!["vlie", "vlied"]),
            // An analysis crate also runs the suite over its diagnostics.
            (
                vec![
                    "crates/vlie-def/src/lib.rs",
                    "crates/vlie-config/src/lib.rs",
                ],
                vec!["vlie-config", "vlie-def", "vlie-testsuite"],
            ),
            (
                vec![".github/actions/upload-files/upload.mjs"],
                vec!["vlie-xtask"],
            ),
            (vec!["guide/src/SUMMARY.md"], vec![]),
        ] {
            let selected = scope(&graph, &files).fast_crates();
            let jobs = crate_jobs(&list, &graph, Some(&selected));
            assert_eq!(names(&jobs), expected, "{files:?}");
        }
        let selected = scope(&graph, &[".config/nextest.toml"]).fast_crates();
        assert_eq!(selected, graph.all_packages);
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
        assert_eq!(names(&crate_jobs(&list, &graph, None)), ["vlie-config"]);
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
    }

    /// Its tests start the `cargo` and the `rustfmt` the repository pins.
    #[test]
    fn the_job_of_xtask_installs_rust() {
        let (_, graph) = workspace();
        assert_eq!(graph.test_tools["vlie-xtask"], [TestTool::Rust]);
    }

    #[test]
    fn the_topics_hold_every_fixture_once() {
        let (root, _) = workspace();
        let fixtures = selection::all(&root).expect("fixtures");
        let topics = gold_topics(&fixtures).expect("topics");
        let listed: Vec<_> = topics.values().flatten().copied().collect();
        assert_eq!(listed.len(), fixtures.len());
        let listed: BTreeSet<_> = listed.into_iter().collect();
        assert_eq!(listed, fixtures.iter().map(String::as_str).collect());
        for tree in ["tests/diagnostics", "tests/pipeline"] {
            for language in ["java", "kotlin"] {
                let dir = root.join(tree).join(language);
                for entry in std::fs::read_dir(dir).expect("a language folder") {
                    let folder = entry.expect("a topic folder").file_name();
                    let folder = folder.to_string_lossy();
                    let topic = match tree {
                        "tests/pipeline" => format!("pipeline-{folder}"),
                        _ => folder.into_owned(),
                    };
                    assert!(topics.contains_key(&topic), "{tree}/{language}: {topic}");
                }
            }
        }
    }

    #[test]
    fn a_topic_joins_the_languages_and_no_other_folder() {
        let fixtures = BTreeSet::from(
            [
                "tests/diagnostics/java/02-modifiers/A.java",
                "tests/diagnostics/java/02-modifiers-and-declaration/B.java",
                "tests/diagnostics/kotlin/02-modifiers/C.kt",
                "tests/pipeline/kotlin/02-modifiers/D.kt",
            ]
            .map(str::to_owned),
        );
        let topics = gold_topics(&fixtures).expect("topics");
        let sizes: Vec<_> = topics.iter().map(|(t, f)| (t.as_str(), f.len())).collect();
        assert_eq!(
            sizes,
            [
                ("02-modifiers", 2),
                ("02-modifiers-and-declaration", 1),
                ("pipeline-02-modifiers", 1),
            ]
        );
        assert!(gold_topics(&BTreeSet::from(["tests/layers/A.java".to_owned()])).is_err());
    }
}
