// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::graph::tests::sample_graph;
use super::*;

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
