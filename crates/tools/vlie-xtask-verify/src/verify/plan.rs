// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The ordered local verification steps, using only the classified change
//! and the runtime capabilities available to the invoking process.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::Result;

use super::graph::WorkspaceGraph;
use super::scope::{ChangeScope, Tier};
use super::{EditScope, VerifyArgs, cargo_test_args, editor_tasks, strs, testsuite_args};

/// The selected diagnostic fixtures and their materialized list file.
pub struct GoldSelection<'a> {
    /// Fixture names selected from the current change.
    pub fixtures: &'a BTreeSet<String>,
    /// The file that communicates that selection to the gold runner.
    pub list: &'a Path,
}

/// Runtime information needed to plan commands without opening a process.
pub struct Environment<'a> {
    /// Available parallel build and test jobs.
    pub jobs: usize,
    /// Whether the checkout contains the command gold fixture tree.
    pub commands_available: bool,
    /// Whether `cargo nextest` is available.
    pub has_nextest: bool,
    /// Detected Java installation to use when the caller supplied none.
    pub java_home: Option<&'a str>,
    /// Detected Kotlin stdlib to use when the caller supplied none.
    pub kotlin_stdlib: Option<&'a str>,
    /// Explicit gold fixture selection in the fast tier, if present.
    pub gold: Option<GoldSelection<'a>>,
}

/// One step of the local verification plan.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// A check that applies, with all command options resolved.
    Command {
        /// Label shown in the verification progress and summary.
        name: String,
        /// Executable to launch.
        program: String,
        /// Command arguments, each as a separate value.
        args: Vec<String>,
        /// Environment overrides for the process.
        env: Vec<(&'static str, String)>,
        /// Whether the process needs a build lease.
        needs_build_slot: bool,
    },
    /// A check that does not apply to the requested verification tier.
    Skip {
        /// Label shown in the summary.
        name: String,
        /// Why the step is skipped.
        reason: &'static str,
    },
}

/// The resolved, ordered checks for one invocation of `verify`.
pub struct Plan {
    steps: Vec<Step>,
}

struct Steps {
    plan: Plan,
    jobs: String,
    cargo_env: Vec<(&'static str, String)>,
}

impl Plan {
    /// Resolves the verification steps without running them or probing the
    /// environment. The caller provides the current scope and its runtime
    /// capabilities.
    ///
    /// # Errors
    /// Returns an error if the requested verification options conflict.
    pub fn build(
        args: &VerifyArgs,
        scope: &ChangeScope,
        graph: &WorkspaceGraph,
        environment: &Environment<'_>,
    ) -> Result<Self> {
        let tier = args.tier()?;
        anyhow::ensure!(
            environment.gold.is_none() || (tier == Tier::Fast && scope.git_available),
            "explicit gold selection requires a fast run with known Git changes"
        );
        let jobs = environment.jobs.to_string();
        let mut cargo_env = vec![("CARGO_BUILD_JOBS", jobs.clone())];
        for (name, value) in [
            ("JAVA_HOME", environment.java_home),
            ("KOTLIN_STDLIB", environment.kotlin_stdlib),
        ] {
            if let Some(value) = value {
                cargo_env.push((name, value.to_owned()));
            }
        }
        let mut steps = Steps {
            plan: Self { steps: Vec::new() },
            jobs,
            cargo_env,
        };
        steps.static_checks(tier, args, scope);
        steps.crate_tests(tier, scope, graph, environment.has_nextest)?;
        steps.gold(tier, args, scope, environment);
        steps.parity(tier, scope);
        steps.markdown(tier, scope);
        Ok(steps.plan)
    }

