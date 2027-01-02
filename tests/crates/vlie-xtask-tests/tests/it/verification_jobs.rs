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
    let root = workspace_root().unwrap();
    let config: toml::Value =
        toml::from_str(&std::fs::read_to_string(root.join(".config/test-jobs.toml")).unwrap())
            .unwrap();
    let mut suites = BTreeMap::<String, (String, BTreeMap<String, serde_json::Value>)>::new();
    for group in config["group"].as_array().unwrap() {
        let mut add = |package: &str, target: &str, test: &str| {
            let id = format!("{package}::{target}");
            suites
                .entry(id)
                .or_insert_with(|| (package.to_owned(), BTreeMap::new()))
                .1
                .insert(
                    test.to_owned(),
                    json!({"filter-match": {"status": "matches"}}),
                );
        };
        if let Some(packages) = group.get("packages") {
            for package in packages.as_array().unwrap() {
                add(package.as_str().unwrap(), "it", "contract");
            }
        } else {
            let package = group["package"].as_str().unwrap();
            for module in group
                .get("modules")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
            {
                let module = module.as_str().unwrap();
                let test = if module == "@root" {
                    "contract".to_owned()
                } else {
                    format!("{}::contract", module.trim_end_matches('*'))
                };
                add(package, "it", &test);
            }
            for target in group
                .get("targets")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
            {
                add(package, target.as_str().unwrap(), "contract");
            }
        }
    }
    let suites: serde_json::Map<_, _> = suites
        .into_iter()
        .map(|(id, (package, cases))| (id, json!({"package-name": package, "testcases": cases})))
        .collect();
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
    })
    .unwrap();
    let line = output
        .lines()
        .find_map(|line| line.strip_prefix("crates="))
        .expect("crate jobs");
    let jobs: Vec<Job> = serde_json::from_str(line).expect("job list");
    assert!(jobs.iter().all(|job| {
        job.crates
            .split_whitespace()
            .all(|name| graph.all_packages.contains(name))
    }));
    jobs
}

#[test]
fn a_full_run_tests_every_crate() {
    let (_, graph) = workspace();
    let temporary = tempfile::tempdir().unwrap();
    let jobs = plan(&graph, temporary.path());
    let roots = jobs
        .iter()
        .flat_map(|job| job.crates.split_whitespace().map(str::to_owned))
        .collect();
    let mut reached = graph.tested_dependency_closure(&roots).unwrap();
    reached.extend(graph.gold_crates.iter().cloned());
    assert_eq!(reached, graph.all_packages);
    assert!(jobs.iter().all(|job| job.partition.is_empty()));
}

