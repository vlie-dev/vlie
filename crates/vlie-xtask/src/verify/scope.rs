// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which checks a set of changed paths needs.
//!
//! [`ChangeScope::classify`] is the only list of paths: `cargo xtask verify`
//! runs what it selects, `cargo xtask ci select` turns it into the jobs of a CI
//! run, and `cargo xtask test-jobs` into the test jobs.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::Result;

use super::TESTSUITE;
use super::changes::changed_files;
use super::graph::WorkspaceGraph;
use super::jobs::TestTool;

/// A tier of local verification.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Tier {
    Fast,
    Commit,
    Push,
}

impl Tier {
    pub(super) fn label(self) -> &'static str {
        match self {
            Tier::Fast => "fast (inner loop)",
            Tier::Commit => "commit",
            Tier::Push => "push (full local gate)",
        }
    }
}

/// An editor with an integration under `editors/`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Editor {
    Vscode,
    Neovim,
    Vim,
    Emacs,
    Helix,
    Sublime,
    Zed,
}

impl Editor {
    pub(crate) const ALL: [Self; 7] = [
        Self::Vscode,
        Self::Neovim,
        Self::Vim,
        Self::Emacs,
        Self::Helix,
        Self::Sublime,
        Self::Zed,
    ];

    /// The name of its folder and of its workflow, `editor-<name>.yml`.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Vscode => "vscode",
            Self::Neovim => "neovim",
            Self::Vim => "vim",
            Self::Emacs => "emacs",
            Self::Helix => "helix",
            Self::Sublime => "sublime",
            Self::Zed => "zed",
        }
    }

    /// Whether a change to `path` can change the result of its checks.
    fn reads(self, path: &str) -> bool {
        // Every client speaks to the server, and shares the setup of its jobs.
        if path.starts_with("crates/vlie-lsp/")
            || path.starts_with("crates/vlie-xtask/src/editor_test/")
            || matches!(
                path,
                "mise.toml"
                    | "mise.lock"
                    | "project/specs/SPC-0880-editor-integrations.md"
                    | ".github/workflows/ci.yml"
                    | ".github/workflows/binaries.yml"
                    | ".github/workflows/editors.yml"
            )
            || path.starts_with(".github/actions/setup-")
        {
            return true;
        }
        if let Some(rest) = path.strip_prefix("editors/") {
            let folder = rest.split('/').next().unwrap_or(rest);
            if let Some(editor) = Self::ALL.iter().find(|editor| editor.name() == folder) {
                // The extension ships its README and its changelog. The other
                // clients' Markdown is for readers of the repository.
                return *editor == self && (self == Self::Vscode || !is_markdown(path));
            }
            // What no editor owns may be shared by all.
            return !is_markdown(path);
        }
        if path
            .strip_prefix(".github/workflows/editor-")
            .is_some_and(|rest| rest.strip_suffix(".yml") == Some(self.name()))
        {
            return true;
        }
        match self {
            // The highlighting grammars, and the release that packages it.
            Self::Vscode => path.starts_with("grammars/") || is_release_workflow(path),
            Self::Neovim | Self::Emacs | Self::Helix | Self::Sublime => {
                path.starts_with("grammars/")
            }
            Self::Vim => {
                is_release_workflow(path)
                    || path == "project/specs/SPC-0886-vim-integration.md"
            }
            Self::Zed => {
                path.starts_with("grammars/tree-sitter/")
                    || is_release_workflow(path)
                    || matches!(
                        path,
                        "Cargo.toml"
                            | "rust-toolchain.toml"
                            | "crates/vlie-xtask/src/check_zed.rs"
                            | "project/specs/SPC-0888-zed-extension.md"
                    )
            }
        }
    }
}

fn is_markdown(path: &str) -> bool {
    path.ends_with(".md")
}

/// A `v*` release, or a part of one.
fn is_release_workflow(path: &str) -> bool {
    path == ".github/workflows/release.yml" || path.starts_with(".github/workflows/release-")
}

