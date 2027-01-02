// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask verify`: fast, tiered, multi-agent-aware local verification
//! loop.
//!
//! Replaces the old workflow that deferred full test and gold runs to CI with
//! three explicit local tiers coordinated by [`vlie_xtask_core::slots::AgentBudget`]:
//!
//! - `--fast`: inner loop for active edits (changed crates, the gold fixtures
//!   `selection` picks for the change, `VLIE_GOLD_EDITS=stated`,
//!   `vlie-testsuite` meta checks when analysis/diagnostics changed).
//! - default: commit gate (`fmt`, `codegen --check`, workspace `clippy`, the
//!   tests of every crate that depends on a changed one or reads a changed
//!   file (`inputs`), `vlie-testsuite` meta + `layers`, affected gold themes
//!   with `VLIE_GOLD_EDITS=sample`, `cargo deny` when dependencies changed,
//!   changed Markdown checks).
//! - `--push`: full local pre-push gate with CI parity (`fmt`, `codegen
//!   --check`, workspace `clippy`, `alloc-stats` feature check, full workspace
//!   tests, full `layers`, full `diagnostics` + `pipeline` + `edit::`,
//!   `doc -D warnings`, doctests, `vlie` binary build, `cargo deny` when
//!   dependencies changed, the grammar and editor `ci:*` tasks when changed,
//!   and Markdown checks).

use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use clap::{Args, ValueEnum};
use tempfile::NamedTempFile;

use self::changes::rust_diff;
use self::graph::WorkspaceGraph;
use self::runner::{Runner, tool_on_path};
use self::scope::{ChangeScope, Editor, Tier};
use vlie_xtask_core::slots::AgentBudget;
use vlie_xtask_core::sweep;
use vlie_xtask_core::sweep::SweepArgs;
use vlie_xtask_core::workspace::workspace_root;

pub mod changes;
pub mod coverage_plan;
pub mod graph;
mod inputs;
pub mod jobs;
pub mod plan;
pub mod runner;
pub mod scope;
pub mod selection;
pub mod toolchains;

/// The crate of the gold runners and the record checks, which `verify` runs in
/// steps of their own.
pub const TESTSUITE: &str = "vlie-testsuite";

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
pub struct VerifyArgs {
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
    /// Remove the build variants in `target/` no build has used for a day
    /// afterwards, as `cargo xtask sweep` does. `VLIE_AUTO_SWEEP=1` does the
    /// same.
    #[arg(long)]
    auto_sweep: bool,
}

/// The selected fixtures' paths in a temporary file, for `VLIE_GOLD_ONLY`.
fn selection_file(fixtures: &BTreeSet<String>) -> Result<NamedTempFile> {
    let mut file = NamedTempFile::with_prefix("vlie-gold-only-")
        .context("creating the list of selected fixtures")?;
    for path in fixtures {
        writeln!(file, "{path}").context("writing the list of selected fixtures")?;
    }
    Ok(file)
}

/// The tools a `tier` run over `scope` applies and `has_tool` cannot find.
///
/// A check that applies is never skipped for want of its tool: the run fails
/// before any step. A check that doesn't apply is skipped, tool or no tool.
/// `--fast` needs nothing beyond Cargo, falling back to `cargo test` without
/// nextest.
pub fn missing_tools(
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
            push && (scope.run_grammars || !scope.editors.is_empty()),
        ),
        ("markdownlint-cli2", markdown),
        ("prettier", markdown),
    ]
    .into_iter()
    .filter_map(|(tool, needed)| (needed && !has_tool(tool)).then_some(tool))
    .collect()
}

impl VerifyArgs {
    /// Determines the requested local verification tier and validates its options.
    ///
    /// # Errors
    /// Refuses `--no-clippy` outside the fast tier or a non-full edit policy
    /// in the push tier.
    pub fn tier(&self) -> Result<Tier> {
        let tier = if self.push {
            Tier::Push
        } else if self.fast {
            Tier::Fast
        } else {
            Tier::Commit
        };
        if self.no_clippy && tier != Tier::Fast {
            bail!("--no-clippy is only allowed with --fast");
        }
        if tier == Tier::Push && self.edits.is_some_and(|edits| edits != EditScope::Full) {
            bail!("--push requires full gold edit coverage");
        }
        Ok(tier)
    }
}

