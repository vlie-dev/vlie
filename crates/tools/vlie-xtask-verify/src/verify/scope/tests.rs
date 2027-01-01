// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use anyhow::Context as _;

use super::super::graph::tests::{package, sample_graph};
use super::*;
use vlie_xtask_core::workspace::workspace_root;

#[test]
fn maps_parser_edit_to_syntax_themes_without_full_diagnostics() {
    let graph = sample_graph();
    let scope = ChangeScope::classify(
        &graph,
        vec!["crates/syntax/vlie-parse-queries/src/java/expr.rs".to_owned()],
        true,
    );
    assert_eq!(
        scope.changed_crates,
        BTreeSet::from(["vlie-parse-queries".to_owned()])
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
            "crates/syntax/vlie-parse-queries/src/lexer/kotlin/mod.rs".to_owned(),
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
        vec!["crates/tools/vlie-xtask/src/verify.rs".to_owned()],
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
        BTreeSet::from(["vlie-extension-abi".to_owned(), "vlie-extension-wasm".to_owned()])
    );
}

#[test]
fn maps_core_edit_to_diagnostics_layers_meta_and_dependents() {
    let graph = sample_graph();
    let scope = ChangeScope::classify(
        &graph,
        vec!["crates/base/vlie-core/src/lib.rs".to_owned()],
        true,
    );
    assert_eq!(
        scope.changed_crates,
        BTreeSet::from(["vlie-core".to_owned()])
    );
    assert!(scope.affected_crates.contains("vlie-diagnostics"));
    assert!(scope.affected_crates.contains("vlie-extension-abi"));
    assert!(scope.affected_crates.contains("vlie-extension-wasm"));
    assert!(scope.run_all_diagnostics);
    assert!(scope.run_meta_testsuite);
    assert!(scope.run_layers);
}

#[test]
fn maps_java_ident_edit_to_diagnostics_layers_meta_and_dependents() {
    let graph = sample_graph();
    let scope = ChangeScope::classify(
        &graph,
        vec!["crates/base/vlie-core/src/java_ident.rs".to_owned()],
        true,
    );
    assert_eq!(
        scope.changed_crates,
        BTreeSet::from(["vlie-core".to_owned()])
    );
    assert!(scope.affected_crates.contains("vlie-diagnostics"));
    assert!(scope.affected_crates.contains("vlie-extension-abi"));
    assert!(scope.affected_crates.contains("vlie-extension-wasm"));
    assert!(scope.run_all_diagnostics);
    assert!(scope.run_meta_testsuite);
    assert!(scope.run_layers);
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
        ["Cargo.lock", "crates/app/vlie-lsp/Cargo.toml"]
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
    scope.widen(&graph);
    assert!(scope.run_all_crates);
    assert!(scope.run_all_diagnostics);
    assert!(scope.run_layers);
    assert_eq!(scope.affected_crates, graph.all_packages);

    let mut other = ChangeScope::classify(&graph, vec!["src/main.rs".to_owned()], true);
    other.widen(&graph);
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
        with_client_and_engine(&set(&["vlie-core"])),
        set(&["vlie-core"])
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
    assert_eq!(
        editors("crates/tools/vlie-xtask-verify/src/check_zed.rs"),
        ["zed"]
    );
}