/// Whether the tests of `vlie-xtask` read `path`: they hold the workflows, the
/// tool pins, the scripts, and the installers to their rules.
fn is_tooling(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    path.starts_with(".github/workflows/")
        || path.starts_with(".github/actions/")
        || path.starts_with("tests/toolchains/")
        || (path.starts_with("tools/") && !is_markdown(path))
        || matches!(
            path,
            ".github/dependabot.yml" | "install.sh" | "install.ps1" | "fuzz/Cargo.toml"
        )
        || matches!(name, "mise.toml" | "mise.lock" | "package.json" | "package-lock.json")
        // The workspace's own lock file is no rule of theirs.
        || (name == "Cargo.lock" && path != name)
}

/// Whether only the jobs of an editor, of the user guide, or of the policies
/// read `path`. The record under `project/` is not among them: the `meta` tests
/// parse it.
fn needs_no_rust(path: &str) -> bool {
    let root_page = path.strip_suffix(".md").is_some_and(|name| {
        !name.is_empty() && name.bytes().all(|b| b.is_ascii_uppercase() || b == b'_')
    });
    let script = path
        .strip_prefix("tools/")
        .is_some_and(|name| !name.contains('/') && (name.ends_with(".sh") || name.ends_with(".ps1")));
    root_page
        || script
        || ["editors/", "guide/", "grammars/", ".github/"]
            .iter()
            .any(|prefix| path.starts_with(prefix))
}

/// A workflow that builds, checks, or tests the Rust workspace, or an action
/// of one: a change to it is tried on the whole of it.
fn runs_rust_checks(path: &str) -> bool {
    path.starts_with(".github/actions/")
        || path
            .strip_prefix(".github/workflows/")
            .and_then(|name| name.strip_suffix(".yml"))
            .is_some_and(|name| {
                matches!(
                    name,
                    "ci" | "binaries" | "build-and-test" | "code-checks" | "fuzz" | "nightly"
                )
            })
}

/// Whether the dependency policy or the notices of a release read `path`.
fn affects_dependencies(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    matches!(
        name,
        "Cargo.toml" | "Cargo.lock" | "package.json" | "package-lock.json"
    ) || matches!(
        path,
        "deny.toml"
            | "about.toml"
            | "mise.toml"
            | "mise.lock"
            | "rust-toolchain.toml"
            | "tools/server-notices.hbs"
            | "crates/vlie-xtask/src/server_notices.rs"
            | "grammars/NOTICE"
            | ".github/workflows/ci.yml"
            | ".github/workflows/policies.yml"
    ) || [
        "crates/vlie-xtask/src/server_notices/",
        "tools/third-party/server-notices/",
        "grammars/third-party/",
    ]
    .iter()
    .any(|prefix| path.starts_with(prefix))
}

/// Whether the job of the user guide reads `path`. It checks the page of the
/// supported platforms against the files its values come from and that each
/// client has a page, and it runs those pages' setup from `editors/`.
fn affects_guide(path: &str) -> bool {
    path.starts_with("guide/")
        || path.starts_with("editors/")
        || path.starts_with(".github/actions/setup-")
        || matches!(
            path,
            "SECURITY.md"
                | "mise.toml"
                | "mise.lock"
                | ".github/workflows/ci.yml"
                | ".github/workflows/guide.yml"
                | ".github/workflows/release-build.yml"
                | ".github/workflows/binaries.yml"
                | "tests/toolchains/sync/mise.toml"
        )
}

/// Include the client and engine together when testing either or the
/// conformance oracle. Their integration tests invoke both binaries as
/// programs, a dependency the Cargo manifests do not express.
fn with_client_and_engine(crates: &BTreeSet<String>) -> BTreeSet<String> {
    let mut crates = crates.clone();
    if crates.contains("vlie") || crates.contains("vlied") || crates.contains("vlie-oracle") {
        crates.extend(["vlie".to_owned(), "vlied".to_owned()]);
    }
    crates
}

