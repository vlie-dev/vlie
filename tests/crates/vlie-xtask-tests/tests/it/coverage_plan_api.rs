// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Coverage planning for the current package graph and a scratch Git change.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};
use vlie_xtask_verify::verify::coverage_plan::{self, Mode};
use vlie_xtask_verify::verify::graph::WorkspaceGraph;
use vlie_xtask_verify::verify::jobs::TestList;

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=.no-hooks",
        ])
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

fn commit(root: &Path) {
    git(root, &["add", "."]);
    git(root, &["commit", "--allow-empty", "-qm", "fixture"]);
}

fn plan(root: &Path, mode: &str) -> Value {
    let mode = if mode == "full" {
        Mode::Full
    } else {
        Mode::Changed
    };
    let graph = WorkspaceGraph::load(root).unwrap();
    let suites: serde_json::Map<_, _> = graph
        .all_packages
        .iter()
        .map(|name| {
            (
                name.clone(),
                json!({
                    "package-name": name,
                    "testcases": {"contract": {"filter-match": {"status": "matches"}}},
                }),
            )
        })
        .collect();
    let list: TestList = serde_json::from_value(json!({"rust-suites": suites})).unwrap();
    serde_json::to_value(coverage_plan::from_test_list(root, mode, &list).unwrap()).unwrap()
}

fn unit_packages(plan: &Value) -> BTreeSet<String> {
    plan["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|job| job["kind"] == "unit")
        .flat_map(|job| job["crates"].as_array().unwrap())
        .map(|name| name.as_str().unwrap().to_owned())
        .collect()
}

/// The names come from manifests and trees alone, including new test owners.
#[test]
fn a_new_crate_and_a_new_test_crate_are_planned_by_themselves() {
    let checkout = tempfile::tempdir().unwrap();
    let root = checkout.path();
    write(
        root,
        "Cargo.toml",
        "[package]\nname = \"vlie\"\n[workspace]\nmembers = [\"crates/new\", \"crates/tools\"]\n",
    );
    write(root, "Cargo.lock", "# fixture\n");
    write(root, "crates/new/Cargo.toml", "[package]\nname = \"new\"\n");
    write(root, "crates/new/tests/it.rs", "");
    write(
        root,
        "crates/tools/Cargo.toml",
        "[package]\nname = \"tools\"\n[package.metadata.vlie]\ntest-crate = true\ntest-tools = [\"maven\"]\n",
    );
    for tree in ["diagnostics", "pipeline"] {
        write(root, &format!("tests/{tree}/java/01-a/A.java"), "");
    }
    write(root, "tests/layers/cst/kotlin/A.kt", "");
    write(root, "tests/layers/cst/kotlin/A.kt.cst.gold", "");
    write(
        root,
        ".config/test-jobs.toml",
        "[[group]]\nname = 'New language contracts'\npackages = ['new', 'vlie']\n[[group]]\nname = 'Tool contracts'\npackages = ['tools']\n[[gold]]\nname = 'lexical rules'\ndiagnostics = [1]\n",
    );
    git(root, &["init", "-q"]);
    commit(root);
    let full = plan(root, "full");
    assert_eq!(full["crates"]["tools"]["test_crate"], true);
    assert_eq!(full["crates"]["new"]["test_crate"], false);
    assert_eq!(full["crates"]["new"]["integration_targets"], json!(["it"]));
    let jobs = full["jobs"].as_array().unwrap();
    let names: Vec<_> = jobs
        .iter()
        .map(|job| job["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "New language contracts",
            "Tool contracts",
            "java: lexical rules",
            "kotlin: layers gold fixtures",
            "java: pipeline gold fixtures"
        ]
    );
    assert_eq!(jobs[0]["kind"], "unit");
    assert_eq!(jobs[0]["crates"], json!(["new", "vlie"]));
    write(root, "crates/new/tests/it.rs", "// edit\n");
    commit(root);
    let changed = plan(root, "changed");
    assert_eq!(changed["mode"], "changed");
    assert_eq!(unit_packages(&changed), BTreeSet::from(["new".to_owned()]));
    for file in ["Cargo.toml", "Cargo.lock"] {
        let source = fs::read_to_string(root.join(file)).unwrap();
        write(root, file, &format!("{source}\n# root dependency edit\n"));
        commit(root);
        assert_eq!(
            unit_packages(&plan(root, "changed")),
            BTreeSet::from(["new".to_owned(), "tools".to_owned(), "vlie".to_owned()])
        );
    }
}

#[test]
fn many_crates_keep_their_named_subjects() {
    let checkout = tempfile::tempdir().unwrap();
    let root = checkout.path();
    write(
        root,
        "Cargo.toml",
        "[package]\nname = 'root'\n[workspace]\nmembers = ['crates/a', 'crates/b']\n",
    );
    for name in ["a", "b"] {
        write(
            root,
            &format!("crates/{name}/Cargo.toml"),
            &format!("[package]\nname = '{name}'\n"),
        );
    }
    write(
        root,
        ".config/test-jobs.toml",
        "gold = []\n[[group]]\nname = 'Language'\npackages = ['a', 'b']\n[[group]]\nname = 'Root'\npackages = ['root']\n",
    );
    for tree in ["tests/diagnostics", "tests/pipeline", "tests/layers"] {
        fs::create_dir_all(root.join(tree)).unwrap();
    }
    git(root, &["init", "-q"]);
    commit(root);
    let full = plan(root, "full");
    assert_eq!(
        unit_packages(&full),
        ["a", "b", "root"].map(str::to_owned).into()
    );
    assert_eq!(full["jobs"][0]["name"], "Language");
    assert_eq!(full["jobs"][0]["crates"], json!(["a", "b"]));
}

#[test]
fn coverage_jobs_keep_exact_test_identities() {
    let checkout = tempfile::tempdir().unwrap();
    let root = checkout.path();
    write(
        root,
        "Cargo.toml",
        "[package]\nname = 'root'\n[workspace]\nmembers = []\n",
    );
    write(
        root,
        ".config/test-jobs.toml",
        "gold = []\n[[group]]\nname = 'Root contracts'\npackages = ['root']\n",
    );
    for tree in ["tests/diagnostics", "tests/pipeline", "tests/layers"] {
        fs::create_dir_all(root.join(tree)).unwrap();
    }
    git(root, &["init", "-q"]);
    commit(root);
    let full = plan(root, "full");
    assert_eq!(
        full["jobs"][0]["test_ids"]["root"],
        json!(["root::contract"])
    );
}

#[test]
fn the_repository_is_planned_whole() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap();
    let graph = WorkspaceGraph::load(&root).expect("the manifests");
    let full = serde_json::to_value(coverage_plan::inventory(&root, Mode::Full).unwrap()).unwrap();
    assert_eq!(
        full["crates"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<BTreeSet<_>>(),
        graph.all_packages
    );
    for tools in ["vlie-gold", "vlie-testsuite", "vlie-test-support"] {
        assert_eq!(full["crates"][tools]["test_crate"], true, "{tools}");
    }
    assert_eq!(full["crates"]["vlie-inference-bodies"]["analysis"], true);
    assert_eq!(full["crates"]["vlie-xtask"]["analysis"], false);
}
