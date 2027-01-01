// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::json;
use vlie_xtask_core::workspace::workspace_root;
use vlie_xtask_verify::verify::{
    graph::WorkspaceGraph,
    jobs::{self, TestJobsArgs, TestTool},
    selection,
};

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
    std::fs::write(
        &tests,
        serde_json::to_vec(&json!({"rust-suites": suites})).unwrap(),
    )
    .unwrap();
    let output = jobs::plan(&TestJobsArgs {
        tests,
        gold: gold.join("fixtures"),
        base: None,
        archives: None,
    })
    .unwrap();
    let line = output
        .lines()
        .find_map(|line| line.strip_prefix("crates="))
        .expect("crate jobs");
    serde_json::from_str(line).expect("job list")
}

fn split_counts(root: &Path, graph: &WorkspaceGraph) -> BTreeMap<String, usize> {
    graph
        .crate_dirs()
        .filter_map(|(dir, name)| {
            let manifest: toml::Value = toml::from_str(
                &std::fs::read_to_string(root.join(dir).join("Cargo.toml")).unwrap(),
            )
            .unwrap();
            let metadata = manifest.get("package")?.get("metadata")?.get("vlie")?;
            let parts = metadata.get("test-jobs")?.as_integer()?;
            let group = usize::from(metadata.get("test-group").is_some());
            Some((name.to_owned(), usize::try_from(parts).unwrap() + group))
        })
        .collect()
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
    let whole = jobs.iter().filter(|job| !splits.contains_key(&job.crates));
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
    for (name, tools) in [
        ("vlie-ide-tests", BTreeSet::from([TestTool::Jdk])),
        (
            "vlie-inference-tests",
            BTreeSet::from([TestTool::Jdk, TestTool::Kotlinc]),
        ),
    ] {
        for part in 1..=2 {
            let job = of(&format!("{name} {part} of 2"));
            assert_eq!(job.tools, tools);
            assert_eq!(job.partition, format!("slice:{part}/2"));
            assert!(job.filter.is_empty());
        }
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
    let jobs: Vec<_> = std::fs::read_dir(temporary.path().join("fixtures"))
        .unwrap()
        .map(|file| std::fs::read_to_string(file.unwrap().path()).unwrap())
        .collect();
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

/// The public planner follows the graph in a scratch Git workspace, including
/// a dev dependency, a build dependency, a platform dependency and an
/// executable that a test starts. Changes to either root dependency file
/// select every crate, every fixture and the layer checks.
#[test]
fn dependency_changes_follow_transitive_test_consumers_and_root_fallback() {
    const CHILD: &str = "VLIE_TEST_JOB_PLAN";
    if let Some(output) = std::env::var_os(CHILD) {
        let root = std::env::current_dir().unwrap();
        let text = jobs::plan(&TestJobsArgs {
            tests: root.join("listing.json"),
            base: Some("HEAD".into()),
            gold: root.join("planned-gold"),
            archives: None,
        })
        .unwrap();
        std::fs::write(output, text).unwrap();
        return;
    }

    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let write = |path: &str, text: &str| {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let members = [
        ("crates/base/vlie-core", "vlie-core", ""),
        (
            "crates/syntax/vlie-lexing",
            "vlie-lexing",
            "[dependencies]\nvlie-core = \"1\"\n",
        ),
        (
            "crates/frontend/vlie-workspace-type-index",
            "vlie-workspace-type-index",
            "[build-dependencies]\nvlie-lexing = \"1\"\n",
        ),
        (
            "tests/crates/consumer",
            "consumer",
            "[target.'cfg(unix)'.dev-dependencies]\nvlie-workspace-type-index = \"1\"\n",
        ),
        (
            "crates/tool",
            "tool-package",
            "[dependencies]\nvlie-core = \"1\"\n",
        ),
        (
            "tests/crates/runner",
            "runner",
            "[package.metadata.vlie]\ntest-binaries = [\"tool\"]\n",
        ),
        ("crates/tools/vlie-xtask-guide", "vlie-xtask-guide", ""),
        ("crates/independent", "independent", ""),
    ];
    let directories = members
        .iter()
        .map(|(dir, _, _)| format!("{dir:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    let manifest =
        format!("[package]\nname = \"planner-root\"\n[workspace]\nmembers = [{directories}]\n");
    write("Cargo.toml", &manifest);
    write("Cargo.lock", "version = 4\n");
    for (directory, name, extra) in members {
        write(
            &format!("{directory}/Cargo.toml"),
            &format!("[package]\nname = {name:?}\n{extra}"),
        );
        write(&format!("{directory}/src/lib.rs"), "");
    }
    write("crates/tool/src/bin/tool.rs", "fn main() {}\n");
    for (path, text) in [
        ("tests/diagnostics/java/00-lexical/A.java", "class A {}\n"),
        (
            "tests/diagnostics/kotlin/08-type-compatibility/B.kt",
            "class B\n",
        ),
        ("tests/pipeline/java/01-expressions/C.java", "class C {}\n"),
        ("guide/src/index.md", "Guide\n"),
        ("guide/src/supported-platforms.md", "Platforms\n"),
    ] {
        write(path, text);
    }
    let graph = WorkspaceGraph::load(root).unwrap();
    let suites: serde_json::Map<_, _> = graph
        .all_packages
        .iter()
        .map(|name| {
            (
                name.clone(),
                json!({
                    "package-name": name,
                    "testcases": {"works": {"filter-match": {"status": "matches"}}},
                }),
            )
        })
        .collect();
    write("listing.json", &json!({"rust-suites": suites}).to_string());
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .args([
                "-c",
                "user.name=Vlie test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(root)
            .env_remove("GIT_CONFIG_COUNT")
            .env_remove("GIT_CONFIG_PARAMETERS")
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
    };
    git(&["init", "-q"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "fixture"]);

    let selected = |file: &str, changed_text: &str| {
        let previous = std::fs::read_to_string(root.join(file)).unwrap();
        write(file, changed_text);
        let output = root.join("plan.txt");
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "verification_jobs::dependency_changes_follow_transitive_test_consumers_and_root_fallback"])
            .env(CHILD, &output)
            .current_dir(root).output().unwrap();
        assert!(run.status.success(), "{run:?}");
        let plan = std::fs::read_to_string(output).unwrap();
        let line = |key: &str| {
            plan.lines()
                .find_map(|line| line.strip_prefix(key))
                .unwrap()
        };
        let jobs: Vec<Job> = serde_json::from_str(line("crates=")).unwrap();
        let names: BTreeSet<String> = jobs
            .iter()
            .flat_map(|job| job.crates.split(' ').map(str::to_owned))
            .collect();
        let lists: Vec<String> = serde_json::from_str(line("gold=")).unwrap();
        let fixtures: BTreeSet<String> = lists
            .iter()
            .flat_map(|name| {
                std::fs::read_to_string(root.join("planned-gold").join(format!("{name}.txt")))
                    .unwrap()
                    .lines()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .collect();
        let layers = line("layers=") == "true";
        write(file, &previous);
        (names, fixtures, layers)
    };
    let (crates, _, _) = selected("crates/base/vlie-core/src/lib.rs", "pub fn changed() {}\n");
    assert_eq!(
        crates,
        [
            "vlie-core",
            "vlie-lexing",
            "vlie-workspace-type-index",
            "consumer",
            "tool-package",
            "runner"
        ]
        .map(str::to_owned)
        .into()
    );
    for (file, text) in [
        ("Cargo.toml", format!("{manifest}\n# changed\n")),
        ("Cargo.lock", "version = 4\n# changed\n".to_owned()),
    ] {
        let (crates, fixtures, layers) = selected(file, &text);
        assert_eq!(crates, graph.all_packages, "{file}");
        assert_eq!(fixtures, selection::all(root).unwrap(), "{file}");
        assert!(layers, "{file}");
    }
    let (crates, gold, layers) = selected(
        "crates/syntax/vlie-lexing/src/lib.rs",
        "pub fn changed() {}\n",
    );
    assert!(crates.contains("consumer"));
    assert!(gold.contains("tests/diagnostics/java/00-lexical/A.java"));
    assert!(layers);
    let (_, gold, layers) = selected(
        "crates/frontend/vlie-workspace-type-index/src/lib.rs",
        "pub fn changed() {}\n",
    );
    assert!(gold.contains("tests/diagnostics/kotlin/08-type-compatibility/B.kt"));
    assert!(layers);
    assert!(
        selected("guide/src/supported-platforms.md", "changed\n")
            .0
            .contains("vlie-xtask-guide")
    );
    assert!(selected("guide/src/index.md", "changed\n").0.is_empty());
}
