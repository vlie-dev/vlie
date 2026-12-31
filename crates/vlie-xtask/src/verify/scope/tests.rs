// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::super::graph::tests::sample_graph;
use super::*;

#[test]
fn maps_parser_edit_to_syntax_themes_without_full_diagnostics() {
    let graph = sample_graph();
    let scope = ChangeScope::classify(
        &graph,
        vec!["crates/vlie-parser/src/java/expr.rs".to_owned()],
        true,
    );
    assert_eq!(
        scope.changed_crates,
        BTreeSet::from(["vlie-parser".to_owned()])
    );
    assert!(!scope.run_all_diagnostics);
    assert!(scope.gold_filters.contains("01-syntax"));
    assert!(scope.run_layers);
    assert!(scope.run_meta_testsuite);
    assert!(!scope.run_codegen);
}

#[test]
fn maps_fixture_edit_to_its_theme_only() {
    let graph = sample_graph();
    let scope = ChangeScope::classify(
        &graph,
        vec!["tests/diagnostics/java/08-type-compatibility/Box.java".to_owned()],
        true,
    );
    assert!(scope.changed_crates.is_empty());
    assert!(!scope.run_all_diagnostics);
    assert_eq!(
        scope.gold_filters,
        BTreeSet::from(["tests/diagnostics/java/08-type-compatibility/".to_owned()])
    );
    assert!(scope.run_meta_testsuite);
}

#[test]
fn diagnostic_runs_use_one_filter_and_cover_overlapping_paths_once() {
    let scope = ChangeScope::classify(
        &sample_graph(),
        vec![
            "crates/vlie-parser/src/lexer/kotlin/mod.rs".to_owned(),
            "tests/diagnostics/kotlin/00-lexical/UnexpectedChar.kt".to_owned(),
        ],
        true,
    );
    let expected = [
        Some("00-lexical"),
        Some("01-syntax"),
        Some("02-modifiers"),
        Some("27-version-gates"),
        Some("28-documentation"),
        Some("tests/pipeline/"),
    ];
    assert_eq!(scope.diagnostic_runs(Tier::Fast), expected);
    assert_eq!(scope.diagnostic_runs(Tier::Commit), expected);
    assert_eq!(scope.diagnostic_runs(Tier::Push), [None]);
}

#[test]
fn maps_xtask_edit_without_running_diagnostics() {
    let graph = sample_graph();
    let scope = ChangeScope::classify(
        &graph,
        vec!["crates/vlie-xtask/src/verify.rs".to_owned()],
        true,
    );
    assert_eq!(
        scope.changed_crates,
        BTreeSet::from(["vlie-xtask".to_owned()])
    );
    assert!(!scope.run_all_diagnostics);
    assert!(scope.gold_filters.is_empty());
    assert!(!scope.run_layers);
    assert!(!scope.run_meta_testsuite);
}

#[test]
fn maps_skill_and_fixture_edits_to_vlie_tests() {
    let graph = sample_graph();
    for path in [
        "skills/vlie-cli/SKILL.md",
        "skills/vlie-cli/references/check.md",
        "tests/fixtures/skills/valid/example/SKILL.md",
        "src/main.rs",
    ] {
        let scope = ChangeScope::classify(&graph, vec![path.to_owned()], true);
        let mut packages = BTreeSet::from(["vlie".to_owned()]);
        if path.starts_with("skills/") {
            packages.insert("vlie-script".to_owned());
        }
        assert_eq!(scope.changed_crates, packages, "{path}");
        assert_eq!(scope.affected_crates, packages, "{path}");
        assert!(!scope.run_all_crates);
        assert!(scope.diagnostic_runs(Tier::Commit).is_empty());
    }
}

#[test]
fn maps_a_wit_edit_to_the_extension_data_model_and_runtime() {
    let graph = sample_graph();
    let scope = ChangeScope::classify(&graph, vec!["wit/vlie-ext.wit".to_owned()], true);
    assert_eq!(
        scope.changed_crates,
        BTreeSet::from(["vlie-ext-abi".to_owned(), "vlie-wasm".to_owned()])
    );
}

#[test]
fn maps_grouped_requirements_edit_to_meta_testsuite() {
    let graph = sample_graph();
    let scope = ChangeScope::classify(
        &graph,
        vec!["project/requirements/core.md".to_owned()],
        true,
    );
    assert!(scope.run_meta_testsuite);
    assert!(!scope.run_all_diagnostics);
    assert!(!scope.run_deny);
}

