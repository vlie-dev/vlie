// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask verify`: fast, tiered, multi-agent-aware local verification
//! loop.
//!
//! Replaces the old workflow that deferred full test and gold runs to CI with
//! three explicit local tiers coordinated by [`crate::slots::AgentBudget`]:
//!
//! - `--fast`: inner loop for active edits (changed crates, the gold fixtures
//!   [`selection`] picks for the change, `VLIE_GOLD_EDITS=stated`,
//!   `vlie-testsuite` meta checks when analysis/diagnostics changed).
//! - default (`--commit`): commit gate (`fmt`, `codegen --check`, workspace
//!   `clippy`, transitive reverse-dependency crate tests, `vlie-testsuite`
//!   meta + `layers`, affected gold themes with `VLIE_GOLD_EDITS=sample`,
//!   `cargo deny` when dependencies changed, changed Markdown checks).
//! - `--push`: full local pre-push gate with CI parity (`fmt`, `codegen
//!   --check`, workspace `clippy`, `alloc-stats` feature check, full workspace
//!   tests, full `layers`, full `diagnostics` + `pipeline` + `edit::`,
//!   `doc -D warnings`, doctests, `vlie` binary build, `cargo deny` when
//!   dependencies changed, `ci:grammars`/`ci:vscode`/`ci:clients`/`ci:vim` when changed, and
//!   Markdown checks).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::{Args, ValueEnum};
use serde::Deserialize;

use self::changes::{changed_files, rust_diff};
use self::jobs::TestTool;
use crate::slots::AgentBudget;
use crate::workspace::workspace_root;

mod archives;
mod changes;
pub(crate) mod jobs;
mod selection;

/// The crate of the gold runners and the record checks, which `verify` runs in
/// steps of their own.
const TESTSUITE: &str = "vlie-testsuite";

/// Edit-test scope forwarded to `VLIE_GOLD_EDITS`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, ValueEnum)]
pub(crate) enum EditScope {
    Full,
    Sample,
    Stated,
    None,
}

impl EditScope {
    fn as_env(self) -> &'static str {
        match self {
            EditScope::Full => "full",
            EditScope::Sample => "sample",
            EditScope::Stated => "stated",
            EditScope::None => "none",
        }
    }
}

/// Arguments for `cargo xtask verify`.
#[derive(Args)]
pub(crate) struct VerifyArgs {
    /// Inner-loop mode: run only changed crates and relevant gold themes.
    #[arg(long, conflicts_with = "push")]
    fast: bool,
    /// Full local pre-push gate (100% workspace tests, `alloc-stats`, layers,
    /// diagnostics, edit tests, rustdoc, doctests, binary build, dependency
    /// policy, editor/grammar checks when touched, and Markdown).
    #[arg(long, conflicts_with = "fast")]
    push: bool,
    /// Git reference for committed changes (defaults to the newer of
    /// `main` and `origin/main` that `HEAD` contains).
    #[arg(long)]
    base: Option<String>,
    /// Override `VLIE_GOLD_EDITS` (`full`, `sample`, `stated`, `none`).
    #[arg(long, value_enum)]
    edits: Option<EditScope>,
    /// Override the fair-share parallel job count.
    #[arg(long)]
    jobs: Option<usize>,
    /// Skip Clippy during `--fast` inner-loop TDD runs.
    #[arg(long)]
    no_clippy: bool,
    /// Print the resolved verification plan without executing commands.
    #[arg(long)]
    dry_run: bool,
    /// Automatically sweep stale target variants older than 1 day if `target/`
    /// exceeds 15 GiB after verification.
    #[arg(long)]
    auto_sweep: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum Tier {
    Fast,
    Commit,
    Push,
}

impl Tier {
    fn label(self) -> &'static str {
        match self {
            Tier::Fast => "fast (inner loop)",
            Tier::Commit => "commit",
            Tier::Push => "push (full local gate)",
        }
    }
}

/// Subset of `cargo metadata --no-deps --format-version 1`.
#[derive(Deserialize)]
struct CargoMetadata {
    packages: Vec<MetaPackage>,
}

#[derive(Deserialize)]
struct MetaPackage {
    name: String,
    manifest_path: PathBuf,
    dependencies: Vec<MetaDep>,
    #[serde(default)]
    metadata: Option<MetaTables>,
}

