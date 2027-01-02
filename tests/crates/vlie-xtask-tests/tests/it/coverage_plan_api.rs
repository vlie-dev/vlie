// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Coverage planning for the current package graph and a scratch Git change.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::json;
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