#[test]
fn a_lock_file_edit_tests_everything_except_in_the_fast_tier() {
    let graph = sample_graph();
    let files = || {
        ["Cargo.lock", "crates/vlie-lsp/Cargo.toml"]
            .map(str::to_owned)
            .to_vec()
    };
    // The fast tier doesn't widen what is classified.
    let fast = ChangeScope::classify(&graph, files(), true);
    assert_eq!(fast.changed_crates, BTreeSet::from(["vlie-lsp".to_owned()]));
    assert!(!fast.run_all_crates);
    assert!(!fast.run_all_diagnostics);
    assert!(!fast.run_layers);

    let mut scope = ChangeScope::classify(&graph, files(), true);
    scope.widen_for_dependencies(&graph);
    assert!(scope.run_all_crates);
    assert!(scope.run_all_diagnostics);
    assert!(scope.run_layers);
    assert_eq!(scope.affected_crates, graph.all_packages);

    let mut other = ChangeScope::classify(&graph, vec!["src/main.rs".to_owned()], true);
    other.widen_for_dependencies(&graph);
    assert!(!other.run_all_crates);
}

#[test]
fn the_client_and_the_engine_are_tested_together() {
    let set = |names: &[&str]| {
        names
            .iter()
            .map(|n| (*n).to_owned())
            .collect::<BTreeSet<_>>()
    };
    let pair = set(&["vlie", "vlied"]);
    assert_eq!(with_client_and_engine(&set(&["vlie"])), pair);
    assert_eq!(with_client_and_engine(&set(&["vlied"])), pair);
    assert_eq!(
        with_client_and_engine(&set(&["vlie-oracle"])),
        set(&["vlie", "vlied", "vlie-oracle"])
    );
    assert_eq!(
        with_client_and_engine(&set(&["vlie-common"])),
        set(&["vlie-common"])
    );
}

fn classify(paths: &[&str]) -> ChangeScope {
    let files = paths.iter().map(|path| (*path).to_owned()).collect();
    ChangeScope::classify(&sample_graph(), files, true)
}

fn editors(path: &str) -> Vec<&'static str> {
    let scope = classify(&[path]);
    scope.editors.iter().map(|editor| editor.name()).collect()
}

#[test]
fn an_editor_is_checked_for_its_own_files_alone() {
    for editor in Editor::ALL {
        let name = editor.name();
        assert_eq!(editors(&format!("editors/{name}/file")), [name]);
        assert_eq!(
            editors(&format!(".github/workflows/editor-{name}.yml")),
            [name]
        );
    }
    assert_eq!(
        editors("project/specs/SPC-0886-vim-integration.md"),
        ["vim"]
    );
    assert_eq!(editors("project/specs/SPC-0888-zed-extension.md"), ["zed"]);
    assert_eq!(editors("crates/vlie-xtask/src/check_zed.rs"), ["zed"]);
}

#[test]
fn what_every_client_shares_checks_every_client() {
    for path in [
        "crates/vlie-lsp/src/server.rs",
        "crates/vlie-xtask/src/editor_test/mod.rs",
        "editors/testing/project.json",
        "project/specs/SPC-0880-editor-integrations.md",
        ".github/workflows/editors.yml",
        ".github/workflows/binaries.yml",
        ".github/actions/setup-editor/action.yml",
        "mise.toml",
    ] {
        assert_eq!(editors(path).len(), Editor::ALL.len(), "{path}");
    }
    assert!(editors("crates/vlie-parser/src/lib.rs").is_empty());
}

#[test]
fn a_grammar_is_checked_with_the_clients_that_use_it() {
    let highlighted = ["vscode", "neovim", "emacs", "helix", "sublime"];
    assert_eq!(editors("grammars/java.tmLanguage.json"), highlighted);
    assert_eq!(editors("grammars/tree-sitter/pins.toml").len(), 6);
    assert!(classify(&["grammars/java.tmLanguage.json"]).run_grammars);
    assert!(!classify(&["editors/vscode/package.json"]).run_grammars);
}

#[test]
fn a_release_workflow_checks_the_packages_it_publishes() {
    for name in ["release", "release-prepare", "release-package"] {
        assert_eq!(
            editors(&format!(".github/workflows/{name}.yml")),
            ["vscode", "vim", "zed"]
        );
    }
}

/// The Marketplace shows the extension's README and its changelog.
#[test]
fn only_the_extension_ships_its_markdown() {
    assert_eq!(editors("editors/vscode/CHANGELOG.md"), ["vscode"]);
    assert_eq!(editors("editors/vscode/README.md"), ["vscode"]);
    assert!(editors("editors/neovim/README.md").is_empty());
    assert!(classify(&["editors/neovim/README.md"]).run_guide);
}

