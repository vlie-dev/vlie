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
use crate::codegen;

/// The crates whose change selects gold themes instead of every fixture,
/// because one early or late stage is all they decide.
const STAGE_CRATES: [&str; 11] = [
    "vlie-cfg-queries",
    "vlie-cfg-model",
    "vlie-parse-queries",
    "vlie-parser-java",
    "vlie-parser-kotlin",
    "vlie-ast-java",
    "vlie-ast-kotlin",
    "vlie-syntax",
    "vlie-name-resolution",
    "vlie-name-completion",
    "vlie-source-index",
];

/// A tier of local verification.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Tier {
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
pub enum Editor {
    /// Visual Studio Code extension.
    Vscode,
    /// Neovim integration.
    Neovim,
    /// Vim integration.
    Vim,
    /// Emacs integration.
    Emacs,
    /// Helix integration.
    Helix,
    /// Sublime Text integration.
    Sublime,
    /// Zed extension.
    Zed,
}

impl Editor {
    /// All supported editor integrations.
    pub const ALL: [Self; 7] = [
        Self::Vscode,
        Self::Neovim,
        Self::Vim,
        Self::Emacs,
        Self::Helix,
        Self::Sublime,
        Self::Zed,
    ];

    /// The name of its folder and of its workflow, `editor-<name>.yml`.
    pub fn name(self) -> &'static str {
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
        if path.starts_with("crates/app/vlie-lsp")
            || path.starts_with("crates/tools/vlie-xtask-editor-checks/src/editor_test/")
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
                is_release_workflow(path) || path == "project/specs/SPC-0886-vim-integration.md"
            }
            Self::Zed => {
                path.starts_with("grammars/tree-sitter/")
                    || is_release_workflow(path)
                    || matches!(
                        path,
                        "Cargo.toml"
                            | "rust-toolchain.toml"
                            | "crates/tools/vlie-xtask-verify/src/check_zed.rs"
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

/// Whether the development tool tests read `path`: they hold the workflows, the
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

/// The crates whose tests read `path`, a file of a client, of the guide, or of
/// the grammars that `needs_no_rust` and `is_tooling` leave out. They hold
/// the clients to the names the server sends, and the pages to the clients.
pub fn test_readers(path: &str) -> &'static [&'static str] {
    match path {
        "editors/emacs/vlie.el" | "editors/neovim/lua/vlie/highlights.lua" => &[
            "vlie-ide-semantic-tokens",
            "vlie-ide-tests",
            "vlie-xtask",
            "vlie-xtask-tests",
        ],
        "editors/sublime/LSP-vlie.sublime-settings"
        | "editors/vim/coc-vlie/src/highlights.ts"
        | "editors/vscode/package.json"
        | "editors/zed/languages/java/semantic_token_rules.json"
        | "editors/zed/languages/kotlin/semantic_token_rules.json" => {
            &["vlie-ide-semantic-tokens", "vlie-ide-tests"]
        }
        "SECURITY.md"
        | "editors/helix/languages.toml"
        | "editors/neovim/doc/vlie.txt"
        | "editors/neovim/e2e.lua"
        | "editors/neovim/lua/vlie/pins.lua"
        | "editors/neovim/lua/vlie/settings.lua"
        | "editors/neovim/lua/vlie/version.lua"
        | "editors/neovim/plugin/vlie.lua"
        | "editors/vim/test/run.sh"
        | "editors/vscode/schema/settings.schema.json"
        | "editors/zed/Cargo.toml"
        | "editors/zed/extension.toml"
        | "editors/zed/languages/java/tasks.json"
        | "editors/zed/languages/kotlin/tasks.json"
        | "grammars/tree-sitter/pins.toml"
        | "guide/src/SUMMARY.md"
        | "guide/src/supported-platforms.md" => {
            &["vlie-xtask", "vlie-xtask-guide", "vlie-xtask-tests"]
        }
        // The guide companion tests read the checked-in Markdown snapshot.
        _ if path.starts_with("guide/src/") && path.ends_with(".md") => {
            &["vlie-xtask", "vlie-xtask-guide", "vlie-xtask-tests"]
        }
        _ if path.starts_with("editors/")
            && path.ends_with("/README.md")
            && path.matches('/').count() == 2 =>
        {
            &["vlie-xtask", "vlie-xtask-guide", "vlie-xtask-tests"]
        }
        _ => &[],
    }
}

/// Whether only the jobs of an editor, of the user guide, or of the policies
/// read `path`. The record under `project/` is not among them: the `meta` tests
/// parse it.
fn needs_no_rust(path: &str) -> bool {
    let root_page = path.strip_suffix(".md").is_some_and(|name| {
        !name.is_empty() && name.bytes().all(|b| b.is_ascii_uppercase() || b == b'_')
    });
    let script = path.strip_prefix("tools/").is_some_and(|name| {
        !name.contains('/') && (name.ends_with(".sh") || name.ends_with(".ps1"))
    });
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
                    "ci" | "binaries"
                        | "build-and-test"
                        | "parallel-determinism"
                        | "code-checks"
                        | "coverage"
                        | "fuzz"
                        | "nightly"
                        | "test-environment"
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
            | "crates/tools/vlie-xtask-verify/src/server_notices.rs"
            | "grammars/NOTICE"
            | ".github/workflows/ci.yml"
            | ".github/workflows/policies.yml"
    ) || [
        "crates/tools/vlie-xtask-verify/src/server_notices/",
        "tools/third-party/server-notices/",
        "grammars/third-party/",
    ]
    .iter()
    .any(|prefix| path.starts_with(prefix))
}

