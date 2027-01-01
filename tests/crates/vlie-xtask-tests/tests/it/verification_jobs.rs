// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::json;
use vlie_xtask_core::workspace::workspace_root;
use vlie_xtask_verify::verify::{graph::WorkspaceGraph, jobs::{self, TestJobsArgs, TestTool}, selection};

#[derive(Deserialize)]
struct Job {
    name: String,
    crates: String,
    tools: BTreeSet<TestTool>,
    mise: String,
    sync: String,
    filter: String,
    partition: String,
}

fn workspace() -> (PathBuf, WorkspaceGraph) {
    let root = workspace_root().expect("workspace root");
    let graph = WorkspaceGraph::load(&root).expect("workspace manifests");
    (root, graph)
}

fn plan(graph: &WorkspaceGraph, gold: &Path) -> Vec<Job> {
    let suites: serde_json::Map<_, _> = graph.all_packages.iter()
        .flat_map(|package| ["", "::it"].map(|binary| (package, format!("{package}{binary}"))))
        .map(|(package, name)| (name, json!({
            "package-name": package,
            "testcases": {"works": {"ignored": false, "filter-match": {"status": "matches"}}},
        }))).collect();
    let tests = gold.join("listing.json");
    std::fs::write(&tests, serde_json::to_vec(&json!({"rust-suites": suites})).unwrap()).unwrap();
    let output = jobs::plan(&TestJobsArgs {tests, gold: gold.join("fixtures"), base: None, archives: None}).unwrap();
    let line = output.lines().find_map(|line| line.strip_prefix("crates=")).expect("crate jobs");
    serde_json::from_str(line).expect("job list")
}

fn split_counts(root: &Path, graph: &WorkspaceGraph) -> BTreeMap<String, usize> {
    graph.crate_dirs().filter_map(|(dir, name)| {
        let manifest: toml::Value = toml::from_str(&std::fs::read_to_string(root.join(dir).join("Cargo.toml")).unwrap()).unwrap();
        let metadata = manifest.get("package")?.get("metadata")?.get("vlie")?;
        let parts = metadata.get("test-jobs")?.as_integer()?;
        let group = usize::from(metadata.get("test-group").is_some());
        Some((name.to_owned(), usize::try_from(parts).unwrap() + group))
    }).collect()
}

#[test]
fn a_full_run_tests_every_crate() {
    let (root, graph) = workspace();
    let temporary = tempfile::tempdir().unwrap();
    let jobs = plan(&graph, temporary.path());
    let expected: Vec<_> = graph.all_packages.iter().map(String::as_str).collect();
    let splits = split_counts(&root, &graph);
    let mut run: Vec<_> = jobs.iter().flat_map(|job| job.crates.split(' ')).collect();
    run.sort_unstable();
    // Only the parts of a crate that is split name it more than once.
    for name in &expected {
        let count = splits.get(*name).copied().unwrap_or(1);
        assert_eq!(
            run.iter().filter(|krate| *krate == name).count(),
            count,
            "{name}"
        );
    }
    run.dedup();
    assert_eq!(run, expected);
    let whole = jobs
        .iter()
        .filter(|job| !splits.contains_key(&job.crates));
    assert!(whole.clone().count() > 1);
    for job in whole {
        assert_eq!((&*job.filter, &*job.partition), ("", ""), "{}", job.name);
    }
}

