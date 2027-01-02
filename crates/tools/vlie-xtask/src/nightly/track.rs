// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask nightly track`: the one issue that is open while the nightly
//! run fails.
//!
//! Its text consists of fixed sentences, the names of the workflow's jobs, and
//! the address of the run. Nothing that a build printed gets into it.

use std::fmt::Write as _;
use std::process::Command;

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::{Value, json};

use super::parts::{self, Failure, Failures, MAY_FAIL};
use vlie_xtask_core::actions;
use vlie_xtask_core::github::{GitHub, Transport};

/// The label that finds the issue.
const LABEL: &str = "nightly-failure";
const TITLE: &str = "The nightly run fails";

#[derive(Args)]
pub(crate) struct TrackArgs {
    /// The `needs` context of the job as JSON.
    #[arg(long, env = "NEEDS_JSON", hide_env_values = true)]
    needs: String,
    #[arg(long, env = "GITHUB_SHA")]
    commit: String,
    #[arg(long, env = "GITHUB_SERVER_URL")]
    server: String,
    #[arg(long, env = "GITHUB_RUN_ID")]
    run: u64,
}

pub(crate) fn run(args: &TrackArgs) -> Result<()> {
    let github = GitHub::from_env()?;
    let url = format!(
        "{}/{}/actions/runs/{}",
        args.server,
        github.repository(),
        args.run
    );
    if let Some(summary) = track(&github, &args.needs, &args.commit, &url, || {
        create_label(&github)
    })? {
        actions::summary(&summary)?;
    }
    Ok(())
}

/// Updates the tracking issue through the repository API. A label is created
/// only when a failed run has no existing issue.
pub fn track<T: Transport>(
    github: &GitHub<T>,
    needs: &str,
    commit: &str,
    url: &str,
    ensure_label: impl FnOnce() -> Result<()>,
) -> Result<Option<String>> {
    let mut failed = parts::failures(needs)?;
    // A part that didn't run has a reason elsewhere, or nothing to do.
    failed.retain(|_, failure| *failure != Failure::Skipped);
    ensure!(
        !commit.is_empty() && commit.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "{} is not a commit",
        commit
    );
    let issues = github.list(
        &format!("issues?state=open&labels={LABEL}&per_page=100"),
        None,
    )?;
    let open = open_issues(&issues)?;
    if failed.is_empty() {
        for issue in &open {
            comment(github, *issue, &passed_text(commit, url))?;
            github.patch(
                &format!("issues/{issue}"),
                &json!({"state": "closed", "state_reason": "completed"}),
            )?;
        }
        return Ok(None);
    }
    let text = failed_text(&failed, commit, url);
    if let Some(issue) = open.first() {
        comment(github, *issue, &text)?;
        return Ok(Some(format!("Issue {issue} tracks the failure.")));
    }
    ensure_label()?;
    let issue = github.post_once(
        "issues",
        &json!({"title": TITLE, "body": text, "labels": [LABEL]}),
    )?;
    let number = issue["number"]
        .as_u64()
        .filter(|number| *number > 0)
        .context("created issue number")?;
    Ok(Some(format!("Issue {number} tracks the failure.")))
}

/// The numbers of the open issues, the oldest first. GitHub lists pull requests
/// as issues too.
pub fn open_issues(issues: &[Value]) -> Result<Vec<u64>> {
    let mut numbers: Vec<u64> = issues
        .iter()
        .filter(|issue| issue.get("pull_request").is_none())
        .map(|issue| {
            issue["number"]
                .as_u64()
                .filter(|number| *number > 0)
                .context("open issue number")
        })
        .collect::<Result<_>>()?;
    numbers.sort_unstable();
    numbers.dedup();
    Ok(numbers)
}

pub fn failed_text(failed: &Failures, commit: &str, url: &str) -> String {
    let mut text = format!(
        "[The nightly run]({url}) of {commit} failed.\n\n| Part | Result |\n| --- | --- |\n"
    );
    for (name, failure) in failed {
        let _ = writeln!(text, "| `{name}` | {} |", failure.name());
    }
    text.push_str("\nThe summary of the run names each finding. ");
    text.push_str(if parts::blocking(failed, MAY_FAIL).is_empty() {
        "These failures don't keep the commit from being published as a nightly build."
    } else {
        "A failure in this run stops the nightly build."
    });
    text.push_str(" A run that passes closes this issue.\n");
    text
}

fn passed_text(commit: &str, url: &str) -> String {
    format!("[The nightly run]({url}) of {commit} passed.\n")
}

fn comment<T: Transport>(github: &GitHub<T>, issue: u64, text: &str) -> Result<()> {
    github.post_once(&format!("issues/{issue}/comments"), &json!({"body": text}))?;
    Ok(())
}

/// Creates the label, or leaves it as described here.
fn create_label(github: &GitHub) -> Result<()> {
    let status = Command::new("gh")
        .args(["label", "create", LABEL, "--force"])
        .args(["--repo", github.repository()])
        .args(["--color", "d73a4a"])
        .args(["--description", "Tracks failed nightly runs"])
        .status()
        .context("running gh")?;
    ensure!(status.success(), "gh label create failed: {status}");
    Ok(())
}