/// Summary of what files changed and which verification slices they trigger.
pub(crate) struct ChangeScope {
    pub(super) files: Vec<String>,
    /// Without it, nobody knows what changed, and every check runs.
    pub(crate) git_available: bool,
    pub(super) changed_crates: BTreeSet<String>,
    pub(super) affected_crates: BTreeSet<String>,
    /// The root manifest or the lock file changed.
    dependencies_changed: bool,
    pub(super) run_all_crates: bool,
    pub(super) run_all_diagnostics: bool,
    pub(super) gold_filters: BTreeSet<String>,
    pub(super) run_meta_testsuite: bool,
    pub(super) run_layers: bool,
    pub(super) run_codegen: bool,
    /// The Rust workspace, or a workflow that checks it, changed.
    pub(crate) run_rust: bool,
    /// Something that only the tests of `vlie-xtask` hold to its rules changed.
    pub(crate) run_tooling: bool,
    pub(crate) run_fuzz: bool,
    pub(crate) run_deny: bool,
    pub(crate) run_grammars: bool,
    pub(crate) run_guide: bool,
    pub(crate) editors: BTreeSet<Editor>,
    pub(super) changed_markdown: Vec<String>,
}

impl ChangeScope {
    /// Check everything when a dependency may have changed. `--fast` does
    /// not: a crate that gains a dependency changes its own manifest too, and
    /// the merge queue tests the whole workspace.
    pub(super) fn widen_for_dependencies(&mut self, tier: Tier, graph: &WorkspaceGraph) {
        if tier == Tier::Fast || !self.dependencies_changed {
            return;
        }
        self.affected_crates = graph.all_packages.clone();
        self.run_all_crates = true;
        self.run_all_diagnostics = true;
        self.run_meta_testsuite = true;
        self.run_layers = true;
    }

    /// The crates whose tests the crate test step of `tier` runs.
    pub(super) fn test_crates(&self, tier: Tier) -> BTreeSet<String> {
        let crates = if tier == Tier::Fast && !self.run_all_crates {
            &self.changed_crates
        } else {
            &self.affected_crates
        };
        let mut crates = with_client_and_engine(crates);
        crates.remove(TESTSUITE);
        crates
    }

    pub(super) fn diagnostic_runs(&self, tier: Tier) -> Vec<Option<&str>> {
        if tier == Tier::Push || self.run_all_diagnostics {
            return vec![None];
        }

        self.gold_filters
            .iter()
            .filter(|filter| {
                // A theme filter already covers any narrower path containing it.
                !self
                    .gold_filters
                    .iter()
                    .any(|other| *filter != other && filter.contains(other.as_str()))
            })
            .map(|filter| Some(filter.as_str()))
            .collect()
    }

    /// The crates whose tests a pull request runs: those it changes, and the
    /// crates that name one of them in their manifest, unless their tests
    /// start a build tool. Those take minutes, and the merge queue runs them.
    pub(super) fn pull_request_crates(&self, graph: &WorkspaceGraph) -> BTreeSet<String> {
        let mut crates = self.changed_crates.clone();
        let dependents = graph.direct_dependents(&self.changed_crates);
        crates.extend(dependents.into_iter().filter(|krate| {
            let tools = graph.test_tools.get(krate).into_iter().flatten();
            !tools.copied().any(TestTool::is_build_tool)
        }));
        if self.run_all_crates {
            crates.clone_from(&graph.all_packages);
        }
        let mut crates = with_client_and_engine(&crates);
        // The gold jobs run its fixtures; its own job runs the record checks.
        if self.run_meta_testsuite {
            crates.insert(TESTSUITE.to_owned());
        } else {
            crates.remove(TESTSUITE);
        }
        crates
    }

    pub(crate) fn detect(
        root: &Path,
        graph: &WorkspaceGraph,
        base: Option<&str>,
    ) -> Result<Self> {
        let (files, git_available) = changed_files(root, base)?;
        Ok(Self::classify(graph, files, git_available))
    }