    /// Visits every planned step in order. A check that returns `false` marks
    /// the run failed, while the remaining applicable checks still execute.
    ///
    /// # Errors
    /// Propagates an executor error, such as a failure to start a process.
    /// A completed plan returns whether every applicable check passed.
    pub fn execute(&self, mut execute: impl FnMut(&Step) -> Result<bool>) -> Result<bool> {
        let mut failed = false;
        for step in &self.steps {
            failed |= !execute(step)?;
        }
        Ok(!failed)
    }
}

impl Steps {
    fn command(
        &mut self,
        name: impl Into<String>,
        program: &str,
        args: Vec<String>,
        env: Vec<(&'static str, String)>,
        needs_build_slot: bool,
    ) {
        self.plan.steps.push(Step::Command {
            name: name.into(),
            program: program.to_owned(),
            args,
            env,
            needs_build_slot,
        });
    }

    fn cargo(&mut self, name: impl Into<String>, args: Vec<String>, needs_build_slot: bool) {
        // Each command owns its environment so the executor and the dry-run
        // display see the same resolved plan.
        let env = self.cargo_env.clone();
        self.command(name, env!("CARGO"), args, env, needs_build_slot);
    }

    fn skip(&mut self, name: &str, reason: &'static str) {
        self.plan.steps.push(Step::Skip {
            name: name.to_owned(),
            reason,
        });
    }

    fn static_checks(&mut self, tier: Tier, args: &VerifyArgs, scope: &ChangeScope) {
        if tier == Tier::Fast {
            self.skip("fmt-check", "skipped in --fast");
        } else {
            self.command(
                "fmt-check",
                env!("CARGO"),
                strs(&["fmt", "--all", "--", "--check"]),
                Vec::new(),
                false,
            );
            self.cargo(
                "license-headers",
                strs(&["xtask", "license-headers"]),
                false,
            );
            self.cargo("check-python", strs(&["xtask", "check-python"]), false);
        }
        if tier != Tier::Fast || scope.run_codegen {
            self.cargo(
                "codegen-check",
                strs(&["xtask", "codegen", "--check"]),
                false,
            );
        } else {
            self.skip("codegen-check", "no grammar/syntax_kind changes");
        }
        if tier == Tier::Fast && args.no_clippy {
            self.skip("clippy", "--no-clippy");
        } else if tier == Tier::Fast && !scope.run_all_crates {
            if scope.changed_crates.is_empty() {
                self.skip("clippy", "no Rust crate changes");
            } else {
                let mut cmd_args = strs(&["clippy", "--all-targets"]);
                for pkg in &scope.changed_crates {
                    cmd_args.extend(strs(&["-p", pkg]));
                }
                cmd_args.extend(strs(&["--", "-D", "warnings"]));
                self.cargo("clippy (changed)", cmd_args, true);
            }
        } else {
            self.cargo(
                "clippy (workspace)",
                strs(&[
                    "clippy",
                    "--workspace",
                    "--all-targets",
                    "--",
                    "-D",
                    "warnings",
                ]),
                true,
            );
        }
    }

    fn crate_tests(
        &mut self,
        tier: Tier,
        scope: &ChangeScope,
        graph: &WorkspaceGraph,
        nextest: bool,
    ) -> Result<()> {
        if tier == Tier::Push {
            self.cargo(
                "workspace tests (nextest)",
                strs(&[
                    "nextest",
                    "run",
                    "--workspace",
                    "--no-fail-fast",
                    "--test-threads",
                    &self.jobs,
                ]),
                true,
            );
        } else {
            let run_crates = scope.test_crates(tier);
            if run_crates.is_empty() && !scope.run_all_crates {
                self.skip("crate tests", "no workspace crate changes");
            } else if nextest {
                let mut cmd_args = strs(&["nextest", "run", "--test-threads", &self.jobs]);
                let label = if scope.run_all_crates {
                    cmd_args.push("--workspace".to_owned());
                    "crate tests (workspace nextest)"
                } else {
                    for pkg in &run_crates {
                        cmd_args.extend(strs(&["-p", pkg]));
                    }
                    if tier == Tier::Fast {
                        "crate tests (changed nextest)"
                    } else {
                        "crate tests (rdeps nextest)"
                    }
                };
                self.cargo(label, cmd_args, true);
            } else {
                self.cargo(
                    "crate tests (cargo test)",
                    cargo_test_args(scope, &run_crates, &self.jobs),
                    true,
                );
            }
        }
        let whole_workspace = tier == Tier::Push || scope.run_all_crates;
        if nextest && whole_workspace {
            self.skip("testsuite meta", "part of the workspace tests");
        } else if whole_workspace || scope.run_meta_testsuite {
            self.cargo(
                "testsuite meta (record and execution counters)",
                testsuite_args(graph, &self.jobs)?,
                true,
            );
        } else {
            self.skip("testsuite meta", "no analysis/spec/diagnostic changes");
        }
        Ok(())
    }

    fn gold(
        &mut self,
        tier: Tier,
        args: &VerifyArgs,
        scope: &ChangeScope,
        environment: &Environment<'_>,
    ) {
        let selected = environment.gold.as_ref();
        if tier == Tier::Push || scope.run_layers {
            self.cargo(
                "layer gold trees (layers)",
                strs(&[
                    "test",
                    "--workspace",
                    "--test",
                    "layers",
                    "--",
                    "--test-threads",
                    &self.jobs,
                ]),
                true,
            );
        } else {
            self.skip("layer gold trees", "no layer crate or fixture changes");
        }
        if environment.commands_available
            && (tier == Tier::Push || scope.run_all_crates || scope.run_commands)
        {
            self.cargo(
                "command gold fixtures (commands)",
                strs(&["test", "--workspace", "--test", "commands"]),
                true,
            );
        } else {
            self.skip(
                "command gold fixtures",
                "no command crate or fixture changes",
            );
        }
        let edits = args.edits.unwrap_or(match tier {
            Tier::Fast => EditScope::Stated,
            Tier::Commit => EditScope::Sample,
            Tier::Push => EditScope::Full,
        });
        let diagnostic_runs = match selected {
            Some(gold) if gold.fixtures.is_empty() => Vec::new(),
            Some(_) => vec![None],
            None => scope.diagnostic_runs(tier),
        };
        if diagnostic_runs.is_empty() {
            self.skip("diagnostics gold", "no diagnostic stage or fixture changes");
        }
        let mut env = self.cargo_env.clone();
        if let Some(gold) = selected {
            env.push(("VLIE_GOLD_ONLY", gold.list.to_string_lossy().into_owned()));
        }
        env.push(("VLIE_GOLD_EDITS", edits.as_env().to_owned()));
        for filter in diagnostic_runs {
            let mut cmd_args = strs(&[
                "test",
                "--workspace",
                "--test",
                "diagnostics",
                "--",
                "--test-threads",
                &self.jobs,
            ]);
            if let Some(filter) = filter {
                cmd_args.push(filter.to_owned());
            }
            let label = format!(
                "diagnostics gold ({}, edits={})",
                match selected {
                    Some(gold) => format!("{} fixtures", gold.fixtures.len()),
                    None => filter.unwrap_or("all").to_owned(),
                },
                edits.as_env()
            );
            // Every independent theme receives the same gold environment.
            self.command(label, env!("CARGO"), cmd_args, env.clone(), true);
        }
    }

    fn parity(&mut self, tier: Tier, scope: &ChangeScope) {
        if tier == Tier::Push {
            self.cargo(
                "check (alloc-stats)",
                strs(&[
                    "check",
                    "-p",
                    "vlied",
                    "--all-targets",
                    "--features",
                    "alloc-stats",
                ]),
                true,
            );
            self.command(
                "rustdoc (-D warnings)",
                env!("CARGO"),
                strs(&["doc", "--workspace", "--no-deps", "--keep-going"]),
                vec![
                    ("CARGO_BUILD_JOBS", self.jobs.clone()),
                    ("RUSTDOCFLAGS", "-D warnings".to_owned()),
                ],
                true,
            );
            self.cargo("doctests", strs(&["test", "--workspace", "--doc"]), true);
            self.cargo(
                "build vlie",
                strs(&["build", "--workspace", "--bin", "vlie", "--bin", "vlied"]),
                true,
            );
        }
        if tier != Tier::Fast && scope.run_deny {
            self.command(
                "cargo deny",
                env!("CARGO"),
                strs(&["deny", "check", "advisories", "bans", "licenses", "sources"]),
                Vec::new(),
                false,
            );
        } else if tier != Tier::Fast {
            self.skip("cargo deny", "no Cargo.toml/Cargo.lock/deny.toml changes");
        }
        if tier == Tier::Push {
            if scope.run_grammars {
                self.command(
                    "ci:grammars",
                    "mise",
                    strs(&["run", "ci:grammars"]),
                    Vec::new(),
                    false,
                );
            }
            for task in editor_tasks(&scope.editors) {
                self.command(task, "mise", strs(&["run", task]), Vec::new(), false);
            }
        }
    }

    fn markdown(&mut self, tier: Tier, scope: &ChangeScope) {
        if tier == Tier::Push || (tier == Tier::Commit && !scope.changed_markdown.is_empty()) {
            let targets = if tier == Tier::Push {
                vec!["**/*.md".to_owned()]
            } else {
                // The plan owns the targets, independently of the classified scope.
                scope.changed_markdown.clone()
            };
            let mut prettier = vec!["--check".to_owned()];
            prettier.extend(targets.iter().cloned());
            self.command(
                "markdownlint-cli2",
                "markdownlint-cli2",
                targets,
                Vec::new(),
                false,
            );
            self.command("prettier --check", "prettier", prettier, Vec::new(), false);
        } else {
            self.skip("markdown checks", "no Markdown changes");
        }
    }
}