#[test]
fn what_every_client_shares_checks_every_client() {
    for path in [
        "crates/app/vlie-lsp/src/server.rs",
        "crates/tools/vlie-xtask-release/src/editor_test/mod.rs",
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
        "editors/emacs/mise.lock",
        "tests/toolchains/gold/mise.toml",
    ] {
        let scope = classify(&[path]);
        assert!(scope.run_tooling, "{path}");
        let expected = BTreeSet::from(["vlie-xtask".to_owned()]);
        assert_eq!(scope.changed_crates, expected, "{path}");
        assert_eq!(scope.affected_crates, expected, "{path}");
    }
    for path in ["guide/src/index.md", "crates/app/vlie-lsp/src/server.rs"] {
        assert!(!classify(&[path]).run_tooling, "{path}");
    }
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

#[test]
fn a_pull_request_tests_direct_dependents_that_start_no_build_tool() {
    let graph = sample_graph();
    let crates = |path: &str| -> Vec<String> {
        let scope = ChangeScope::classify(&graph, vec![path.to_owned()], true);
        scope.pull_request_crates(&graph).into_iter().collect()
    };
    // `vlie-lsp` depends on it through `vlie-def`, and the tests of
    // `vlie-sync-dispatch` start Bazel.
    assert_eq!(
        crates("crates/syntax/vlie-parse-queries/src/lib.rs"),
        ["vlie-declaration-index", "vlie-parse-queries", TESTSUITE]
    );
    // A crate that changed itself is tested whatever it starts.
    assert_eq!(
        crates("crates/workspace/vlie-sync-dispatch/src/lib.rs"),
        ["vlie-sync-dispatch"]
    );
    assert_eq!(crates("crates/ext/vlie-extension-abi/src/lib.rs").len(), 3);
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
    assert!(scope.run_rust && scope.run_tooling && scope.run_deny);
    assert!(scope.run_grammars && scope.run_guide && scope.run_all_crates);
    assert_eq!(scope.editors.len(), Editor::ALL.len());
}

/// Files that the Rust sources name and no test reads from the checkout: a
/// test writes one of its own under the name, or only compares the path.
const NAMED_NOT_READ: [&str; 5] = [
    "CHANGELOG.md",
    "README.md",
    "editors/sublime/plugin.py",
    "editors/sublime/test/test_client.py",
    "grammars/NOTICE",
];

/// The files of the repository that a string literal in its Rust sources
/// names, among those that are no part of the workspace. The sources that sort
/// paths are left out: they name what they don't read.
fn named_by_rust_sources(root: &Path) -> Result<BTreeSet<String>> {
    let pattern = r#""(?:\.\./)*((?:editors|guide|grammars|\.github)/[^"\s\\{}]+|[A-Z_]+\.md)""#;
    let literal = regex::Regex::new(pattern)?;
    let mut pending: Vec<PathBuf> = ["build.rs", "crates", "src", "tests/crates"]
        .iter()
        .map(|start| root.join(start))
        .collect();
    let sorting = [
        "crates/tools/vlie-xtask-verify/src/verify",
        "crates/tools/vlie-xtask/src/ci/select.rs",
        "crates/tools/vlie-xtask-verify/src/contribution",
    ]
    .map(|path| root.join(path));
    let mut named = BTreeSet::new();
    while let Some(path) = pending.pop() {
        if sorting.contains(&path) {
            continue;
        }
        if path.is_dir() {
            for entry in std::fs::read_dir(&path)? {
                pending.push(entry?.path());
            }
        } else if path.extension().is_some_and(|kind| kind == "rs") {
            let source = std::fs::read_to_string(&path)?;
            for found in literal.captures_iter(&source) {
                if root.join(&found[1]).is_file() {
                    named.insert(found[1].to_owned());
                }
            }
        }
    }
    Ok(named)
}

/// A change of only these paths runs no Rust check, in the merge queue either,
/// so [`test_readers`] has to name the tests that read one.
#[test]
fn a_change_to_a_file_the_rust_tests_read_runs_them() -> Result<()> {
    let root = workspace_root()?;
    let mut files = named_by_rust_sources(&root)?;
    for file in NAMED_NOT_READ {
        assert!(files.remove(file), "no Rust source names {file}");
        assert!(!classify(&[file]).run_tooling, "{file}");
    }

    // Paths that the tests put together: the legend test's below `editors/`,
    // and those that the guide and Zed checks build from a directory's name.
    let legend = root.join("tests/crates/vlie-service-tests/tests/it/editor_legend.rs");
    let legend = std::fs::read_to_string(legend)?;
    let client_file = regex::Regex::new(r#"(?:read|json)\("([^"]+)"\)|format!\("(zed/[^"]+)"\)"#)?;
    for found in client_file.captures_iter(&legend) {
        let file = found.get(1).or_else(|| found.get(2)).context("a path")?;
        for language in ["java", "kotlin"] {
            let file = file.as_str().replace("{language}", language);
            let file = format!("editors/{file}");
            assert!(test_readers(&file).contains(&"vlie-service"), "{file}");
            files.insert(file);
        }
    }
    for entry in std::fs::read_dir(root.join("editors"))? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            let client = entry.file_name().to_string_lossy().into_owned();
            files.insert(format!("editors/{client}/README.md"));
            files.insert(format!("guide/src/editors/{client}.md"));
        }
    }
    for entry in std::fs::read_dir(root.join("editors/zed/languages"))? {
        let language = entry?.file_name().to_string_lossy().into_owned();
        files.insert(format!("editors/zed/languages/{language}/tasks.json"));
    }
    assert!(files.len() > 40, "{files:?}");

    let skipped: Vec<_> = files
        .iter()
        .filter(|file| !classify(&[file]).run_tooling)
        .collect();
    assert!(skipped.is_empty(), "{skipped:#?}");
    for file in &files {
        assert!(root.join(file).is_file(), "{file}");
    }
    for unread in ["guide/src/index.md", "editors/vscode/src/extension.ts"] {
        assert!(root.join(unread).is_file(), "{unread}");
        assert!(!classify(&[unread]).run_tooling, "{unread}");
    }
    Ok(())
}