    pub(crate) fn classify(
        graph: &WorkspaceGraph,
        files: Vec<String>,
        git_available: bool,
    ) -> Self {
        let mut changed_crates = BTreeSet::new();
        let mut dependencies_changed = false;
        let mut run_all_crates = !git_available;
        let mut run_all_diagnostics = !git_available;
        let mut gold_filters = BTreeSet::new();
        let mut run_meta_testsuite = !git_available;
        let mut run_layers = !git_available;
        let mut run_codegen = !git_available;
        let mut run_rust = !git_available;
        let mut run_tooling = !git_available;
        let mut run_fuzz = !git_available;
        let mut run_deny = !git_available;
        let mut run_grammars = !git_available;
        let mut run_guide = !git_available;
        let mut editors = BTreeSet::new();
        if !git_available {
            editors.extend(Editor::ALL);
        }
        let mut changed_markdown = Vec::new();

        for path in &files {
            if path.ends_with(".md") {
                changed_markdown.push(path.clone());
            }
            if matches!(
                path.as_str(),
                ".config/nextest.toml" | ".cargo/config.toml" | "rust-toolchain.toml"
            ) {
                run_all_crates = true;
                run_all_diagnostics = true;
                run_meta_testsuite = true;
                run_layers = true;
            }
            if matches!(path.as_str(), "Cargo.toml" | "Cargo.lock") {
                dependencies_changed = true;
            }
            // The root manifest is also the `vlie` package's own.
            if path == "Cargo.toml" && graph.all_packages.contains("vlie") {
                changed_crates.insert("vlie".to_owned());
            }
            run_rust |= !needs_no_rust(path) || runs_rust_checks(path);
            run_tooling |= is_tooling(path);
            run_deny |= affects_dependencies(path);
            run_guide |= affects_guide(path);
            run_grammars |= path.starts_with("grammars/")
                || matches!(
                    path.as_str(),
                    "mise.toml"
                        | "mise.lock"
                        | ".github/workflows/ci.yml"
                        | ".github/workflows/grammars.yml"
                );
            run_fuzz |= [
                "crates/vlie-starlark/",
                "crates/vlie-ext-abi/",
                "extensions/",
                "fuzz/",
            ]
            .iter()
            .any(|prefix| path.starts_with(prefix))
                || matches!(
                    path.as_str(),
                    ".github/workflows/ci.yml" | ".github/workflows/code-checks.yml"
                );
            editors.extend(Editor::ALL.into_iter().filter(|editor| editor.reads(path)));
            if path.ends_with(".ungram")
                || path.starts_with("crates/vlie-common/src/syntax_kind/")
                || path.starts_with("crates/vlie-xtask/src/codegen/")
            {
                run_codegen = true;
            }
            if path.starts_with("tests/diagnostics/") {
                run_meta_testsuite = true;
                if let Some(theme) = diagnostic_theme_filter(path) {
                    gold_filters.insert(theme);
                } else {
                    run_all_diagnostics = true;
                }
            } else if path.starts_with("tests/pipeline/") {
                gold_filters.insert("tests/pipeline/".to_owned());
            } else if path.starts_with("tests/layers/") {
                run_layers = true;
            } else if path.starts_with("tests/projects/")
                || path.starts_with("tests/counting/")
                || path.starts_with("project/specs/SPC-1")
                || path.starts_with("project/requirements/")
            {
                run_meta_testsuite = true;
            }

            if path.starts_with("skills/") && graph.all_packages.contains("vlie-script") {
                changed_crates.insert("vlie-script".to_owned());
            }
            // The ABI checks the WIT model; the runtime generates its imports from it.
            if path.starts_with("wit/") {
                for krate in ["vlie-ext-abi", "vlie-wasm"] {
                    if graph.all_packages.contains(krate) {
                        changed_crates.insert(krate.to_owned());
                    }
                }
            }
            if is_tooling(path) && graph.all_packages.contains("vlie-xtask") {
                changed_crates.insert("vlie-xtask".to_owned());
            }
            if let Some(krate) = graph.crate_for_path(path) {
                changed_crates.insert(krate.to_owned());
            }
        }

        // Map changed crates to affected gold suites & meta tests.
        for krate in &changed_crates {
            match krate.as_str() {
                "vlie-common" | "vlie-salsa" | "vlie-def" | "vlie-types" | "vlie-stubs"
                | "vlie-hir" | "vlie-infer" | "vlie-analysis" | "vlie-gold" | "vlie-testsuite"
                | "vlie-starlark" | "vlie-ext-abi" => {
                    run_all_diagnostics = true;
                    run_meta_testsuite = true;
                    run_layers = true;
                }
                "vlie-parser" => {
                    run_meta_testsuite = true;
                    run_layers = true;
                    for theme in [
                        "00-lexical",
                        "01-syntax",
                        "02-modifiers",
                        "27-version-gates",
                        "28-documentation",
                        "tests/pipeline/",
                    ] {
                        gold_filters.insert(theme.to_owned());
                    }
                }
                "vlie-resolve" => {
                    run_meta_testsuite = true;
                    run_layers = true;
                    for theme in [
                        "03-imports-and-packages",
                        "04-visibility-and-access",
                        "05-redeclaration-and-conflicts",
                        "06-resolution",
                        "07-context-and-receivers",
                        "25-modules",
                    ] {
                        gold_filters.insert(theme.to_owned());
                    }
                }
                "vlie-cfg" => {
                    run_meta_testsuite = true;
                    run_layers = true;
                    for theme in [
                        "19-control-flow-jumps",
                        "20-reachability-and-returns",
                        "21-definite-assignment-and-finality",
                        "22-exhaustiveness",
                        "23-exceptions",
                    ] {
                        gold_filters.insert(theme.to_owned());
                    }
                }
                _ => {}
            }
        }

        let affected_crates = if run_all_crates {
            graph.all_packages.clone()
        } else {
            graph.reverse_closure(&changed_crates)
        };

        Self {
            files,
            git_available,
            changed_crates,
            affected_crates,
            dependencies_changed,
            run_all_crates,
            run_all_diagnostics,
            gold_filters,
            run_meta_testsuite,
            run_layers,
            run_codegen,
            run_rust,
            run_tooling,
            run_fuzz,
            run_deny,
            run_grammars,
            run_guide,
            editors,
            changed_markdown,
        }
    }
}

