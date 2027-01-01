// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The steps of `cargo xtask verify` and their report.

use std::io::Write as _;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use super::scope::Tier;
use vlie_xtask_core::slots::AgentBudget;

/// Variables that make a gold run check only some fixtures, or write what it
/// finds over the golds it checks.
const GOLD_OVERRIDES: [&str; 2] = ["VLIE_GOLD_ONLY", "UPDATE_EXPECT"];

/// Status of one verification step in the final report.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum StepOutcome {
    Pass,
    Fail,
    Skip,
}

pub(super) struct StepRecord {
    pub(super) name: String,
    pub(super) outcome: StepOutcome,
    elapsed: Duration,
    detail: String,
}

/// Runs the steps of a tier one after another, and keeps what came of each.
pub(super) struct Runner<'a> {
    root: &'a Path,
    budget: &'a AgentBudget,
    dry_run: bool,
    pub(super) has_nextest: bool,
    pub(super) records: Vec<StepRecord>,
}

impl<'a> Runner<'a> {
    pub(super) fn new(root: &'a Path, budget: &'a AgentBudget, dry_run: bool) -> Self {
        Self {
            root,
            budget,
            dry_run,
            has_nextest: tool_on_path("cargo-nextest"),
            records: Vec::new(),
        }
    }

    pub(super) fn skip(&mut self, name: impl Into<String>, reason: impl Into<String>) {
        self.records.push(StepRecord {
            name: name.into(),
            outcome: StepOutcome::Skip,
            elapsed: Duration::ZERO,
            detail: reason.into(),
        });
    }

    pub(super) fn run_cmd(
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
            let _ = writeln!(std::io::stdout(), "  [dry-run] {name}: {prefix}{display}");
            self.records.push(StepRecord {
                name,
                outcome: StepOutcome::Skip,
                elapsed: Duration::ZERO,
                detail: "dry-run".to_owned(),
            });
            return Ok(true);
        }

        let _ = writeln!(std::io::stdout(), "==> {name}");
        let started = Instant::now();
        let _slot = if needs_build_slot {
            Some(self.budget.acquire_build_slot()?)
        } else {
            None
        };
        let status = step_command(self.root, program, args, envs)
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

    pub(super) fn print_summary(&self, tier: Tier, total_elapsed: Duration) {
        let _ = writeln!(
            std::io::stdout(),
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
                let _ = writeln!(
                    std::io::stdout(),
                    "  [{tag}] {:36} {:6.2}s",
                    rec.name,
                    rec.elapsed.as_secs_f64()
                );
            } else {
                let _ = writeln!(
                    std::io::stdout(),
                    "  [{tag}] {:36} {:6.2}s  ({})",
                    rec.name,
                    rec.elapsed.as_secs_f64(),
                    rec.detail
                );
            }
        }
        let _ = writeln!(
            std::io::stdout(),
            "Total: {:.2}s",
            total_elapsed.as_secs_f64()
        );
    }
}

/// The process of one step.
fn step_command(root: &Path, program: &str, args: &[String], envs: &[(&str, String)]) -> Command {
    let mut cmd = Command::new(program);
    cmd.args(args).current_dir(root);
    for name in GOLD_OVERRIDES {
        cmd.env_remove(name);
    }
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd
}

pub(super) fn tool_on_path(binary: &str) -> bool {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Left over in a shell, one would limit a full run to a few fixtures, and
    /// the other would write what a gold test finds over its gold.
    #[test]
    fn a_step_does_not_inherit_what_changes_its_verdict() {
        let inherited = |envs: &[(&str, String)]| {
            let command = step_command(Path::new("/repo"), "cargo", &[], envs);
            ["VLIE_GOLD_ONLY", "UPDATE_EXPECT"].map(|name| {
                let set = command.get_envs().find(|(key, _)| *key == name);
                set.map(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()))
            })
        };
        assert_eq!(inherited(&[]), [Some(None), Some(None)]);
        assert_eq!(
            inherited(&[("VLIE_GOLD_ONLY", "/list".to_owned())]),
            [Some(Some("/list".to_owned())), Some(None)]
        );
    }
}
