// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::graph::cases::{sample_graph, sample_graph_with_suite};
use clap::Parser;
use std::collections::BTreeSet;
use vlie_xtask_verify::verify::VerifyArgs;
use vlie_xtask_verify::verify::plan::{Environment, Plan, Step};
use vlie_xtask_verify::verify::scope::{ChangeScope, Editor};

fn classify(paths: &[&str]) -> ChangeScope {
    let graph = sample_graph();
    ChangeScope::classify(
        &graph,
        paths.iter().map(|path| (*path).to_owned()).collect(),
        true,
    )
}

fn editors(path: &str) -> Vec<&'static str> {
    classify(&[path])
        .editors
        .into_iter()
        .map(Editor::name)
        .collect()
}

#[derive(Parser)]
struct Verification {
    #[command(flatten)]
    args: VerifyArgs,
}

/// The public planner must preserve the crate selection and all three
/// gold/record checks for an edit to Java identifier classification.
#[test]
fn maps_java_ident_edit_to_diagnostics_layers_meta_and_dependents() {
    let graph = sample_graph_with_suite();
    let path = "crates/base/vlie-core/src/java_ident.rs";
    let scope = ChangeScope::classify(&graph, vec![path.to_owned()], true);
    assert_eq!(
        scope.changed_crates(&graph),
        BTreeSet::from(["vlie-core".to_owned()])
    );
    let parsed = Verification::parse_from(["verify", "--base", "HEAD", "--dry-run", "--jobs", "1"]);
    let plan = Plan::build(
        &parsed.args,
        &scope,
        &graph,
        &Environment {
            jobs: 1,
            commands_available: true,
            has_nextest: true,
            java_home: None,
            kotlin_stdlib: None,
            gold: None,
        },
    )
    .unwrap();
    let mut names = Vec::new();
    plan.execute(|step| {
        if let Step::Command { name, args, .. } = step {
            names.push(name.clone());
            if name == "crate tests (rdeps nextest)" {
                for name in [
                    "vlie-diagnostics",
                    "vlie-extension-abi",
                    "vlie-extension-wasm",
                ] {
                    assert!(
                        args.windows(2)
                            .any(|pair| pair[0] == "-p" && pair[1] == name)
                    );
                }
            }
        }
        Ok(true)
    })
    .unwrap();
    for name in [
        "crate tests (rdeps nextest)",
        "diagnostics gold (all, edits=sample)",
        "testsuite meta (record and execution counters)",
        "layer gold trees (layers)",
    ] {
        assert!(names.iter().any(|actual| actual == name), "{names:?}");
    }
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
    assert_eq!(
        editors("crates/tools/vlie-xtask-verify/src/check_zed.rs"),
        ["zed"]
    );
}

#[test]
fn what_every_client_shares_checks_every_client() {
    for path in [
        "crates/app/vlie-lsp/src/server.rs",
        "crates/tools/vlie-xtask-editor-checks/src/editor_test/mod.rs",
        "editors/testing/project.json",
        "project/specs/SPC-0880-editor-integrations.md",
        ".github/workflows/editors.yml",
        ".github/workflows/binaries.yml",
        ".github/actions/setup-editor/action.yml",
        "mise.toml",
    ] {
        assert_eq!(editors(path).len(), Editor::ALL.len(), "{path}");
    }
    assert!(editors("crates/syntax/vlie-parse-queries/src/lib.rs").is_empty());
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
        "crates/syntax/vlie-parse-queries/Cargo.toml",
        "editors/zed/Cargo.lock",
        "fuzz/Cargo.lock",
        "grammars/package-lock.json",
        "tools/server-notices.hbs",
        "grammars/third-party/x/LICENSE",
    ] {
        assert!(classify(&[path]).run_deny, "{path}");
    }
    assert!(!classify(&["crates/syntax/vlie-parse-queries/src/lib.rs"]).run_deny);
}

#[test]
fn only_the_workspace_and_its_workflows_run_the_rust_checks() {
    for path in [
        "crates/syntax/vlie-parse-queries/src/lib.rs",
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
fn maps_guide_inputs() {
    for path in [
        "guide/book.toml",
        "SECURITY.md",
        "editors/vim/README.md",
        "tests/toolchains/sync/mise.toml",
    ] {
        assert!(classify(&[path]).run_guide, "{path}");
    }
    assert!(!classify(&["README.md"]).run_guide);
}
