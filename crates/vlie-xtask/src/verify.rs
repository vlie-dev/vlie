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
//!   dependencies changed, the grammar and editor `ci:*` tasks when changed,
//!   and Markdown checks).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::{Args, ValueEnum};

use self::changes::rust_diff;
use self::graph::WorkspaceGraph;
use self::scope::{ChangeScope, Editor, Tier};
use crate::slots::AgentBudget;
use crate::workspace::workspace_root;

mod archives;
mod changes;
pub(crate) mod graph;
pub(crate) mod jobs;
pub(crate) mod scope;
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
            push && (scope.run_grammars || !scope.editors.is_empty()),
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
    if tier == Tier::Push {
        for task in editor_tasks(&scope.editors) {
            if !runner.run_cmd(task, "mise", &strs(&["run", task]), &[], false)? {
                failed = true;
            }
        }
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

/// The `mise` tasks that check `editors`. The thin clients share one.
fn editor_tasks(editors: &BTreeSet<Editor>) -> BTreeSet<&'static str> {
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
}