/// Neither a JDK nor a tool is installed for a crate that starts none.
#[test]
fn a_job_installs_only_what_its_crates_name() {
    let (root, graph) = workspace();
    let temporary = tempfile::tempdir().unwrap();
    let jobs = plan(&graph, temporary.path());
    let splits = split_counts(&root, &graph);
    for job in &jobs {
        for krate in job.crates.split(' ') {
            let named = graph.test_tools.get(krate).cloned().unwrap_or_default();
            let named: BTreeSet<_> = named.into_iter().collect();
            if splits.contains_key(krate) {
                assert!(job.tools.is_subset(&named), "{krate} in {}", job.name);
            } else {
                assert_eq!(job.tools, named, "{krate} in {}", job.name);
            }
        }
    }
    let of = |name: &str| {
        let mut jobs = jobs.iter();
        jobs.find(|job| job.name == name).expect("a job of its own")
    };
    let bazel = of("vlie-project-tests Bazel");
    assert_eq!((&*bazel.mise, &*bazel.sync), ("bazel", ""));
    assert!(bazel.tools.contains(&TestTool::Android));
    for part in 1..=3 {
        let builds = of(&format!("vlie-project-tests {part} of 3"));
        assert_eq!(
            (&*builds.mise, &*builds.sync),
            ("gradle maven", "gradle java")
        );
        assert!(!builds.tools.contains(&TestTool::Android));
    }
    let project = of("vlie-sync-dispatch");
    assert_eq!((&*project.mise, &*project.sync), ("gradle maven", ""));
    assert_eq!((&*project.filter, &*project.partition), ("", ""));
    assert_eq!(of("vlie-oracle").mise, "kotlin");
    assert_eq!(of("vlie-xtask").mise, "");
    assert_eq!(
        of("vlie-xtask-verify").tools,
        BTreeSet::from([TestTool::Rust])
    );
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
    assert_eq!(
        with(TestTool::Android),
        ["vlie-project-tests", "vlie-sync-bazel"]
    );
    assert_eq!(
        with(TestTool::Bazel),
        [
            "vlie-project-tests",
            "vlie-sync-bazel",
            "vlie-workspace",
            "vlie-workspace-tests",
        ]
    );
    // Tests that start Cargo or rustfmt get the pinned Rust toolchain.
    assert_eq!(
        with(TestTool::Rust),
        ["vlie-xtask", "vlie-xtask-tests", "vlie-xtask-verify"]
    );
}

/// A test that needs the JDK or the Kotlin libraries fails in CI without
/// them, or passes with the wrong ones, and a crate gets them only when its
/// manifest says so. The harness of the gold fixtures puts both on the
/// class path of every source it reads.
#[test]
fn a_crate_that_reads_a_jdk_names_it() {
    let (root, graph) = workspace();
    for (dir, package) in graph.crate_dirs() {
        let dirs: Vec<_> = match package {
            // It implements the check, and this crate searches for it.
            "vlie-core" | "vlie-runtime" | "vlie-xtask" => continue,
            "vlie" => vec![root.join("src")],
            _ => ["src", "tests"]
                .map(|sub| root.join(dir).join(sub))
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

#[test]
fn the_gold_jobs_hold_every_fixture_once() {
    let (root, graph) = workspace();
    let temporary = tempfile::tempdir().unwrap();
    let _ = plan(&graph, temporary.path());
    let fixtures = selection::all(&root).expect("fixtures");
    let jobs: Vec<_> = std::fs::read_dir(temporary.path().join("fixtures")).unwrap()
        .map(|file| std::fs::read_to_string(file.unwrap().path()).unwrap()).collect();
    assert_eq!(jobs.len(), 8);
    let mut dealt: Vec<_> = jobs.iter().flat_map(|share| share.lines()).collect();
    dealt.sort_unstable();
    assert_eq!(
        dealt,
        fixtures.iter().map(String::as_str).collect::<Vec<_>>()
    );
    let sizes = jobs.iter().map(|share| share.lines().count());
    let (least, most) = (sizes.clone().min(), sizes.max());
    assert!(
        most.zip(least)
            .is_some_and(|(most, least)| most - least <= 1)
    );
}

fn any_source(dir: &Path, matches: fn(&str) -> bool) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let path = entry.path();
        if path.is_dir() {
            return any_source(&path, matches);
        }
        !path.ends_with("vlie-xtask-tests/tests/it/verification_jobs.rs")
            && path.extension().is_some_and(|extension| extension == "rs")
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
