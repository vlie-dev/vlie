// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::graph::cases::{package, sample_graph};
use std::collections::BTreeSet;
use vlie_xtask_verify::verify::{
    TESTSUITE, cargo_test_args, editor_tasks,
    graph::WorkspaceGraph,
    missing_tools,
    scope::{ChangeScope, Editor, Tier},
    testsuite_args,
};

#[test]
fn an_applicable_check_without_its_tool_is_missing() {
    let graph = sample_graph();
    let scope = ChangeScope::classify(
        &graph,
        vec![
            "Cargo.toml".to_owned(),
            "README.md".to_owned(),
            "grammars/java.tmLanguage.json".to_owned(),
        ],
        true,
    );
    assert_eq!(
        missing_tools(Tier::Push, &scope, |_| false),
        [
            "cargo-nextest",
            "cargo-deny",
            "mise",
            "markdownlint-cli2",
            "prettier"
        ]
    );
    assert_eq!(
        missing_tools(Tier::Commit, &scope, |_| false),
        ["cargo-deny", "markdownlint-cli2", "prettier"]
    );
    assert!(missing_tools(Tier::Push, &scope, |_| true).is_empty());
    assert!(missing_tools(Tier::Fast, &scope, |_| false).is_empty());
}

#[test]
fn a_check_that_does_not_apply_needs_no_tool() {
    let scope = ChangeScope::classify(&sample_graph(), Vec::new(), true);
    assert!(missing_tools(Tier::Commit, &scope, |_| false).is_empty());
}

#[test]
fn the_thin_clients_share_one_task() {
    let editors = BTreeSet::from([Editor::Helix, Editor::Neovim, Editor::Zed]);
    assert_eq!(
        editor_tasks(&editors).into_iter().collect::<Vec<_>>(),
        ["ci:clients", "ci:zed"]
    );
}

#[test]
fn the_suite_step_runs_each_test_of_the_suite_but_the_gold_runners() {
    let mut suite = package(TESTSUITE, &[]);
    suite.test_targets = [
        "counts",
        "diagnostics",
        "layers",
        "library_call_fixes",
        "meta",
    ]
    .map(str::to_owned)
    .into();
    let graph = WorkspaceGraph::new(vec![suite]);
    let args = testsuite_args(&graph, "2").unwrap();
    assert_eq!(args[..3], ["test", "-p", TESTSUITE]);
    let tests: Vec<_> = args
        .windows(2)
        .filter(|pair| pair[0] == "--test")
        .map(|pair| pair[1].as_str())
        .collect();
    assert_eq!(tests, ["counts", "library_call_fixes", "meta"]);
    assert!(
        testsuite_args(&WorkspaceGraph::new(vec![package(TESTSUITE, &[])]), "2")
            .unwrap_err()
            .to_string()
            .contains("no meta test targets")
    );
}

/// Cargo refuses `--lib` for a package without a library, such as this one.
#[test]
fn a_run_without_nextest_asks_for_no_library() {
    let scope = ChangeScope::classify(&sample_graph(), vec![], true);
    let args = cargo_test_args(&scope, &BTreeSet::from(["vlie-xtask".to_owned()]), "2");
    assert_eq!(
        args,
        [
            "test",
            "--tests",
            "-p",
            "vlie-xtask",
            "--",
            "--test-threads",
            "2"
        ]
    );
}