/// Whether the job of the user guide reads `path`. It checks the page of the
/// supported platforms against the files its values come from and that each
/// client in `editors/` has a page.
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
                | "tests/toolchains/sync/mise.toml"
        )
}

/// Include the client and engine together when testing either or the
/// conformance oracle. Their integration tests invoke both binaries as
/// programs, a dependency the Cargo manifests do not express.
pub fn with_client_and_engine(crates: &BTreeSet<String>) -> BTreeSet<String> {
    let mut crates = crates.clone();
    if crates.contains("vlie") || crates.contains("vlied") || crates.contains("vlie-oracle") {
        crates.extend(["vlie".to_owned(), "vlied".to_owned()]);
    }
    crates
}

/// Summary of what files changed and which verification slices they trigger.
pub struct ChangeScope {
    pub files: Vec<String>,
    /// Without it, nobody knows what changed, and every check runs.
    pub git_available: bool,
    pub changed_crates: BTreeSet<String>,
    pub affected_crates: BTreeSet<String>,
    /// Companion unit-test packages of the directly changed owners.
    fast_companions: BTreeSet<String>,
    /// The crates that name a changed file or a directory it is in.
    readers: BTreeSet<String>,
    /// Those of [`Self::readers`] that are built from the file, so that the
    /// crates which depend on them change with it.
    rebuilt: BTreeSet<String>,
    pub run_all_crates: bool,
    pub run_all_diagnostics: bool,
    pub gold_filters: BTreeSet<String>,
    pub run_meta_testsuite: bool,
    pub run_layers: bool,
    pub run_commands: bool,
    pub run_codegen: bool,
    /// The Rust workspace, or a workflow that checks it, changed.
    pub run_rust: bool,
    /// Something outside the workspace that tests in it hold to a rule changed.
    pub run_tooling: bool,
    /// Whether dependency policy checks should run.
    pub run_deny: bool,
    /// Whether grammar checks should run.
    pub run_grammars: bool,
    /// Whether user guide checks should run.
    pub run_guide: bool,
    /// Editors whose checks should run.
    pub editors: BTreeSet<Editor>,
    pub changed_markdown: Vec<String>,
}

impl ChangeScope {
    /// Adds what `verify --fast` leaves out, so that no affected test is:
    /// everything when a dependency may have changed, and otherwise the crates
    /// that read a directory with a changed file, what depends on those built
    /// from it, the suite over every crate it links, and every gold for a crate
    /// that can change any.
    pub fn widen(&mut self, graph: &WorkspaceGraph) {
        if self.run_all_crates {
            return;
        }
        self.affected_crates.extend(self.readers.iter().cloned());
        self.affected_crates
            .extend(graph.reverse_closure(&self.rebuilt));
        self.run_meta_testsuite |= self.affected_crates.contains(TESTSUITE);
        // `classify` picks the golds of a changed stage crate itself.
        let changed = self.changed_crates.iter().any(|krate| {
            graph.gold_crates.contains(krate) && !STAGE_CRATES.contains(&krate.as_str())
        });
        if changed || !graph.gold_crates.is_disjoint(&self.rebuilt) {
            self.run_all_diagnostics = true;
            self.run_layers = true;
        }
    }