/// Runs the tiered local verification suite.
pub fn run(args: &VerifyArgs) -> Result<()> {
    let total_started = Instant::now();
    let tier = args.tier()?;

    let root = workspace_root()?;
    let budget = AgentBudget::acquire(args.jobs)?;
    let graph = WorkspaceGraph::load(&root)?.with_inputs(&root)?;
    let mut scope = ChangeScope::detect(&root, &graph, args.base.as_deref())?;
    if tier != Tier::Fast {
        scope.widen(&graph);
    }
    scope
        .changed_markdown
        .retain(|file| root.join(file).is_file());
    let tools = toolchains::Toolchains::discover(
        &vlie_xtask_core::filesystem::OsFiles,
        &toolchains::Existing {
            java_home: std::env::var_os("JAVA_HOME").is_some(),
            kotlin_stdlib: std::env::var_os("KOTLIN_STDLIB").is_some(),
        },
        |tool| mise_where(&root, tool),
    );

    let _ = writeln!(
        std::io::stdout(),
        "vlie verify: tier={} | active_agents={} | jobs={}/{} | changed_files={} | changed_crates={:?}",
        tier.label(),
        budget.active_agents,
        budget.jobs,
        budget.total_cpus,
        scope.files.len(),
        scope.changed_crates
    );
    if !scope.git_available {
        let _ = writeln!(
            std::io::stdout(),
            "  note: Git change scope unavailable; running all applicable checks"
        );
    }

    if !args.dry_run {
        let missing = missing_tools(tier, &scope, tool_on_path);
        if !missing.is_empty() {
            bail!(
                "required verification tools missing from PATH: {}",
                missing.join(", ")
            );
        }
    }
    // The gold fixtures the inner loop runs; `None` runs all of them.
    let selected = if tier == Tier::Fast && scope.git_available {
        let diff = rust_diff(&root, args.base.as_deref());
        Some(selection::select(&root, &scope, &diff)?)
    } else {
        None
    };
    let selected_file = selected.as_ref().map(selection_file).transpose()?;
    let environment = plan::Environment {
        jobs: budget.jobs,
        commands_available: root.join("tests/commands").is_dir(),
        has_nextest: tool_on_path("cargo-nextest"),
        java_home: tools.java_home.as_deref(),
        kotlin_stdlib: tools.kotlin_stdlib.as_deref(),
        gold: selected
            .as_ref()
            .zip(selected_file.as_ref())
            .map(|(fixtures, file)| plan::GoldSelection {
                fixtures,
                list: file.path(),
            }),
    };
    let plan = plan::Plan::build(args, &scope, &graph, &environment)?;
    let mut runner = Runner::new(&root, &budget, args.dry_run);
    let passed = plan.execute(|step| runner.execute(step))?;
    runner.print_summary(tier, total_started.elapsed());

    // Optional automatic sweep if requested.
    let auto_sweep = args.auto_sweep
        || std::env::var("VLIE_AUTO_SWEEP")
            .ok()
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    if auto_sweep && !args.dry_run {
        // The checks decide the result, and a sweep only frees space.
        if let Err(error) = sweep::run(&SweepArgs::default_auto()) {
            let _ = writeln!(
                std::io::stderr(),
                "warning: sweeping the build directory failed: {error:#}"
            );
        }
    }

    if !passed {
        bail!("one or more verification steps failed");
    }
    Ok(())
}

/// The arguments of `cargo` that run the tests of `crates` without nextest.
pub fn cargo_test_args(scope: &ChangeScope, crates: &BTreeSet<String>, jobs: &str) -> Vec<String> {
    let mut args = strs(&["test", "--tests"]);
    if scope.run_all_crates {
        args.extend(strs(&["--workspace", "--exclude", TESTSUITE]));
    } else {
        for krate in crates {
            args.extend(strs(&["-p", krate]));
        }
    }
    args.extend(strs(&["--", "--test-threads", jobs]));
    args
}

/// The arguments of `cargo` that run the tests of [`TESTSUITE`] besides the
/// gold runners.
///
/// # Errors
/// Refuses an empty meta test target list, which would otherwise let Cargo
/// run unrelated tests.
pub fn testsuite_args(graph: &WorkspaceGraph, jobs: &str) -> Result<Vec<String>> {
    anyhow::ensure!(
        !graph.testsuite_tests.is_empty(),
        "the testsuite has no meta test targets"
    );
    let mut args = strs(&["test", "-p", TESTSUITE]);
    for test in &graph.testsuite_tests {
        args.extend(strs(&["--test", test]));
    }
    args.extend(strs(&["--", "--test-threads", jobs]));
    Ok(args)
}

/// The `mise` tasks that check `editors`. The thin clients share one.
pub fn editor_tasks(editors: &BTreeSet<Editor>) -> BTreeSet<&'static str> {
    editors
        .iter()
        .map(|editor| match editor {
            Editor::Vscode => "ci:vscode",
            Editor::Vim => "ci:vim",
            Editor::Zed => "ci:zed",
            Editor::Neovim | Editor::Emacs | Editor::Helix | Editor::Sublime => "ci:clients",
        })
        .collect()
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
    let trimmed = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (!trimmed.is_empty()).then_some(trimmed)
}

fn strs(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}
