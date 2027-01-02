// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use clap::Parser;
use vlie_test_mocks::xtask_external::ScriptedCalls;
use vlie_xtask_verify::verify::VerifyArgs;
use vlie_xtask_verify::verify::plan::{Environment, GoldSelection, Plan, Step};
use vlie_xtask_verify::verify::scope::{ChangeScope, Tier};

use super::graph::cases::sample_graph_with_suite;

#[derive(Parser)]
struct Cli {
    #[command(flatten)]
    args: VerifyArgs,
}

fn parse(options: &[&str]) -> VerifyArgs {
    Cli::parse_from(std::iter::once("verify").chain(options.iter().copied())).args
}

fn environment(nextest: bool) -> Environment<'static> {
    Environment {
        jobs: 3,
        commands_available: true,
        has_nextest: nextest,
        java_home: Some("/java"),
        kotlin_stdlib: Some("/kotlin.jar"),
        gold: None,
    }
}

#[derive(Debug)]
struct Command {
    program: String,
    args: Vec<String>,
    env: BTreeMap<&'static str, String>,
    slot: bool,
}

#[derive(Debug, Default)]
struct Report {
    order: Vec<String>,
    commands: BTreeMap<String, Command>,
    skipped: BTreeMap<String, &'static str>,
}

fn capture(
    options: &[&str],
    paths: &[&str],
    git_available: bool,
    environment: &Environment<'_>,
) -> Report {
    let graph = sample_graph_with_suite();
    let mut scope = ChangeScope::classify(
        &graph,
        paths.iter().map(|path| (*path).to_owned()).collect(),
        git_available,
    );
    let args = parse(options);
    if args.tier().unwrap() != Tier::Fast {
        scope.widen(&graph);
    }
    let plan = Plan::build(&args, &scope, &graph, environment).unwrap();
    let mut report = Report::default();
    let passed = plan
        .execute(|step| {
            match step {
                Step::Command {
                    name,
                    program,
                    args,
                    env,
                    needs_build_slot,
                } => {
                    report.order.push(name.clone());
                    assert!(
                        report
                            .commands
                            .insert(
                                name.clone(),
                                Command {
                                    program: program.clone(),
                                    args: args.clone(),
                                    env: env.iter().cloned().collect(),
                                    slot: *needs_build_slot
                                }
                            )
                            .is_none()
                    );
                }
                Step::Skip { name, reason } => {
                    report.order.push(name.clone());
                    assert!(report.skipped.insert(name.clone(), *reason).is_none());
                }
            }
            Ok(true)
        })
        .unwrap();
    assert!(passed);
    report
}

#[test]
fn invalid_tier_options_are_refused_before_any_step() {
    assert!(Cli::try_parse_from(["verify", "--fast", "--push"]).is_err());
    assert!(
        parse(&["--no-clippy"])
            .tier()
            .unwrap_err()
            .to_string()
            .contains("only allowed with --fast")
    );
    assert!(parse(&["--push", "--edits", "sample"]).tier().is_err());
    assert!(parse(&["--push", "--edits", "none"]).tier().is_err());
    assert_eq!(
        parse(&["--push", "--edits", "full"]).tier().unwrap(),
        Tier::Push
    );
    assert_eq!(
        parse(&["--fast", "--no-clippy"]).tier().unwrap(),
        Tier::Fast
    );
    assert_eq!(parse(&[]).tier().unwrap(), Tier::Commit);
}

#[test]
fn fast_tier_without_changes_has_only_skipped_steps() {
    let fixtures = BTreeSet::new();
    let mut environment = environment(true);
    environment.gold = Some(GoldSelection {
        fixtures: &fixtures,
        list: Path::new("gold-list"),
    });
    let report = capture(&["--fast"], &[], true, &environment);
    assert!(report.commands.is_empty());
    assert_eq!(
        report.order,
        [
            "fmt-check",
            "codegen-check",
            "clippy",
            "crate tests",
            "testsuite meta",
            "layer gold trees",
            "command gold fixtures",
            "diagnostics gold",
            "markdown checks"
        ]
    );
    assert_eq!(report.skipped["fmt-check"], "skipped in --fast");
    assert_eq!(report.skipped["clippy"], "no Rust crate changes");
    assert_eq!(report.skipped["crate tests"], "no workspace crate changes");
}

#[test]
fn command_gold_runs_for_its_fixture_with_its_own_environment() {
    let fixtures = BTreeSet::new();
    let mut environment = environment(true);
    environment.gold = Some(GoldSelection {
        fixtures: &fixtures,
        list: Path::new("gold-list"),
    });
    let path = "tests/commands/check/example.json";
    let report = capture(&["--fast"], &[path], true, &environment);
    let command = &report.commands["command gold fixtures (commands)"];
    assert_eq!(command.args, ["test", "--workspace", "--test", "commands"]);
    assert!(command.slot);
    assert!(!command.env.contains_key("VLIE_GOLD_ONLY"));
    assert!(!command.env.contains_key("VLIE_GOLD_EDITS"));
    assert!(report.skipped.contains_key("diagnostics gold"));
    environment.commands_available = false;
    let report = capture(&["--fast"], &[path], true, &environment);
    assert!(report.skipped.contains_key("command gold fixtures"));
}