/// A repository whose crates read files that Cargo doesn't know of.
fn reading_repository() -> (tempfile::TempDir, WorkspaceGraph) {
    let root = tempfile::tempdir().expect("a scratch directory");
    for (path, text) in [
        (
            "crates/ext/vlie-extension-starlark/src/lib.rs",
            r#"const A: &str = include_str!("../../../../extensions/lombok/lombok.star");"#,
        ),
        (
            "crates/syntax/vlie-formatter/tests/it/formatting.rs",
            r#"const A: &str = include_str!("../../../../../tests/crates/vlie-service-tests/tests/sweep/Shapes.java");"#,
        ),
        (
            "crates/app/vlie-lsp/src/library.rs",
            r#"fn a() { env!("CARGO_MANIFEST_DIR").join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures") }"#,
        ),
        (
            "crates/base/vlie-config/src/lib.rs",
            r#"fn a(name: &str) { root.join(format!("samples/acceptance/{name}.java")) }"#,
        ),
        (
            "crates/workspace/vlie-workspace/src/lib.rs",
            r#"fn a() { (concat!(env!("DIR"), "/../../../wit/a.wit"), "README.md") }"#,
        ),
        (
            "crates/tools/vlie-xtask/tests/it/notices.rs",
            r#"fn a() { (root.join("about.toml"), root.join("assets").join("logo.svg")) }"#,
        ),
        (
            "tests/it/cli.rs",
            r#"const A: &str = include_str!("../fixtures/p/Use.kt");"#,
        ),
    ] {
        let path = root.path().join(path);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
        std::fs::write(path, text).expect("a source file");
    }
    let graph = WorkspaceGraph::new(vec![
        package("vlie", &[]),
        package("vlie-config", &[]),
        package("vlie-formatter", &["vlie-config"]),
        package("vlie-lsp", &["vlie-extension-starlark"]),
        package("vlie-service", &["vlie-lsp"]),
        package("vlie-extension-starlark", &[]),
        package("vlie-library-index", &[]),
        package("vlie-workspace", &[]),
        package("vlie-xtask", &[]),
    ]);
    let graph = graph.with_inputs(root.path()).expect("the sources");
    (root, graph)
}

/// The crates whose tests a change to `path` alone runs.
fn tested(graph: &WorkspaceGraph, tier: Tier, path: &str) -> Vec<String> {
    let mut scope = ChangeScope::classify(graph, vec![path.to_owned()], true);
    if tier != Tier::Fast {
        scope.widen(graph);
    }
    scope.test_crates(tier).into_iter().collect()
}

/// A crate's own tests, not only its dependents, read another crate's files
/// and files no crate owns.
#[test]
fn a_change_tests_the_crates_whose_sources_name_the_file() {
    let (_root, graph) = reading_repository();
    for (path, fast, commit) in [
        (
            "extensions/lombok/lombok.star",
            vec!["vlie-extension-starlark"],
            vec!["vlie-extension-starlark", "vlie-lsp", "vlie-service"],
        ),
        (
            "tests/crates/vlie-service-tests/tests/sweep/Shapes.java",
            vec!["vlie-formatter"],
            vec!["vlie-formatter"],
        ),
        // A directory is named: the commit tier runs its readers too. Test
        // data goes into no build, so what depends on them stays the same.
        (
            "tests/crates/vlie-binary-library-tests/tests/fixtures/iface/I.class",
            vec![],
            vec!["vlie-lsp"],
        ),
        // What goes into a build changes the crates that depend on it.
        (
            "samples/acceptance/Main.java",
            vec![],
            vec!["vlie-config", "vlie-formatter"],
        ),
        ("wit/a.wit", vec!["vlie-workspace"], vec!["vlie-workspace"]),
        // Only a check of the repository means its root by a bare name.
        ("about.toml", vec![], vec!["vlie-xtask"]),
        ("assets/icons/a.svg", vec![], vec!["vlie-xtask"]),
        ("README.md", vec![], vec![]),
    ] {
        assert_eq!(tested(&graph, Tier::Fast, path), fast, "{path}");
        assert_eq!(tested(&graph, Tier::Commit, path), commit, "{path}");
    }
}