#[test]
fn maps_dependency_edits_to_the_dependency_policy() {
    for path in [
        "Cargo.toml",
        "Cargo.lock",
        "deny.toml",
        "about.toml",
        "crates/vlie-parser/Cargo.toml",
        "editors/zed/Cargo.lock",
        "fuzz/Cargo.lock",
        "grammars/package-lock.json",
        "tools/server-notices.hbs",
        "grammars/third-party/x/LICENSE",
    ] {
        assert!(classify(&[path]).run_deny, "{path}");
    }
    assert!(!classify(&["crates/vlie-parser/src/lib.rs"]).run_deny);
}

#[test]
fn a_tool_or_a_workflow_runs_the_xtask_tests() {
    for path in [
        ".github/workflows/fuzz.yml",
        ".github/workflows/guide.yml",
        ".github/workflows/release.yml",
        ".github/actions/upload-files/upload.mjs",
        ".github/dependabot.yml",
        "fuzz/Cargo.toml",
        "tools/check-linux-package.sh",
        "tools/verify-windows-release.ps1",
        "install.sh",
        "mise.toml",
        "editors/helix/mise.lock",
        "tests/toolchains/gold/mise.toml",
    ] {
        let scope = classify(&[path]);
        assert!(scope.run_tooling, "{path}");
        let expected = BTreeSet::from(["vlie-xtask".to_owned()]);
        assert_eq!(scope.changed_crates, expected, "{path}");
        assert_eq!(scope.affected_crates, expected, "{path}");
    }
    for path in ["guide/src/SUMMARY.md", "crates/vlie-lsp/src/server.rs"] {
        assert!(!classify(&[path]).run_tooling, "{path}");
    }
}

#[test]
fn only_the_workspace_and_its_workflows_run_the_rust_checks() {
    for path in [
        "crates/vlie-parser/src/lib.rs",
        "project/requirements/core.md",
        "tests/diagnostics/java/01-syntax/A.java",
        "Cargo.lock",
        ".github/workflows/ci.yml",
        ".github/workflows/nightly.yml",
        ".github/actions/setup-mise/action.yml",
    ] {
        assert!(classify(&[path]).run_rust, "{path}");
    }
    for path in [
        "README.md",
        "WORKFLOW.md",
        "tools/install-bolt.sh",
        "guide/src/SUMMARY.md",
        "editors/zed/src/lib.rs",
        "grammars/java.tmLanguage.json",
        ".github/workflows/release.yml",
        ".github/ISSUE_TEMPLATE/bug.yml",
    ] {
        assert!(!classify(&[path]).run_rust, "{path}");
    }
    assert!(classify(&["README.md", "src/main.rs"]).run_rust);
    assert!(!classify(&[]).run_rust);
}

#[test]
fn maps_guide_and_fuzz_inputs() {
    for path in [
        "guide/book.toml",
        "SECURITY.md",
        "editors/vim/README.md",
        "tests/toolchains/sync/mise.toml",
    ] {
        assert!(classify(&[path]).run_guide, "{path}");
    }
    assert!(!classify(&["README.md"]).run_guide);
    for path in ["extensions/lombok/extension.toml", "fuzz/Cargo.toml"] {
        assert!(classify(&[path]).run_fuzz, "{path}");
    }
    assert!(!classify(&["crates/vlie-parser/src/lib.rs"]).run_fuzz);
}

#[test]
fn a_pull_request_tests_direct_dependents_that_start_no_build_tool() {
    let graph = sample_graph();
    let crates = |path: &str| -> Vec<String> {
        let scope = ChangeScope::classify(&graph, vec![path.to_owned()], true);
        scope.pull_request_crates(&graph).into_iter().collect()
    };
    // `vlie-lsp` depends on it through `vlie-def`, and the tests of
    // `vlie-project` start Bazel.
    assert_eq!(
        crates("crates/vlie-parser/src/lib.rs"),
        ["vlie-def", "vlie-parser", TESTSUITE]
    );
    // A crate that changed itself is tested whatever it starts.
    assert_eq!(crates("crates/vlie-project/src/lib.rs"), ["vlie-project"]);
    assert_eq!(crates("crates/vlie-ext-abi/src/lib.rs").len(), 3);
    assert_eq!(crates("tools/install-bolt.sh"), ["vlie-xtask"]);
    assert_eq!(
        crates("rust-toolchain.toml").len(),
        graph.all_packages.len() + 2,
        "the engine and the suite join every package of the sample"
    );
}

#[test]
fn without_git_every_check_runs() {
    let scope = ChangeScope::classify(&sample_graph(), Vec::new(), false);
    assert!(scope.run_rust && scope.run_tooling && scope.run_fuzz && scope.run_deny);
    assert!(scope.run_grammars && scope.run_guide && scope.run_all_crates);
    assert_eq!(scope.editors.len(), Editor::ALL.len());
}
