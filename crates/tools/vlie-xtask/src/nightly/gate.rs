// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask nightly gate`: whether tonight's commit needs a run.

use anyhow::{Context, Result};
use clap::Args;
use serde_json::Value;

use vlie_xtask_core::actions;
use vlie_xtask_core::github::GitHub;

#[derive(Args)]
pub(crate) struct GateArgs {
    /// The event that started the run.
    #[arg(long, env = "GITHUB_EVENT_NAME")]
    event: String,
    /// The commit of the run.
    #[arg(long, env = "GITHUB_SHA")]
    commit: String,
    /// The id of the run, which doesn't count as an earlier one.
    #[arg(long, env = "GITHUB_RUN_ID")]
    run: u64,
}

/// Sets the output `run`. A run started by hand always runs.
pub(crate) fn run(args: &GateArgs) -> Result<()> {
    let needed = args.event != "schedule"
        || {
            let runs = GitHub::from_env()?.get(
            "actions/workflows/nightly.yml/runs?branch=main&event=schedule&status=completed&per_page=20",
        )?;
            let runs = runs["workflow_runs"].as_array().context("workflow runs")?;
            !passed_last(runs, args.run, &args.commit)
        };
    if !needed {
        actions::summary(&format!(
            "The last nightly run passed on {}, and `main` hasn't moved since.",
            args.commit
        ))?;
    }
    actions::output("run", &needed.to_string())
}

/// Whether the newest finished run before `current` passed on `commit`. A
/// failed night runs again, as the cause may have been the runner or the
/// network, and a cancelled one says nothing.
fn passed_last(runs: &[Value], current: u64, commit: &str) -> bool {
    runs.iter()
        .find(|run| run["id"] != current && run["conclusion"] != "cancelled")
        .is_some_and(|run| run["conclusion"] == "success" && run["head_sha"] == commit)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn night(id: u64, conclusion: &str, commit: &str) -> Value {
        json!({"id": id, "conclusion": conclusion, "head_sha": commit})
    }

    #[test]
    fn a_commit_that_passed_is_not_run_again() {
        let runs = [night(9, "success", "a"), night(8, "failure", "a")];
        assert!(passed_last(&runs, 10, "a"));
        assert!(!passed_last(&runs, 10, "b"));
    }

    #[test]
    fn a_failed_night_is_repeated() {
        let runs = [night(9, "failure", "a"), night(8, "success", "a")];
        assert!(!passed_last(&runs, 10, "a"));
        assert!(!passed_last(&[night(9, "timed_out", "a")], 10, "a"));
    }

    #[test]
    fn a_cancelled_night_and_the_current_run_do_not_count() {
        let runs = [
            night(10, "success", "a"),
            night(9, "cancelled", "a"),
            night(8, "success", "a"),
        ];
        assert!(passed_last(&runs, 10, "a"));
        assert!(!passed_last(&runs[..2], 10, "a"));
        assert!(!passed_last(&[], 10, "a"));
    }
}
