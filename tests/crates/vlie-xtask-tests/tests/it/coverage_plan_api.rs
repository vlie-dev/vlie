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
    serde_json::to_value(coverage_plan::from_workspace(root, mode).unwrap()).unwrap()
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
        write(root, &format!("tests/{tree}/kotlin/01-a/A.kt"), "");
    }
    write(root, "tests/layers/cst/java/A.java", "");
    write(root, "tests/layers/cst/java/A.java.cst.gold", "");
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
            "Gold diagnostics / Java: lexical rules",
            "Gold diagnostics / Kotlin: lexical rules",
            "Gold layers / Java",
            "Gold layers / Kotlin",
            "Gold pipeline / Java",
            "Gold pipeline / Kotlin"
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
    let full = coverage_plan::from_workspace(root, Mode::Full).unwrap();
    let graph = WorkspaceGraph::load(root).unwrap();
    let listing: TestList = serde_json::from_value(json!({"rust-suites": {
        "root": {"package-name": "root", "testcases": {"contract": {"filter-match": {"status": "matches"}}}}
    }})).unwrap();
    let expected = vlie_xtask::ci::coverage::measure::expected_unit_tests(
        root,
        &graph,
        &full.jobs[0],
        &listing,
    )
    .unwrap();
    assert_eq!(
        expected["root"],
        BTreeSet::from(["root::contract".to_owned()])
    );
    let unknown: TestList = serde_json::from_value(json!({"rust-suites": {}})).unwrap();
    assert!(
        vlie_xtask::ci::coverage::measure::expected_unit_tests(
            root,
            &graph,
            &full.jobs[0],
            &unknown
        )
        .is_err()
    );
}

#[test]
fn the_repository_is_planned_whole() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap();
    let graph = WorkspaceGraph::load(&root).expect("the manifests");
    let full =
        serde_json::to_value(coverage_plan::from_workspace(&root, Mode::Full).unwrap()).unwrap();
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

#[test]
fn a_local_inventory_proves_every_split_test_has_one_subject() {
    use vlie_xtask::ci::coverage::measure::expected_unit_tests;

    let checkout = tempfile::tempdir().unwrap();
    let root = checkout.path();
    write(
        root,
        "Cargo.toml",
        "[package]\nname = 'root'\n[workspace]\nmembers = []\n",
    );
    let config = "gold = []\n[[group]]\nname = 'Parser'\npackage = 'root'\nmodules = ['parse']\n[[group]]\nname = 'Resolution'\npackage = 'root'\nmodules = ['resolve']\n";
    write(root, ".config/test-jobs.toml", config);
    for tree in ["tests/diagnostics", "tests/pipeline", "tests/layers"] {
        fs::create_dir_all(root.join(tree)).unwrap();
    }
    git(root, &["init", "-q"]);
    commit(root);
    let plan = coverage_plan::from_workspace(root, Mode::Full).unwrap();
    let graph = WorkspaceGraph::load(root).unwrap();
    let listing: TestList = serde_json::from_value(json!({"rust-suites": {
        "root::it": {"package-name": "root", "testcases": {
            "parse::valid": {"filter-match": {"status": "matches"}},
            "resolve::valid": {"filter-match": {"status": "matches"}},
        }}
    }}))
    .unwrap();
    assert_eq!(
        expected_unit_tests(root, &graph, &plan.jobs[0], &listing).unwrap()["root"],
        BTreeSet::from(["root::it::parse::valid".to_owned()])
    );
    assert_eq!(
        expected_unit_tests(root, &graph, &plan.jobs[1], &listing).unwrap()["root"],
        BTreeSet::from(["root::it::resolve::valid".to_owned()])
    );
    // The local parser job detects a gap or duplicate even in a different
    // subject of this package, before running any test.
    for rule in ["['other']", "['parse', 'resolve']"] {
        write(
            root,
            ".config/test-jobs.toml",
            &config.replace("['resolve']", rule),
        );
        assert!(expected_unit_tests(root, &graph, &plan.jobs[0], &listing).is_err());
    }
}
