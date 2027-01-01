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
use vlie_xtask_core::github::{GitHub, pipe};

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
    let mut failed = parts::failures(&args.needs)?;
    // A part that didn't run has a reason elsewhere, or nothing to do.
    failed.retain(|_, failure| *failure != Failure::Skipped);
    ensure!(
        !args.commit.is_empty() && args.commit.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "{} is not a commit",
        args.commit
    );
    let github = GitHub::from_env()?;
    let url = format!(
        "{}/{}/actions/runs/{}",
        args.server,
        github.repository(),
        args.run
    );
    let issues = github.list(
        &format!("issues?state=open&labels={LABEL}&per_page=100"),
        None,
    )?;
    let open = open_issues(&issues);
    if failed.is_empty() {
        for issue in &open {
            comment(&github, *issue, &passed_text(&args.commit, &url))?;
            github.patch(
                &format!("issues/{issue}"),
                &json!({"state": "closed", "state_reason": "completed"}),
            )?;
        }
        return Ok(());
    }
    let text = failed_text(&failed, &args.commit, &url);
    if let Some(issue) = open.first() {
        comment(&github, *issue, &text)?;
        return actions::summary(&format!("Issue {issue} tracks the failure."));
    }
    create_label(&github)?;
    let issue = post(
        &github,
        "issues",
        &json!({"title": TITLE, "body": text, "labels": [LABEL]}),
    )?;
    actions::summary(&format!("Issue {} tracks the failure.", issue["number"]))
}

/// The numbers of the open issues, the oldest first. GitHub lists pull requests
/// as issues too.
fn open_issues(issues: &[Value]) -> Vec<u64> {
    let mut numbers: Vec<u64> = issues
        .iter()
        .filter(|issue| issue.get("pull_request").is_none())
        .filter_map(|issue| issue["number"].as_u64())
        .collect();
    numbers.sort_unstable();
    numbers
}

fn failed_text(failed: &Failures, commit: &str, url: &str) -> String {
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

fn comment(github: &GitHub, issue: u64, text: &str) -> Result<()> {
    post(
        github,
        &format!("issues/{issue}/comments"),
        &json!({"body": text}),
    )?;
    Ok(())
}

/// Sends a request that creates something. It is sent once, because a repeated
/// one could create it twice.
fn post(github: &GitHub, endpoint: &str, payload: &Value) -> Result<Value> {
    let mut command = Command::new("gh");
    command
        .args(["api", "--method", "POST", "--input", "-"])
        .arg(format!("repos/{}/{endpoint}", github.repository()));
    let output = pipe(command, Some(&payload.to_string()))?;
    ensure!(
        output.status.success(),
        "GitHub API request failed for {endpoint}: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    serde_json::from_slice(&output.stdout)
        .with_context(|| format!("parsing the GitHub API response for {endpoint}"))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_holds_only_names_of_jobs() {
        let text = |part: &str| {
            let needs = json!({ part: {"result": "@someone [x](y)"} }).to_string();
            failed_text(
                &parts::failures(&needs).unwrap(),
                "abc",
                "https://example.org/1",
            )
        };
        let guide = text("guide");
        assert!(guide.contains("| `guide` | failed |"), "{guide}");
        assert!(!guide.contains('@'), "{guide}");
        assert!(guide.contains("stops the nightly build"), "{guide}");
        for part in ["oracle", "fuzz"] {
            let text = text(part);
            assert!(text.contains("don't keep the commit"), "{text}");
        }
    }

    #[test]
    fn a_pull_request_with_the_label_is_not_the_issue() {
        let issues = [
            json!({"number": 9}),
            json!({"number": 3, "pull_request": {}}),
            json!({"number": 5}),
        ];
        assert_eq!(open_issues(&issues), [5, 9]);
    }
}
