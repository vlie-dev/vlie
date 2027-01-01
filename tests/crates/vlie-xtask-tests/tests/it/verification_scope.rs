// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Command;

use clap::Parser;
use vlie_xtask_verify::verify::graph::WorkspaceGraph;
use vlie_xtask_verify::verify::scope::{ChangeScope, Editor};
use vlie_xtask_verify::verify::{self, VerifyArgs};

fn fixture() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let members = [
        ("crates/base/vlie-core", "vlie-core", &[][..]),
        (
            "crates/base/vlie-diagnostics",
            "vlie-diagnostics",
            &["vlie-core"][..],
        ),
        (
            "crates/ext/vlie-extension-abi",
            "vlie-extension-abi",
            &["vlie-core"][..],
        ),
        (
            "crates/ext/vlie-extension-wasm",
            "vlie-extension-wasm",
            &["vlie-extension-abi"][..],
        ),
        (
            "crates/syntax/vlie-parse-queries",
            "vlie-parse-queries",
            &["vlie-diagnostics"][..],
        ),
        (
            "crates/frontend/vlie-declaration-index",
            "vlie-declaration-index",
            &["vlie-parse-queries"][..],
        ),
        (
            "crates/app/vlie-lsp",
            "vlie-lsp",
            &["vlie-declaration-index"][..],
        ),
        (
            "crates/workspace/vlie-sync-dispatch",
            "vlie-sync-dispatch",
            &["vlie-parse-queries"][..],
        ),
        ("crates/ext/vlie-script", "vlie-script", &[][..]),
        ("crates/tools/vlie-xtask", "vlie-xtask", &[][..]),
    ];
    let names = members
        .iter()
        .map(|(dir, _, _)| format!("{dir:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    fs::write(
        root.path().join("Cargo.toml"),
        format!("[package]\nname = \"vlie\"\n[workspace]\nmembers = [{names}]\n"),
    )
    .unwrap();
    for (dir, name, deps) in members {
        let folder = root.path().join(dir);
        fs::create_dir_all(&folder).unwrap();
        let mut manifest = format!("[package]\nname = {name:?}\n[dependencies]\n");
        for dep in deps {
            manifest.push_str(&format!("{dep} = \"1\"\n"));
        }
        fs::write(folder.join("Cargo.toml"), manifest).unwrap();
    }
    root
}

fn classify(paths: &[&str]) -> ChangeScope {
    let fixture = fixture();
    let graph = WorkspaceGraph::load(fixture.path()).unwrap();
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

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

/// The public planner must preserve the crate selection and all three
/// gold/record checks for an edit to Java identifier classification.
#[test]
fn maps_java_ident_edit_to_diagnostics_layers_meta_and_dependents() {
    const CHILD: &str = "VLIE_SCOPE_TEST_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let args =
            Verification::parse_from(["verify", "--base", "HEAD", "--dry-run", "--jobs", "1"]);
        verify::run(&args.args).unwrap();
        return;
    }
    let fixture = fixture();
    let root = fixture.path();
    let graph = WorkspaceGraph::load(root).unwrap();
    let path = "crates/base/vlie-core/src/java_ident.rs";
    let scope = ChangeScope::classify(&graph, vec![path.to_owned()], true);
    assert_eq!(
        scope.changed_crates(&graph),
        BTreeSet::from(["vlie-core".to_owned()])
    );
    git(root, &["init", "-q"]);
    git(root, &["add", "."]);
    git(
        root,
        &[
            "-c",
            "user.name=Scope test",
            "-c",
            "user.email=scope@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "fixture",
        ],
    );
    fs::create_dir_all(root.join("crates/base/vlie-core/src")).unwrap();
    fs::write(root.join(path), "pub fn changed() {}\n").unwrap();
    // Run in a child test process, so the real public planner sees the
    // scratch Git workspace without changing the other tests' directory.
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "verification_scope::maps_java_ident_edit_to_diagnostics_layers_meta_and_dependents",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .current_dir(root)
        .output()
        .unwrap();
    let plan = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{plan}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let crates = plan
        .lines()
        .find(|line| line.contains("[dry-run] crate tests"))
        .expect("crate test command");
    for name in [
        "vlie-diagnostics",
        "vlie-extension-abi",
        "vlie-extension-wasm",
    ] {
        assert!(crates.contains(&format!("-p {name}")), "{crates}");
    }
    assert!(
        plan.contains("[dry-run] diagnostics gold (all, edits=sample)"),
        "{plan}"
    );
    assert!(
        plan.contains("[dry-run] testsuite meta (record and execution counters)"),
        "{plan}"
    );
    assert!(
        plan.contains("[dry-run] layer gold trees (layers)"),
        "{plan}"
    );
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