/// Extract `tests/diagnostics/<lang>/<theme>/` from a fixture or gold path.
fn diagnostic_theme_filter(path: &str) -> Option<String> {
    let rest = path.strip_prefix("tests/diagnostics/")?;
    let mut parts = rest.split('/');
    let lang = parts.next()?;
    let theme = parts.next()?;
    Some(format!("tests/diagnostics/{lang}/{theme}/"))
}

#[cfg(test)]
mod tests {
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
        let mut fast = ChangeScope::classify(&graph, files(), true);
        fast.widen_for_dependencies(Tier::Fast, &graph);
        assert_eq!(fast.changed_crates, BTreeSet::from(["vlie-lsp".to_owned()]));
        assert!(!fast.run_all_crates);
        assert!(!fast.run_all_diagnostics);
        assert!(!fast.run_layers);

        for tier in [Tier::Commit, Tier::Push] {
            let mut scope = ChangeScope::classify(&graph, files(), true);
            scope.widen_for_dependencies(tier, &graph);
            assert!(scope.run_all_crates);
            assert!(scope.run_all_diagnostics);
            assert!(scope.run_layers);
            assert_eq!(scope.affected_crates, graph.all_packages);
        }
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
        assert_eq!(editors("project/specs/SPC-0886-vim-integration.md"), ["vim"]);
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
}