/// The `[package.metadata]` tables of a manifest.
#[derive(Default, Deserialize)]
struct MetaTables {
    #[serde(default)]
    vlie: VlieTable,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
struct VlieTable {
    /// What the crate's tests start besides the JDK and nextest.
    #[serde(default)]
    test_tools: Vec<TestTool>,
    /// The programs of other workspace crates that the crate's tests start.
    #[serde(default)]
    test_binaries: Vec<String>,
}

#[derive(Deserialize)]
struct MetaDep {
    name: String,
}

/// Workspace dependency graph used to map changed files to crates and
/// transitive reverse dependencies.
struct WorkspaceGraph {
    /// `(relative_dir_prefix, package_name)` sorted longest-prefix first.
    crate_dirs: Vec<(String, String)>,
    /// `dep_name -> set of direct dependent workspace crate names`.
    reverse_deps: BTreeMap<String, BTreeSet<String>>,
    /// All workspace package names.
    all_packages: BTreeSet<String>,
    /// The tools each package's tests start, for those that name any.
    test_tools: BTreeMap<String, Vec<TestTool>>,
    /// The programs of other packages each package's tests start, for those
    /// that name any.
    test_binaries: BTreeMap<String, Vec<String>>,
}

impl WorkspaceGraph {
    fn load(root: &Path) -> Result<Self> {
        let output = Command::new(env!("CARGO"))
            .args(["metadata", "--no-deps", "--format-version", "1"])
            .current_dir(root)
            .output()
            .context("running `cargo metadata --no-deps`")?;
        if !output.status.success() {
            bail!(
                "`cargo metadata` failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let meta: CargoMetadata =
            serde_json::from_slice(&output.stdout).context("parsing cargo metadata JSON")?;
        Ok(Self::from_metadata(root, meta))
    }

    fn from_metadata(root: &Path, meta: CargoMetadata) -> Self {
        let canon_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let all_packages: BTreeSet<String> = meta.packages.iter().map(|p| p.name.clone()).collect();
        let mut crate_dirs = Vec::new();
        let mut reverse_deps: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut test_tools = BTreeMap::new();
        let mut test_binaries = BTreeMap::new();

        for pkg in meta.packages {
            let named = pkg.metadata.unwrap_or_default().vlie;
            if !named.test_tools.is_empty() {
                test_tools.insert(pkg.name.clone(), named.test_tools);
            }
            if !named.test_binaries.is_empty() {
                test_binaries.insert(pkg.name.clone(), named.test_binaries);
            }
            if let Some(dir) = pkg.manifest_path.parent() {
                let rel = dir
                    .strip_prefix(&canon_root)
                    .or_else(|_| dir.strip_prefix(root))
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                crate_dirs.push((rel, pkg.name.clone()));
            }
            for dep in pkg.dependencies {
                if all_packages.contains(&dep.name) {
                    reverse_deps
                        .entry(dep.name)
                        .or_default()
                        .insert(pkg.name.clone());
                }
            }
        }
        // Match nested `crates/<name>` before the root crate `""`.
        crate_dirs.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        Self {
            crate_dirs,
            reverse_deps,
            all_packages,
            test_tools,
            test_binaries,
        }
    }

    /// Map a workspace-relative path to its owning crate, if it belongs to one.
    fn crate_for_path(&self, rel_path: &str) -> Option<&str> {
        if ["src/", "tests/it/", "skills/", "tests/fixtures/skills/"]
            .iter()
            .any(|prefix| rel_path.starts_with(prefix))
        {
            return self.all_packages.contains("vlie").then_some("vlie");
        }
        for (prefix, pkg) in &self.crate_dirs {
            if prefix.is_empty() {
                continue;
            }
            if rel_path == prefix || rel_path.starts_with(&format!("{prefix}/")) {
                return Some(pkg.as_str());
            }
        }
        None
    }

    /// Transitive closure of `seeds` plus every workspace crate that depends on
    /// them directly or indirectly.
    fn reverse_closure(&self, seeds: &BTreeSet<String>) -> BTreeSet<String> {
        let mut visited = BTreeSet::new();
        let mut queue: VecDeque<String> = VecDeque::new();
        for seed in seeds {
            if self.all_packages.contains(seed) && visited.insert(seed.clone()) {
                queue.push_back(seed.clone());
            }
        }
        while let Some(pkg) = queue.pop_front() {
            if let Some(dependents) = self.reverse_deps.get(&pkg) {
                for dep in dependents {
                    if visited.insert(dep.clone()) {
                        queue.push_back(dep.clone());
                    }
                }
            }
        }
        visited
    }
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
struct ChangeScope {
    files: Vec<String>,
    git_available: bool,
    changed_crates: BTreeSet<String>,
    affected_crates: BTreeSet<String>,
    /// The root manifest or the lock file changed.
    dependencies_changed: bool,
    run_all_crates: bool,
    run_all_diagnostics: bool,
    gold_filters: BTreeSet<String>,
    run_meta_testsuite: bool,
    run_layers: bool,
    run_codegen: bool,
    run_deny: bool,
    run_grammars: bool,
    run_vscode: bool,
    run_vim: bool,
    run_clients: bool,
    changed_markdown: Vec<String>,
}

impl ChangeScope {
    /// Check everything when a dependency may have changed. `--fast` does
    /// not: a crate that gains a dependency changes its own manifest too, and
    /// the merge queue tests the whole workspace.
    fn widen_for_dependencies(&mut self, tier: Tier, graph: &WorkspaceGraph) {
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
    fn test_crates(&self, tier: Tier) -> BTreeSet<String> {
        let crates = if tier == Tier::Fast && !self.run_all_crates {
            &self.changed_crates
        } else {
            &self.affected_crates
        };
        let mut crates = with_client_and_engine(crates);
        crates.remove(TESTSUITE);
        crates
    }

    fn diagnostic_runs(&self, tier: Tier) -> Vec<Option<&str>> {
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

    fn detect(root: &Path, graph: &WorkspaceGraph, base: Option<&str>) -> Result<Self> {
        let (files, git_available) = changed_files(root, base)?;
        Ok(Self::classify(graph, files, git_available))
    }

    fn classify(graph: &WorkspaceGraph, files: Vec<String>, git_available: bool) -> Self {
        let mut changed_crates = BTreeSet::new();
        let mut dependencies_changed = false;
        let mut run_all_crates = !git_available;
        let mut run_all_diagnostics = !git_available;
        let mut gold_filters = BTreeSet::new();
        let mut run_meta_testsuite = !git_available;
        let mut run_layers = !git_available;
        let mut run_codegen = !git_available;
        let mut run_deny = !git_available;
        let mut run_grammars = !git_available;
        let mut run_vscode = !git_available;
        let mut run_clients = !git_available;
        let mut run_vim = !git_available;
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
            if path == "Cargo.toml"
                || path == "Cargo.lock"
                || path == "deny.toml"
                || path.ends_with("/Cargo.toml")
            {
                run_deny = true;
            }
            if path.starts_with("grammars/")
                || matches!(
                    path.as_str(),
                    "mise.toml" | ".github/workflows/grammars.yml"
                )
            {
                run_grammars = true;
            }
            if path.starts_with("editors/vscode/")
                || path.starts_with("grammars/")
                || path == "project/specs/SPC-0880-editor-integrations.md"
                || matches!(
                    path.as_str(),
                    "mise.toml"
                        | ".github/workflows/editors.yml"
                        | ".github/workflows/editor-vscode.yml"
                        | ".github/workflows/release.yml"
                        | ".github/workflows/release-prepare.yml"
                        | ".github/workflows/release-build.yml"
                        | ".github/workflows/release-package.yml"
                        | ".github/workflows/release-verify.yml"
                        | ".github/workflows/release-publish.yml"
                )
            {
                run_vscode = true;
            }
            if path.starts_with("grammars/")
                || [
                    "editors/emacs/",
                    "editors/helix/",
                    "editors/neovim/",
                    "editors/sublime/",
                ]
                .iter()
                .any(|prefix| path.starts_with(prefix))
                || matches!(
                    path.as_str(),
                    "mise.toml"
                        | ".github/workflows/editors.yml"
                        | ".github/workflows/editor-neovim.yml"
                        | ".github/workflows/editor-emacs.yml"
                        | ".github/workflows/editor-helix.yml"
                        | ".github/workflows/editor-sublime.yml"
                        | "project/specs/SPC-0880-editor-integrations.md"
                )
            {
                run_clients = true;
            }
            if path.starts_with("editors/vim/")
                || matches!(
                    path.as_str(),
                    "mise.toml"
                        | ".github/workflows/editors.yml"
                        | ".github/workflows/editor-vim.yml"
                        | ".github/workflows/release.yml"
                        | ".github/workflows/release-prepare.yml"
                        | ".github/workflows/release-build.yml"
                        | ".github/workflows/release-package.yml"
                        | ".github/workflows/release-verify.yml"
                        | ".github/workflows/release-publish.yml"
                        | "project/specs/SPC-0880-editor-integrations.md"
                        | "project/specs/SPC-0886-vim-integration.md"
                )
            {
                run_vim = true;
            }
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
            // The `xtask` tests check the workflows with the actions they
            // use, and the fuzzing workflow against the targets of the fuzz
            // workspace.
            if (path.starts_with(".github/workflows/")
                || path.starts_with(".github/actions/")
                || path == "fuzz/Cargo.toml")
                && graph.all_packages.contains("vlie-xtask")
            {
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
            run_deny,
            run_grammars,
            run_vscode,
            run_vim,
            run_clients,
            changed_markdown,
        }
    }
}

/// The selected fixtures' paths in a temporary file, for `VLIE_GOLD_ONLY`.
struct SelectionFile(PathBuf);

impl SelectionFile {
    fn write(fixtures: &BTreeSet<String>) -> Result<Self> {
        let path = std::env::temp_dir().join(format!("vlie-gold-only-{}", std::process::id()));
        let lines: String = fixtures.iter().map(|path| format!("{path}\n")).collect();
        std::fs::write(&path, lines).with_context(|| format!("writing {}", path.display()))?;
        Ok(Self(path))
    }
}

impl Drop for SelectionFile {
    fn drop(&mut self) {
        // A file left behind in the temporary directory harms nothing.
        std::fs::remove_file(&self.0).ok();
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

/// Status of one verification step in the final report.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum StepOutcome {
    Pass,
    Fail,
    Skip,
}

struct StepRecord {
    name: String,
    outcome: StepOutcome,
    elapsed: Duration,
    detail: String,
}

struct Runner<'a> {
    root: &'a Path,
    budget: &'a AgentBudget,
    dry_run: bool,
    has_nextest: bool,
    records: Vec<StepRecord>,
}

impl<'a> Runner<'a> {
    fn new(root: &'a Path, budget: &'a AgentBudget, dry_run: bool) -> Self {
        Self {
            root,
            budget,
            dry_run,
            has_nextest: tool_on_path("cargo-nextest"),
            records: Vec::new(),
        }
    }

    fn skip(&mut self, name: impl Into<String>, reason: impl Into<String>) {
        self.records.push(StepRecord {
            name: name.into(),
            outcome: StepOutcome::Skip,
            elapsed: Duration::ZERO,
            detail: reason.into(),
        });
    }

    fn run_cmd(
        &mut self,
        name: impl Into<String>,
        program: &str,
        args: &[String],
        envs: &[(&str, String)],
        needs_build_slot: bool,
    ) -> Result<bool> {
        let name = name.into();
        let display = format!("{program} {}", args.join(" "));
        if self.dry_run {
            let env_str = envs
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join(" ");
            let prefix = if env_str.is_empty() {
                String::new()
            } else {
                format!("{env_str} ")
            };
            println!("  [dry-run] {name}: {prefix}{display}");
            self.records.push(StepRecord {
                name,
                outcome: StepOutcome::Skip,
                elapsed: Duration::ZERO,
                detail: "dry-run".to_owned(),
            });
            return Ok(true);
        }

        println!("==> {name}");
        let started = Instant::now();
        let _slot = if needs_build_slot {
            Some(self.budget.acquire_build_slot()?)
        } else {
            None
        };
        let mut cmd = Command::new(program);
        cmd.args(args).current_dir(self.root);
        for (k, v) in envs {
            cmd.env(k, v);
        }
        let status = cmd
            .status()
            .with_context(|| format!("running step `{name}` ({display})"))?;
        let elapsed = started.elapsed();
        let passed = status.success();
        self.records.push(StepRecord {
            name,
            outcome: if passed {
                StepOutcome::Pass
            } else {
                StepOutcome::Fail
            },
            elapsed,
            detail: if passed {
                String::new()
            } else {
                format!("exit {status}")
            },
        });
        Ok(passed)
    }

    fn print_summary(&self, tier: Tier, total_elapsed: Duration) {
        println!(
            "\n=== verify summary ({} | agents={} | jobs={}/{} | build_slots={}) ===",
            tier.label(),
            self.budget.active_agents,
            self.budget.jobs,
            self.budget.total_cpus,
            self.budget.max_concurrent_builds
        );
        for rec in &self.records {
            let tag = match rec.outcome {
                StepOutcome::Pass => "PASS",
                StepOutcome::Fail => "FAIL",
                StepOutcome::Skip => "SKIP",
            };
            if rec.detail.is_empty() {
                println!(
                    "  [{tag}] {:36} {:6.2}s",
                    rec.name,
                    rec.elapsed.as_secs_f64()
                );
            } else {
                println!(
                    "  [{tag}] {:36} {:6.2}s  ({})",
                    rec.name,
                    rec.elapsed.as_secs_f64(),
                    rec.detail
                );
            }
        }
        println!("Total: {:.2}s", total_elapsed.as_secs_f64());
    }
}

fn tool_on_path(binary: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary);
        if candidate.is_file() {
            return true;
        }
    }
    false
}

/// The tools a `tier` run over `scope` applies and `has_tool` cannot find.
///
/// A check that applies is never skipped for want of its tool: the run fails
/// before any step. A check that doesn't apply is skipped, tool or no tool.
/// `--fast` needs nothing beyond Cargo, falling back to `cargo test` without
/// nextest.
fn missing_tools(
    tier: Tier,
    scope: &ChangeScope,
    has_tool: impl Fn(&str) -> bool,
) -> Vec<&'static str> {
    if tier == Tier::Fast {
        return Vec::new();
    }
    let push = tier == Tier::Push;
    let markdown = push || !scope.changed_markdown.is_empty();
    [
        ("cargo-nextest", push),
        ("cargo-deny", scope.run_deny),
        (
            "mise",
            push && (scope.run_grammars || scope.run_vscode || scope.run_clients || scope.run_vim),
        ),
        ("markdownlint-cli2", markdown),
        ("prettier", markdown),
    ]
    .into_iter()
    .filter_map(|(tool, needed)| (needed && !has_tool(tool)).then_some(tool))
    .collect()
}

pub(crate) fn run(args: &VerifyArgs) -> Result<()> {
    let total_started = Instant::now();
    let tier = if args.push {
        Tier::Push
    } else if args.fast {
        Tier::Fast
    } else {
        Tier::Commit
    };
    if args.no_clippy && tier != Tier::Fast {
        bail!("--no-clippy is only allowed with --fast");
    }
    if tier == Tier::Push && args.edits.is_some_and(|edits| edits != EditScope::Full) {
        bail!("--push requires full gold edit coverage");
    }

    let root = workspace_root()?;
    let budget = AgentBudget::acquire(args.jobs)?;
    let graph = WorkspaceGraph::load(&root)?;
    let mut scope = ChangeScope::detect(&root, &graph, args.base.as_deref())?;
    scope.widen_for_dependencies(tier, &graph);
    scope
        .changed_markdown
        .retain(|file| root.join(file).is_file());
    let cargo = env!("CARGO");
    let jobs_str = budget.jobs.to_string();
    let mut cargo_env: Vec<(&str, String)> = vec![("CARGO_BUILD_JOBS", jobs_str.clone())];
    if std::env::var_os("JAVA_HOME").is_none()
        && let Some(java_home) = detect_mise_java_home(&root)
    {
        cargo_env.push(("JAVA_HOME", java_home));
    }
    if std::env::var_os("KOTLIN_STDLIB").is_none()
        && let Some(kotlin_stdlib) = detect_mise_kotlin_stdlib(&root)
    {
        cargo_env.push(("KOTLIN_STDLIB", kotlin_stdlib));
    }

    println!(
        "vlie verify: tier={} | active_agents={} | jobs={}/{} | changed_files={} | changed_crates={:?}",
        tier.label(),
        budget.active_agents,
        budget.jobs,
        budget.total_cpus,
        scope.files.len(),
        scope.changed_crates
    );
    if !scope.git_available {
        println!("  note: Git change scope unavailable; running all applicable checks");
    }

    let mut runner = Runner::new(&root, &budget, args.dry_run);
    let mut failed = false;
    if !args.dry_run {
        let missing = missing_tools(tier, &scope, tool_on_path);
        if !missing.is_empty() {
            bail!(
                "required verification tools missing from PATH: {}",
                missing.join(", ")
            );
        }
    }

    // 1. Formatting (commit + push)
    if tier != Tier::Fast {
        if !runner.run_cmd(
            "fmt-check",
            cargo,
            &strs(&["fmt", "--all", "--", "--check"]),
            &[],
            false,
        )? {
            failed = true;
        }
    } else {
        runner.skip("fmt-check", "skipped in --fast");
    }

    if tier != Tier::Fast
        && !runner.run_cmd(
            "license-headers",
            cargo,
            &strs(&["xtask", "license-headers"]),
            &cargo_env,
            false,
        )?
    {
        failed = true;
    }

    if tier != Tier::Fast
        && !runner.run_cmd(
            "check-python",
            cargo,
            &strs(&["xtask", "check-python"]),
            &cargo_env,
            false,
        )?
    {
        failed = true;
    }

    // 2. Codegen freshness
    if tier != Tier::Fast || scope.run_codegen {
        if !runner.run_cmd(
            "codegen-check",
            cargo,
            &strs(&["xtask", "codegen", "--check"]),
            &cargo_env,
            false,
        )? {
            failed = true;
        }
    } else {
        runner.skip("codegen-check", "no grammar/syntax_kind changes");
    }

    // 3. Clippy
    if tier == Tier::Fast && args.no_clippy {
        runner.skip("clippy", "--no-clippy");
    } else if tier == Tier::Fast {
        if scope.changed_crates.is_empty() {
            runner.skip("clippy", "no Rust crate changes");
        } else {
            let mut cmd_args = strs(&["clippy", "--all-targets"]);
            for pkg in &scope.changed_crates {
                cmd_args.push("-p".to_owned());
                cmd_args.push(pkg.clone());
            }
            cmd_args.extend(strs(&["--", "-D", "warnings"]));
            if !runner.run_cmd("clippy (changed)", cargo, &cmd_args, &cargo_env, true)? {
                failed = true;
            }
        }
    } else if !runner.run_cmd(
        "clippy (workspace)",
        cargo,
        &strs(&[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ]),
        &cargo_env,
        true,
    )? {
        failed = true;
    }

    // 4. Crate unit & integration tests
    match tier {
        Tier::Push => {
            let mut cmd_args = strs(&[
                "nextest",
                "run",
                "--workspace",
                "--no-fail-fast",
                "--test-threads",
            ]);
            cmd_args.push(jobs_str.clone());
            if !runner.run_cmd(
                "workspace tests (nextest)",
                cargo,
                &cmd_args,
                &cargo_env,
                true,
            )? {
                failed = true;
            }
        }
        Tier::Commit | Tier::Fast => {
            let run_crates = scope.test_crates(tier);
            if run_crates.is_empty() && !scope.run_all_crates {
                runner.skip("crate tests", "no workspace crate changes");
            } else if runner.has_nextest {
                let mut cmd_args = strs(&["nextest", "run", "--test-threads"]);
                cmd_args.push(jobs_str.clone());
                if scope.run_all_crates {
                    cmd_args.push("--workspace".to_owned());
                } else {
                    for pkg in &run_crates {
                        cmd_args.push("-p".to_owned());
                        cmd_args.push(pkg.clone());
                    }
                }
                let label = if scope.run_all_crates {
                    "crate tests (workspace nextest)"
                } else if tier == Tier::Fast {
                    "crate tests (changed nextest)"
                } else {
                    "crate tests (rdeps nextest)"
                };
                if !runner.run_cmd(label, cargo, &cmd_args, &cargo_env, true)? {
                    failed = true;
                }
            } else {
                let mut cmd_args = strs(&["test", "--lib", "--tests"]);
                if scope.run_all_crates {
                    cmd_args.push("--workspace".to_owned());
                    cmd_args.push("--exclude".to_owned());
                    cmd_args.push(TESTSUITE.to_owned());
                } else {
                    for pkg in &run_crates {
                        cmd_args.push("-p".to_owned());
                        cmd_args.push(pkg.clone());
                    }
                }
                cmd_args.push("--".to_owned());
                cmd_args.push("--test-threads".to_owned());
                cmd_args.push(jobs_str.clone());
                if !runner.run_cmd(
                    "crate tests (cargo test)",
                    cargo,
                    &cmd_args,
                    &cargo_env,
                    true,
                )? {
                    failed = true;
                }
            }
        }
    }

    // 5. vlie-testsuite record checks and isolated execution counters.
    if (tier == Tier::Push || scope.run_meta_testsuite)
        && !(tier == Tier::Push && runner.has_nextest)
    {
        let mut cmd_args = strs(&[
            "test",
            "--workspace",
            "--test",
            "meta",
            "--test",
            "counts",
            "--test",
            "disabled_checks",
            "--test",
            "folder_diagnostics",
            "--",
            "--test-threads",
        ]);
        cmd_args.push(jobs_str.clone());
        if !runner.run_cmd(
            "testsuite meta (record and execution counters)",
            cargo,
            &cmd_args,
            &cargo_env,
            true,
        )? {
            failed = true;
        }
    } else {
        runner.skip("testsuite meta", "no analysis/spec/diagnostic changes");
    }

    // The gold fixtures the inner loop runs; `None` runs all of them.
    let selected = if tier == Tier::Fast && scope.git_available {
        let diff = rust_diff(&root, args.base.as_deref());
        Some(selection::select(&root, &scope, &diff)?)
    } else {
        None
    };
    let selected_file = match &selected {
        Some(fixtures) => Some(SelectionFile::write(fixtures)?),
        None => None,
    };
    let mut gold_env = cargo_env.clone();
    if let Some(file) = &selected_file {
        gold_env.push(("VLIE_GOLD_ONLY", file.0.to_string_lossy().into_owned()));
    }

    // 6. Layer gold trees (single combined binary: 0.66s!)
    if tier == Tier::Push || scope.run_layers {
        let mut cmd_args = strs(&[
            "test",
            "--workspace",
            "--test",
            "layers",
            "--",
            "--test-threads",
        ]);
        cmd_args.push(jobs_str.clone());
        if !runner.run_cmd(
            "layer gold trees (layers)",
            cargo,
            &cmd_args,
            &cargo_env,
            true,
        )? {
            failed = true;
        }
    } else {
        runner.skip("layer gold trees", "no layer crate or fixture changes");
    }

    // 7. Diagnostics & pipeline gold suite
    let edits = args.edits.unwrap_or(match tier {
        Tier::Fast => EditScope::Stated,
        Tier::Commit => EditScope::Sample,
        Tier::Push => EditScope::Full,
    });
    let mut diag_env = gold_env;
    diag_env.push(("VLIE_GOLD_EDITS", edits.as_env().to_owned()));
    let diagnostic_runs = match &selected {
        Some(fixtures) if fixtures.is_empty() => vec![],
        Some(_) => vec![None],
        None => scope.diagnostic_runs(tier),
    };
    if diagnostic_runs.is_empty() {
        runner.skip("diagnostics gold", "no diagnostic stage or fixture changes");
    }
    // The diagnostics harness accepts one positional filter per invocation.
    for filter in diagnostic_runs {
        let mut cmd_args = strs(&[
            "test",
            "--workspace",
            "--test",
            "diagnostics",
            "--",
            "--test-threads",
        ]);
        cmd_args.push(jobs_str.clone());
        if let Some(filter) = filter {
            cmd_args.push(filter.to_owned());
        }
        let label = format!(
            "diagnostics gold ({}, edits={})",
            match (&selected, filter) {
                (Some(fixtures), _) => format!("{} fixtures", fixtures.len()),
                (None, filter) => filter.unwrap_or("all").to_owned(),
            },
            edits.as_env()
        );
        if !runner.run_cmd(label, cargo, &cmd_args, &diag_env, true)? {
            failed = true;
        }
    }

    // 8. Push-only parity checks: alloc-stats feature, rustdoc, doctests, vlie binary build
    if tier == Tier::Push {
        if !runner.run_cmd(
            "check (alloc-stats)",
            cargo,
            &strs(&[
                "check",
                "-p",
                "vlied",
                "--all-targets",
                "--features",
                "alloc-stats",
            ]),
            &cargo_env,
            true,
        )? {
            failed = true;
        }
        let doc_env = [
            ("CARGO_BUILD_JOBS", jobs_str),
            ("RUSTDOCFLAGS", "-D warnings".to_owned()),
        ];
        if !runner.run_cmd(
            "rustdoc (-D warnings)",
            cargo,
            &strs(&["doc", "--workspace", "--no-deps"]),
            &doc_env,
            true,
        )? {
            failed = true;
        }
        if !runner.run_cmd(
            "doctests",
            cargo,
            &strs(&["test", "--workspace", "--doc"]),
            &cargo_env,
            true,
        )? {
            failed = true;
        }
        if !runner.run_cmd(
            "build vlie",
            cargo,
            &strs(&["build", "--workspace", "--bin", "vlie", "--bin", "vlied"]),
            &cargo_env,
            true,
        )? {
            failed = true;
        }
    }

    // 9. Dependency policy (when manifests, Cargo.lock, or deny.toml changed)
    if tier != Tier::Fast && scope.run_deny {
        if !runner.run_cmd(
            "cargo deny",
            cargo,
            &strs(&["deny", "check", "advisories", "bans", "licenses", "sources"]),
            &[],
            false,
        )? {
            failed = true;
        }
    } else if tier != Tier::Fast {
        runner.skip("cargo deny", "no Cargo.toml/Cargo.lock/deny.toml changes");
    }

    // 10. Grammars & VS Code extension checks (push tier, when touched)
    if tier == Tier::Push
        && scope.run_grammars
        && !runner.run_cmd(
            "ci:grammars",
            "mise",
            &strs(&["run", "ci:grammars"]),
            &[],
            false,
        )?
    {
        failed = true;
    }
    if tier == Tier::Push
        && scope.run_vscode
        && !runner.run_cmd(
            "ci:vscode",
            "mise",
            &strs(&["run", "ci:vscode"]),
            &[],
            false,
        )?
    {
        failed = true;
    }
    if tier == Tier::Push
        && scope.run_clients
        && !runner.run_cmd(
            "ci:clients",
            "mise",
            &strs(&["run", "ci:clients"]),
            &[],
            false,
        )?
    {
        failed = true;
    }
    if tier == Tier::Push
        && scope.run_vim
        && !runner.run_cmd("ci:vim", "mise", &strs(&["run", "ci:vim"]), &[], false)?
    {
        failed = true;
    }

    // 11. Markdown checks
    if tier == Tier::Push || (tier == Tier::Commit && !scope.changed_markdown.is_empty()) {
        let targets: Vec<String> = if tier == Tier::Push {
            vec!["**/*.md".to_owned()]
        } else {
            scope.changed_markdown
        };
        if !runner.run_cmd(
            "markdownlint-cli2",
            "markdownlint-cli2",
            &targets,
            &[],
            false,
        )? {
            failed = true;
        }
        let mut p_args = vec!["--check".to_owned()];
        p_args.extend(targets);
        if !runner.run_cmd("prettier --check", "prettier", &p_args, &[], false)? {
            failed = true;
        }
    } else {
        runner.skip("markdown checks", "no Markdown changes");
    }

    runner.print_summary(tier, total_started.elapsed());

    // Optional automatic sweep if requested.
    let auto_sweep = args.auto_sweep
        || std::env::var("VLIE_AUTO_SWEEP")
            .ok()
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    if auto_sweep && !args.dry_run {
        let _ = crate::sweep::run(&crate::sweep::SweepArgs::default_auto());
    }

    if failed {
        bail!("one or more verification steps failed");
    }
    Ok(())
}

fn detect_mise_java_home(root: &Path) -> Option<String> {
    let out = mise_where(root, "java")?;
    let path = PathBuf::from(&out);
    path.is_dir().then_some(out)
}

fn detect_mise_kotlin_stdlib(root: &Path) -> Option<String> {
    let home = mise_where(root, "kotlin")?;
    let base = PathBuf::from(home);
    for rel in ["kotlinc/lib/kotlin-stdlib.jar", "lib/kotlin-stdlib.jar"] {
        let candidate = base.join(rel);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    None
}

fn mise_where(root: &Path, tool: &str) -> Option<String> {
    if !tool_on_path("mise") {
        return None;
    }
    let output = Command::new("mise")
        .args(["where", tool])
        .current_dir(root)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let trimmed = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!trimmed.is_empty()).then_some(trimmed)
}

fn strs(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_graph() -> WorkspaceGraph {
        let root = Path::new("/repo");
        let meta = CargoMetadata {
            packages: vec![
                MetaPackage {
                    name: "vlie".into(),
                    manifest_path: root.join("Cargo.toml"),
                    dependencies: vec![],
                    metadata: None,
                },
                MetaPackage {
                    name: "vlie-script".into(),
                    manifest_path: root.join("crates/vlie-script/Cargo.toml"),
                    dependencies: vec![],
                    metadata: None,
                },
                MetaPackage {
                    name: "vlie-ext-abi".into(),
                    manifest_path: root.join("crates/vlie-ext-abi/Cargo.toml"),
                    dependencies: vec![],
                    metadata: None,
                },
                MetaPackage {
                    name: "vlie-wasm".into(),
                    manifest_path: root.join("crates/vlie-wasm/Cargo.toml"),
                    dependencies: vec![MetaDep {
                        name: "vlie-ext-abi".into(),
                    }],
                    metadata: None,
                },
                MetaPackage {
                    name: "vlie-common".into(),
                    manifest_path: root.join("crates/vlie-common/Cargo.toml"),
                    dependencies: vec![],
                    metadata: None,
                },
                MetaPackage {
                    name: "vlie-parser".into(),
                    manifest_path: root.join("crates/vlie-parser/Cargo.toml"),
                    dependencies: vec![MetaDep {
                        name: "vlie-common".into(),
                    }],
                    metadata: None,
                },
                MetaPackage {
                    name: "vlie-def".into(),
                    manifest_path: root.join("crates/vlie-def/Cargo.toml"),
                    dependencies: vec![MetaDep {
                        name: "vlie-parser".into(),
                    }],
                    metadata: None,
                },
                MetaPackage {
                    name: "vlie-lsp".into(),
                    manifest_path: root.join("crates/vlie-lsp/Cargo.toml"),
                    dependencies: vec![MetaDep {
                        name: "vlie-def".into(),
                    }],
                    metadata: None,
                },
                MetaPackage {
                    name: "vlie-xtask".into(),
                    manifest_path: root.join("crates/vlie-xtask/Cargo.toml"),
                    dependencies: vec![],
                    metadata: None,
                },
            ],
        };
        WorkspaceGraph::from_metadata(root, meta)
    }

    #[test]
    fn computes_transitive_reverse_dependencies() {
        let graph = sample_graph();
        let seeds = BTreeSet::from(["vlie-parser".to_owned()]);
        assert_eq!(
            graph.reverse_closure(&seeds),
            BTreeSet::from([
                "vlie-parser".to_owned(),
                "vlie-def".to_owned(),
                "vlie-lsp".to_owned(),
            ])
        );
    }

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
    fn maps_manifest_and_deny_edits_to_cargo_deny() {
        let graph = sample_graph();
        for path in [
            "Cargo.toml",
            "Cargo.lock",
            "deny.toml",
            "crates/vlie-parser/Cargo.toml",
        ] {
            let scope = ChangeScope::classify(&graph, vec![path.to_owned()], true);
            assert!(scope.run_deny, "expected run_deny for {path}");
        }
        let rs_scope = ChangeScope::classify(
            &graph,
            vec!["crates/vlie-parser/src/lib.rs".to_owned()],
            true,
        );
        assert!(!rs_scope.run_deny);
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
    fn maps_grammars_and_vscode_edits_to_editor_checks() {
        let graph = sample_graph();
        let grammar_scope = ChangeScope::classify(
            &graph,
            vec!["grammars/java.tmLanguage.json".to_owned()],
            true,
        );
        assert!(grammar_scope.run_grammars);
        assert!(grammar_scope.run_vscode);

        let vscode_scope =
            ChangeScope::classify(&graph, vec!["editors/vscode/package.json".to_owned()], true);
        assert!(!vscode_scope.run_grammars);
        assert!(vscode_scope.run_vscode);

        let release_scope = ChangeScope::classify(
            &graph,
            vec![".github/workflows/release.yml".to_owned()],
            true,
        );
        assert!(release_scope.run_vscode);
        let release_part = ChangeScope::classify(
            &graph,
            vec![".github/workflows/release-build.yml".to_owned()],
            true,
        );
        assert!(release_part.run_vscode);
        for workflow in [
            ".github/workflows/release-prepare.yml",
            ".github/workflows/release-package.yml",
        ] {
            let scope = ChangeScope::classify(&graph, vec![workflow.to_owned()], true);
            assert!(scope.run_vscode, "{workflow}");
        }
    }

    #[test]
    fn a_workflow_or_fuzz_manifest_edit_alone_selects_the_xtask_tests() {
        let graph = sample_graph();
        for path in [
            ".github/workflows/fuzz.yml",
            ".github/workflows/nightly.yml",
            ".github/workflows/ci.yml",
            ".github/workflows/code-checks.yml",
            ".github/workflows/release.yml",
            "fuzz/Cargo.toml",
        ] {
            let scope = ChangeScope::classify(&graph, vec![path.to_owned()], true);
            assert_eq!(
                scope.changed_crates,
                BTreeSet::from(["vlie-xtask".to_owned()]),
                "{path}"
            );
            assert_eq!(scope.affected_crates, scope.changed_crates, "{path}");
        }
    }

    #[test]
    fn maps_vim_and_contract_edits_to_the_vim_check() {
        let graph = sample_graph();
        let classify = |path: &str| ChangeScope::classify(&graph, vec![path.to_owned()], true);
        for path in [
            "editors/vim/ale/autoload/ale/vlie.vim",
            "editors/vim/coc-vlie/package.json",
            "project/specs/SPC-0886-vim-integration.md",
            ".github/workflows/editors.yml",
            ".github/workflows/editor-vim.yml",
            ".github/workflows/release.yml",
            ".github/workflows/release-prepare.yml",
            ".github/workflows/release-package.yml",
            ".github/workflows/release-publish.yml",
        ] {
            assert!(classify(path).run_vim, "{path}");
        }
        assert!(!classify("crates/vlie-lsp/src/server.rs").run_vim);
        assert!(!classify("editors/vscode/package.json").run_vim);
    }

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
}