#[test]
fn fast_tier_fallback_runs_only_changed_crates_and_selected_gold() {
    let fixtures = BTreeSet::from(["tests/diagnostics/java/01-syntax/A.java".to_owned()]);
    let mut environment = environment(false);
    environment.gold = Some(GoldSelection {
        fixtures: &fixtures,
        list: Path::new("gold-list"),
    });
    let report = capture(
        &["--fast", "--no-clippy", "--edits", "none"],
        &["crates/syntax/vlie-parse-queries/src/grammar/java.ungram"],
        true,
        &environment,
    );
    assert_eq!(report.skipped["clippy"], "--no-clippy");
    let cargo = &report.commands["crate tests (cargo test)"];
    assert_eq!(
        cargo.args,
        [
            "test",
            "--tests",
            "-p",
            "vlie-parse-queries",
            "--",
            "--test-threads",
            "3"
        ]
    );
    assert!(cargo.slot);
    assert_eq!(cargo.env["CARGO_BUILD_JOBS"], "3");
    assert_eq!(cargo.env["JAVA_HOME"], "/java");
    assert_eq!(cargo.env["KOTLIN_STDLIB"], "/kotlin.jar");
    let diagnostics = &report.commands["diagnostics gold (1 fixtures, edits=none)"];
    assert_eq!(
        diagnostics.args,
        [
            "test",
            "--workspace",
            "--test",
            "diagnostics",
            "--",
            "--test-threads",
            "3"
        ]
    );
    assert_eq!(diagnostics.env["VLIE_GOLD_EDITS"], "none");
    assert_eq!(diagnostics.env["VLIE_GOLD_ONLY"], "gold-list");
    assert!(
        !report.commands["layer gold trees (layers)"]
            .env
            .contains_key("VLIE_GOLD_ONLY")
    );
    assert!(report.commands.contains_key("codegen-check"));
    assert!(!report.commands.contains_key("license-headers"));
}

#[test]
fn fast_nextest_uses_changed_packages_and_clippy_scope() {
    let report = capture(
        &["--fast"],
        &["crates/tools/vlie-xtask/src/lib.rs"],
        true,
        &environment(true),
    );
    assert_eq!(
        report.commands["crate tests (changed nextest)"].args,
        ["nextest", "run", "--test-threads", "3", "-p", "vlie-xtask"]
    );
    assert_eq!(
        report.commands["clippy (changed)"].args,
        [
            "clippy",
            "--all-targets",
            "-p",
            "vlie-xtask",
            "--",
            "-D",
            "warnings"
        ]
    );
    assert!(report.skipped.contains_key("diagnostics gold"));
}

#[test]
fn unavailable_git_selects_the_workspace_and_gold_trees_even_in_fast_tier() {
    let report = capture(&["--fast"], &[], false, &environment(true));
    assert_eq!(
        report.commands["crate tests (workspace nextest)"].args,
        ["nextest", "run", "--test-threads", "3", "--workspace"]
    );
    assert_eq!(
        report.skipped["testsuite meta"],
        "part of the workspace tests"
    );
    assert_eq!(
        report.commands["diagnostics gold (all, edits=stated)"].env["VLIE_GOLD_EDITS"],
        "stated"
    );
    assert!(report.commands.contains_key("layer gold trees (layers)"));
    assert!(report.commands.contains_key("clippy (workspace)"));
}

#[test]
fn commit_tier_checks_changed_markdown_and_dependency_policy_without_push_only_steps() {
    let report = capture(&[], &["Cargo.lock", "README.md"], true, &environment(false));
    assert_eq!(
        report.commands["fmt-check"].args,
        ["fmt", "--all", "--", "--check"]
    );
    assert!(!report.commands["fmt-check"].slot);
    assert_eq!(
        report.commands["clippy (workspace)"].args,
        [
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings"
        ]
    );
    assert_eq!(
        report.commands["crate tests (cargo test)"].args,
        [
            "test",
            "--tests",
            "--workspace",
            "--exclude",
            "vlie-testsuite",
            "--",
            "--test-threads",
            "3"
        ]
    );
    assert_eq!(report.commands["markdownlint-cli2"].args, ["README.md"]);
    assert_eq!(
        report.commands["prettier --check"].args,
        ["--check", "README.md"]
    );
    assert_eq!(
        report.commands["cargo deny"].args,
        ["deny", "check", "advisories", "bans", "licenses", "sources"]
    );
    assert!(report.commands["cargo deny"].env.is_empty());
    assert_eq!(
        report.commands["diagnostics gold (all, edits=sample)"].env["VLIE_GOLD_EDITS"],
        "sample"
    );
    assert!(report.commands.contains_key("license-headers"));
    assert!(report.commands.contains_key("check-python"));
    assert!(
        report
            .commands
            .contains_key("testsuite meta (record and execution counters)")
    );
    assert!(!report.commands.contains_key("rustdoc (-D warnings)"));
}