/// A crate that renders golds can change any of them when a file it is built
/// from does, and none when test data of another crate does.
#[test]
fn a_directory_a_gold_crate_is_built_from_runs_every_gold() {
    let (_root, mut graph) = reading_repository();
    graph.gold_crates = ["vlie-config", "vlie-lsp"].map(str::to_owned).into();
    for (path, golds) in [
        ("samples/acceptance/Main.java", true),
        (
            "tests/crates/vlie-binary-library-tests/tests/fixtures/iface/I.class",
            false,
        ),
        ("assets/icons/a.svg", false),
    ] {
        let mut scope = ChangeScope::classify(&graph, vec![path.to_owned()], true);
        scope.changed_crates.clear();
        scope.run_all_diagnostics = false;
        scope.run_layers = false;
        scope.widen(&graph);
        assert_eq!(scope.run_all_diagnostics, golds, "{path}");
        assert_eq!(scope.run_layers, golds, "{path}");
    }
}

/// Files of this repository that only tests of another crate read.
#[test]
fn the_readers_of_the_checkouts_own_files_are_tested() -> Result<()> {
    let root = workspace_root()?;
    let graph = WorkspaceGraph::load(&root)?.with_inputs(&root)?;
    for (path, reader) in [
        ("build.rs", "vlie"),
        ("extensions/lombok/lombok.star", "vlie-extension-starlark"),
        ("install.sh", "vlie-xtask"),
        (
            "tests/layers/types/kotlin/ImplicitPropertyTypes.kt",
            "vlie-service-tests",
        ),
        ("tools/vlie-capture/VlieCapture.java", "vlie-sync-dispatch"),
        ("editors/emacs/vlie.el", "vlie-service"),
    ] {
        assert!(root.join(path).is_file(), "{path}");
        let tested = tested(&graph, Tier::Commit, path);
        assert!(
            tested.iter().any(|krate| krate == reader),
            "{path}: {tested:?}"
        );
    }
    assert!(graph.testsuite_tests.iter().any(|test| test == "meta"));
    Ok(())
}

#[test]
fn the_root_packages_files_test_it_and_the_engine() {
    let (_root, graph) = reading_repository();
    for path in [
        "build.rs",
        "src/cli.rs",
        "tests/it/cli.rs",
        "tests/fixtures/p/Use.kt",
    ] {
        assert_eq!(
            tested(&graph, Tier::Fast, path),
            ["vlie", "vlied"],
            "{path}"
        );
    }
}

/// The gold runners and the rest of the suite have steps of their own, so a
/// crate they link has to select those.
#[test]
fn the_commit_tier_runs_the_suite_over_every_crate_it_links() {
    // Only a test of `vlie-gold` uses `vlie-test-support`, and so no gold.
    let mut gold = package("vlie-gold", &["vlie-library-index"]);
    gold.dependencies.push("vlie-test-support".to_owned());
    let graph = WorkspaceGraph::new(vec![
        package("vlie-store", &[]),
        package("vlie-library-index", &["vlie-store"]),
        gold,
        package("vlie-service", &[]),
        package(TESTSUITE, &["vlie-gold", "vlie-service"]),
        package("vlie-ipc", &[]),
        package("vlie-test-support", &[]),
    ]);
    for (krate, path, suite, gold) in [
        (
            "vlie-store",
            "crates/base/vlie-store/src/lib.rs",
            true,
            true,
        ),
        (
            "vlie-library-index",
            "crates/frontend/vlie-library-index/src/lib.rs",
            true,
            true,
        ),
        (
            "vlie-service",
            "crates/ide/vlie-service/src/lib.rs",
            true,
            false,
        ),
        (
            "vlie-test-support",
            "tests/crates/vlie-test-support/src/lib.rs",
            true,
            false,
        ),
        ("vlie-ipc", "crates/base/vlie-ipc/src/lib.rs", false, false),
    ] {
        let mut scope = ChangeScope::classify(&graph, vec![path.to_owned()], true);
        scope.widen(&graph);
        assert_eq!(scope.run_meta_testsuite, suite, "{krate}");
        assert_eq!(scope.run_layers, gold, "{krate}");
        assert_eq!(scope.run_all_diagnostics, gold, "{krate}");
    }
}

#[test]
fn a_change_to_generated_code_checks_it() {
    for path in [
        "crates/syntax/vlie-syntax/src/grammar/java.ungram",
        // One that no target names yet.
        "crates/syntax/vlie-syntax/src/grammar/groovy.ungram",
        "crates/syntax/vlie-ast-kotlin/src/generated.rs",
        "tests/crates/vlie-parser-tests/tests/it/ast_accessors/java.rs",
        "crates/syntax/vlie-syntax-kind/src/syntax_kind/mod.rs",
        "crates/tools/vlie-xtask-verify/src/codegen/emit.rs",
    ] {
        assert!(classify(&[path]).run_codegen, "{path}");
    }
}