    /// The crates whose tests the crate test step of `tier` runs.
    pub fn test_crates(&self, tier: Tier) -> BTreeSet<String> {
        let crates = if tier == Tier::Fast && !self.run_all_crates {
            &self.changed_crates
        } else {
            &self.affected_crates
        };
        let mut crates = with_client_and_engine(crates);
        if tier == Tier::Fast {
            crates.extend(self.fast_companions.iter().cloned());
        }
        crates.remove(TESTSUITE);
        crates
    }

    pub fn diagnostic_runs(&self, tier: Tier) -> Vec<Option<&str>> {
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

    /// The changed crates, all of their transitive dependents, and the
    /// crates that read changed inputs or depend on a rebuilt reader.
    pub fn pull_request_crates(&self, graph: &WorkspaceGraph) -> BTreeSet<String> {
        let mut crates = self.affected_crates.clone();
        crates.extend(self.readers.iter().cloned());
        crates.extend(graph.reverse_closure(&self.rebuilt));
        let mut crates = with_client_and_engine(&crates);
        // The gold jobs run its fixtures; its own job runs the record checks.
        if self.run_meta_testsuite {
            crates.insert(TESTSUITE.to_owned());
        }
        crates
    }

    /// The crates whose own files changed, or every crate when any can have.
    pub fn changed_crates(&self, graph: &WorkspaceGraph) -> BTreeSet<String> {
        if self.run_all_crates {
            graph.all_packages.clone()
        } else {
            self.changed_crates.clone()
        }
    }

    /// Detects changed files via Git and classifies the affected scope.
    pub fn detect(root: &Path, graph: &WorkspaceGraph, base: Option<&str>) -> Result<Self> {
        let (files, git_available) = changed_files(root, base)?;
        Ok(Self::classify(graph, files, git_available))
    }

    /// Classifies an explicit list of changed repository-relative paths.
    pub fn classify(graph: &WorkspaceGraph, files: Vec<String>, git_available: bool) -> Self {
        let mut changed_crates = BTreeSet::new();
        let mut run_all_crates = !git_available;
        let mut run_all_diagnostics = !git_available;
        let mut gold_filters = BTreeSet::new();
        let mut run_meta_testsuite = !git_available;
        let mut run_layers = !git_available;
        let mut run_commands = !git_available;
        let mut run_codegen = !git_available;
        let mut run_rust = !git_available;
        let mut run_tooling = !git_available;
        let mut run_deny = !git_available;
        let mut run_grammars = !git_available;
        let mut run_guide = !git_available;
        let mut editors = BTreeSet::new();
        if !git_available {
            editors.extend(Editor::ALL);
        }
        let mut changed_markdown = Vec::new();
        let mut readers = BTreeSet::new();
        let mut rebuilt = BTreeSet::new();

        for path in &files {
            if path.ends_with(".md") {
                changed_markdown.push(path.clone());
            }
            if matches!(
                path.as_str(),
                "Cargo.toml"
                    | "Cargo.lock"
                    | ".config/nextest.toml"
                    | ".config/test-jobs.toml"
                    | ".config/coverage.toml"
                    | ".cargo/config.toml"
                    | "rust-toolchain.toml"
            ) {
                run_all_crates = true;
                run_all_diagnostics = true;
                run_meta_testsuite = true;
                run_layers = true;
                run_commands = true;
            }
            // The root manifest is also the `vlie` package's own.
            if path == "Cargo.toml" && graph.all_packages.contains("vlie") {
                changed_crates.insert("vlie".to_owned());
            }
            run_rust |= !needs_no_rust(path) || runs_rust_checks(path);
            run_tooling |= is_tooling(path) || !test_readers(path).is_empty();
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
            editors.extend(Editor::ALL.into_iter().filter(|editor| editor.reads(path)));
            if codegen::depends_on(path) {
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
            } else if path.starts_with("tests/commands/") {
                run_commands = true;
            } else if path.starts_with("tests/projects/")
                || path.starts_with("tests/counting/")
                || path.starts_with("project/specs/SPC-1")
                || path.starts_with("project/requirements/")
            {
                run_meta_testsuite = true;
            }

            if path.starts_with("skills/") {
                for krate in ["vlie-script", "vlie-agent-setup"] {
                    if graph.all_packages.contains(krate) {
                        changed_crates.insert(krate.to_owned());
                    }
                }
            }
            // The ABI checks the WIT model; the runtime generates its imports from it.
            if path.starts_with("wit/") {
                for krate in ["vlie-extension-abi", "vlie-extension-wasm"] {
                    if graph.all_packages.contains(krate) {
                        changed_crates.insert(krate.to_owned());
                    }
                }
            }
            if is_tooling(path) {
                changed_crates.extend(
                    graph
                        .all_packages
                        .iter()
                        .filter(|name| {
                            name.as_str() == "vlie-xtask" || name.starts_with("vlie-xtask-")
                        })
                        .cloned(),
                );
            }
            for krate in test_readers(path) {
                if graph.all_packages.contains(*krate) {
                    changed_crates.insert((*krate).to_owned());
                }
            }
            let owner = graph.crate_for_path(path);
            changed_crates.extend(owner.map(str::to_owned));
            changed_crates.extend(graph.inputs.naming(path).cloned());
            for (reader, built) in graph.inputs.reading(path, owner.is_some()) {
                readers.insert(reader.clone());
                if built {
                    rebuilt.insert(reader.clone());
                }
            }
        }

        // Map changed crates to affected gold suites & meta tests.
        for krate in &changed_crates {
            let name = krate.as_str();
            if matches!(
                name,
                "vlie-core"
                    | "vlie-diagnostics"
                    | "vlie-runtime"
                    | "vlie-syntax-kind"
                    | "vlie-salsa"
                    | "vlie-type-model"
                    | "vlie-binary-declarations"
                    | "vlie-binary-archives"
                    | "vlie-class-file"
                    | "vlie-metadata-kotlin"
                    | "vlie-library-index"
                    | "vlie-workspace-type-index"
                    | "vlie-constant-evaluation"
                    | "vlie-statement-flow"
                    | "vlie-extension-wasm"
                    | "vlie-extension-declarations"
                    | "vlie-gold"
                    | "vlie-testsuite"
                    | "vlie-extension-starlark"
                    | "vlie-extension-abi"
            ) || name.starts_with("vlie-declaration")
                || name.starts_with("vlie-item-")
                || name.starts_with("vlie-hir-")
                || name.starts_with("vlie-type-")
                || name.starts_with("vlie-inference-")
                || name.starts_with("vlie-analysis")
            {
                run_all_diagnostics = true;
                run_meta_testsuite = true;
                run_layers = true;
            } else if matches!(
                name,
                "vlie-parse-queries"
                    | "vlie-lexing"
                    | "vlie-parser-java"
                    | "vlie-parser-kotlin"
                    | "vlie-ast-java"
                    | "vlie-ast-kotlin"
                    | "vlie-syntax"
            ) {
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
            } else if matches!(
                name,
                "vlie-name-resolution" | "vlie-name-completion" | "vlie-source-index"
            ) {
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
            } else if matches!(name, "vlie-cfg-queries" | "vlie-cfg-model") {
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
        }

        let affected_crates = if run_all_crates {
            graph.all_packages.clone()
        } else {
            graph.reverse_closure(&changed_crates)
        };

        let fast_companions = graph.companion_tests(&changed_crates);
        let rebuilt_dependents = graph.reverse_closure(&rebuilt);
        run_commands |= affected_crates
            .iter()
            .chain(&readers)
            .chain(&rebuilt_dependents)
            .any(|name| {
                matches!(
                    name.as_str(),
                    "vlie" | "vlied" | "vlie-tests" | "vlie-gold" | "vlie-testsuite"
                )
            });

        Self {
            files,
            git_available,
            changed_crates,
            affected_crates,
            fast_companions,
            readers,
            rebuilt,
            run_all_crates,
            run_all_diagnostics,
            gold_filters,
            run_meta_testsuite,
            run_layers,
            run_commands,
            run_codegen,
            run_rust,
            run_tooling,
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