#[test]
fn commit_tier_without_dependency_or_markdown_changes_skips_both() {
    let report = capture(
        &[],
        &["crates/tools/vlie-xtask/src/lib.rs"],
        true,
        &environment(true),
    );
    assert!(report.skipped.contains_key("cargo deny"));
    assert!(report.skipped.contains_key("markdown checks"));
    assert_eq!(
        report.commands["crate tests (rdeps nextest)"].args,
        ["nextest", "run", "--test-threads", "3", "-p", "vlie-xtask"]
    );
}

#[test]
fn push_tier_runs_parity_and_each_affected_editor_task_in_order() {
    let report = capture(
        &["--push"],
        &[
            "grammars/tree-sitter/pins.toml",
            "editors/vim/file",
            "editors/vscode/file",
            "Cargo.toml",
        ],
        true,
        &environment(true),
    );
    assert_eq!(
        report.commands["workspace tests (nextest)"].args,
        [
            "nextest",
            "run",
            "--workspace",
            "--no-fail-fast",
            "--test-threads",
            "3"
        ]
    );
    assert_eq!(
        report.skipped["testsuite meta"],
        "part of the workspace tests"
    );
    assert_eq!(
        report.commands["diagnostics gold (all, edits=full)"].env["VLIE_GOLD_EDITS"],
        "full"
    );
    assert_eq!(
        report.commands["check (alloc-stats)"].args,
        [
            "check",
            "-p",
            "vlied",
            "--all-targets",
            "--features",
            "alloc-stats"
        ]
    );
    assert_eq!(
        report.commands["rustdoc (-D warnings)"].env,
        BTreeMap::from([
            ("CARGO_BUILD_JOBS", "3".to_owned()),
            ("RUSTDOCFLAGS", "-D warnings".to_owned())
        ])
    );
    assert_eq!(
        report.commands["doctests"].args,
        ["test", "--workspace", "--doc"]
    );
    assert_eq!(
        report.commands["build vlie"].args,
        ["build", "--workspace", "--bin", "vlie", "--bin", "vlied"]
    );
    assert_eq!(report.commands["ci:grammars"].program, "mise");
    assert_eq!(report.commands["ci:grammars"].args, ["run", "ci:grammars"]);
    for task in ["ci:clients", "ci:vim", "ci:vscode", "ci:zed"] {
        assert_eq!(report.commands[task].args, ["run", task]);
    }
    let tail = &report.order[report.order.len() - 7..];
    assert_eq!(
        tail,
        [
            "ci:grammars",
            "ci:clients",
            "ci:vim",
            "ci:vscode",
            "ci:zed",
            "markdownlint-cli2",
            "prettier --check"
        ]
    );
    assert_eq!(report.commands["markdownlint-cli2"].args, ["**/*.md"]);
    assert_eq!(
        report.commands["prettier --check"].args,
        ["--check", "**/*.md"]
    );
}

#[test]
fn failed_checks_continue_but_a_process_error_stops_execution() {
    let graph = sample_graph_with_suite();
    let scope = ChangeScope::classify(
        &graph,
        vec!["crates/tools/vlie-xtask/src/lib.rs".to_owned()],
        true,
    );
    let plan = Plan::build(&parse(&[]), &scope, &graph, &environment(true)).unwrap();
    let mut outcomes =
        ScriptedCalls::new([false, true, true, true, true, true].map(Ok::<_, anyhow::Error>));
    assert!(
        !plan
            .execute(|step| match step {
                Step::Command { name, .. } => outcomes.call(name.clone()).unwrap(),
                Step::Skip { .. } => Ok(true),
            })
            .unwrap()
    );
    assert_eq!(
        outcomes.calls(),
        [
            "fmt-check",
            "license-headers",
            "check-python",
            "codegen-check",
            "clippy (workspace)",
            "crate tests (rdeps nextest)"
        ]
    );
    let mut outcomes = ScriptedCalls::new([Ok(true), Err(anyhow::anyhow!("executor unavailable"))]);
    assert_eq!(
        plan.execute(|step| match step {
            Step::Command { name, .. } => outcomes.call(name.clone()).unwrap(),
            Step::Skip { .. } => Ok(true),
        })
        .unwrap_err()
        .to_string(),
        "executor unavailable"
    );
    assert_eq!(outcomes.calls(), ["fmt-check", "license-headers"]);
}

#[test]
fn explicit_gold_selection_cannot_narrow_an_unscoped_or_push_run() {
    let graph = sample_graph_with_suite();
    let fixtures = BTreeSet::from(["fixture.java".to_owned()]);
    let mut environment = environment(true);
    environment.gold = Some(GoldSelection {
        fixtures: &fixtures,
        list: Path::new("gold-list"),
    });
    let scoped = ChangeScope::classify(&graph, Vec::new(), true);
    assert!(Plan::build(&parse(&["--push"]), &scoped, &graph, &environment).is_err());
    assert!(Plan::build(&parse(&[]), &scoped, &graph, &environment).is_err());
    let unknown = ChangeScope::classify(&graph, Vec::new(), false);
    assert!(Plan::build(&parse(&["--fast"]), &unknown, &graph, &environment).is_err());
}