/// The job installs only tools needed by its subject.
#[test]
fn a_job_installs_only_what_its_crates_name() {
    let (root, graph) = workspace();
    let temporary = tempfile::tempdir().unwrap();
    let jobs = plan(&graph, temporary.path());
    let configuration: toml::Value =
        toml::from_str(&std::fs::read_to_string(root.join(".config/test-jobs.toml")).unwrap())
            .unwrap();
    let groups = configuration["group"].as_array().unwrap();
    for job in &jobs {
        let named: BTreeSet<_> = job
            .crates
            .split_whitespace()
            .flat_map(|name| graph.test_tools.get(name).into_iter().flatten().copied())
            .collect();
        let group = groups
            .iter()
            .find(|group| group["name"].as_str() == Some(job.name.as_str()))
            .expect("subject configuration");
        if let Some(tools) = group.get("tools") {
            let configured: BTreeSet<TestTool> = tools.clone().try_into().unwrap();
            assert!(job.tools.is_subset(&named), "{}", job.name);
            assert_eq!(job.tools, configured, "{}", job.name);
        } else {
            assert_eq!(job.tools, named, "{}", job.name);
        }
    }
    let of = |name| {
        jobs.iter()
            .find(|job| job.name == name)
            .expect("subject job")
    };
    for name in [
        "IDE: Code actions and edits",
        "IDE: Completion and symbols",
        "IDE: Navigation, rendering and diagnostics",
    ] {
        assert_eq!(of(name).tools, BTreeSet::from([TestTool::Jdk]), "{name}");
    }
    for name in [
        "Inference: Java and shared types",
        "Inference: Kotlin and bodies",
        "Compiler oracle and source corpus",
    ] {
        assert_eq!(
            of(name).tools,
            BTreeSet::from([TestTool::Jdk, TestTool::Kotlinc]),
            "{name}"
        );
    }
    assert_eq!(
        of("Verification and repository contracts").tools,
        BTreeSet::from([TestTool::Gold, TestTool::Jdk, TestTool::Rust])
    );
    assert_eq!(
        of("Development tooling unit contracts").tools,
        BTreeSet::from([TestTool::Rust])
    );
    assert_eq!(
        of("Workspace, Git and VFS").tools,
        BTreeSet::from([
            TestTool::Bazel,
            TestTool::Jdk,
            TestTool::Jdk11,
            TestTool::Maven
        ])
    );
    let bazel = of("Bazel sync");
    assert_eq!((&*bazel.mise, &*bazel.sync), ("bazel", ""));
    assert!(bazel.tools.contains(&TestTool::Android));
    let gradle = of("Gradle sync");
    assert_eq!(
        (&*gradle.mise, &*gradle.sync),
        ("gradle maven", "gradle java")
    );
    assert!(!gradle.tools.contains(&TestTool::Android));
    assert!(!gradle.filter.is_empty());
    assert_eq!(of("Maven sync").mise, "maven");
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
    assert_eq!(with(TestTool::Android), ["vlie-project-tests"]);
    assert_eq!(
        with(TestTool::Bazel),
        [
            "vlie-project-tests",
            "vlie-workspace",
            "vlie-workspace-tests",
        ]
    );
    // Tests that start Cargo or rustfmt get the pinned Rust toolchain.
    assert_eq!(
        with(TestTool::Rust),
        ["vlie-tests", "vlie-xtask-tests", "vlie-xtask-verify-tests",]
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
        if !dir.starts_with("tests/crates/") {
            continue;
        }
        let dirs = ["src", "tests"].map(|sub| root.join(dir).join(sub));
        let tools = graph.test_tools.get(package).cloned().unwrap_or_default();
        if package == "vlie-gold-tests" || dirs.iter().any(|dir| any_source(dir, reads_a_jdk)) {
            assert!(
                tools.contains(&TestTool::Jdk),
                "{package} names no jdk in [package.metadata.vlie]"
            );
        }
    }
    // Only the harness itself is tested with fixtures of other releases.
    assert_eq!(
        graph.test_tools["vlie-gold-tests"],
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
    assert!(jobs.len() > 1);
    let mut dealt: Vec<_> = jobs.iter().flat_map(|share| share.lines()).collect();
    dealt.sort_unstable();
    assert_eq!(
        dealt,
        fixtures.iter().map(String::as_str).collect::<Vec<_>>()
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
        ("guide/book.toml", "[book]\n"),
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
    use std::fmt::Write as _;

    let mut config = "[[gold]]\nname = 'language'\ndiagnostics = [0, 8]\n".to_owned();
    for name in &graph.all_packages {
        let _ = writeln!(config, "[[group]]\nname = {name:?}\npackages = [{name:?}]");
    }
    write(".config/test-jobs.toml", &config);
    write(".config/coverage.toml", "exclude = []\n");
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
        (
            ".config/test-jobs.toml",
            format!("{config}\n# subject selection changed\n"),
        ),
        (
            ".config/coverage.toml",
            "exclude = []\n# source counting changed\n".to_owned(),
        ),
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
    assert!(
        selected("guide/src/index.md", "changed\n")
            .0
            .contains("vlie-xtask-guide")
    );
    assert!(selected("guide/book.toml", "changed\n").0.is_empty());
}

#[test]
fn test_only_library_exemption_requires_an_owned_companion_test_crate() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let write = |relative: &str, text: &str| {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "Cargo.toml",
        "[package]\nname = \"root\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
         [workspace]\nmembers = [\n  \"tests/crates/helper-lib\",\n  \"tests/crates/helper-lib-tests\",\n]\n",
    );
    write("src/lib.rs", "pub fn root() {}\n");
    write(
        "tests/crates/helper-lib/Cargo.toml",
        "[package]\nname = \"helper-lib\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
         [package.metadata.vlie]\ntest-crate = true\n",
    );
    write("tests/crates/helper-lib/src/lib.rs", "pub fn help() {}\n");
    write(
        "tests/crates/helper-lib-tests/Cargo.toml",
        "[package]\nname = \"helper-lib-tests\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
         [package.metadata.vlie]\ntest-crate = true\n",
    );
    write(
        "tests/crates/helper-lib-tests/tests/it.rs",
        "#[test]\nfn works() {}\n",
    );

    let graph = WorkspaceGraph::load(root).expect("workspace graph");

    // When `helper-lib-tests` owns a subject, `helper-lib` is exempt.
    write(
        ".config/test-jobs.toml",
        "gold = []\n[[group]]\nname = \"Helpers\"\npackages = [\"helper-lib-tests\"]\n",
    );
    let configured = jobs::subjects::Subjects::read(root, &vlie_xtask_core::filesystem::OsFiles)
        .expect("subject configuration")
        .configured_packages(&graph)
        .expect("owned companion exempts lib");
    assert_eq!(configured, BTreeSet::from(["helper-lib-tests".to_owned()]));

    // When the companion crate is NOT owned by any subject, `helper-lib` is rejected too.
    write(".config/test-jobs.toml", "gold = []\ngroup = []\n");
    let err = jobs::subjects::Subjects::read(root, &vlie_xtask_core::filesystem::OsFiles)
        .expect("subject configuration")
        .configured_packages(&graph)
        .expect_err("unowned companion must not exempt test-only library")
        .to_string();
    assert!(err.contains("has no test subject"), "{err}");

    // Without a `<package>-tests` companion at all, a test-only library under
    // `tests/crates/` without its own subject must fail.
    write(
        "Cargo.toml",
        "[package]\nname = \"root\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
         [workspace]\nmembers = [\"tests/crates/helper-lib\"]\n",
    );
    let solo_graph = WorkspaceGraph::load(root).expect("solo workspace graph");
    let err = jobs::subjects::Subjects::read(root, &vlie_xtask_core::filesystem::OsFiles)
        .expect("subject configuration")
        .configured_packages(&solo_graph)
        .expect_err("test-only library without companion must have a subject")
        .to_string();
    assert!(err.contains("helper-lib has no test subject"), "{err}");
}
