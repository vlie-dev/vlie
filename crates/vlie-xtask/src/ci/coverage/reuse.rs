// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Takes the reports of an earlier run, as the debug build is taken: the queue
//! measures the commit that lands on `main`, and `main` uses its reports.

use std::path::PathBuf;

use anyhow::Result;
use clap::Args;
use jiff::{SignedDuration, Timestamp};
use serde_json::Value;

use super::combine::{Report, read_report};
use super::plan::Mode;
use crate::actions;
use crate::ci::exact_build::{Current, newest_of};
use crate::github::GitHub;

/// How long the reports of a commit are kept.
const OLDEST: SignedDuration = SignedDuration::from_hours(14 * 24);
/// The reports of `main` stay longer: a quiet month must not lose them.
const OLDEST_BASELINE: SignedDuration = SignedDuration::from_hours(90 * 24);

#[derive(Args)]
pub(super) struct FindArgs {
    #[command(flatten)]
    current: Current,
}

#[derive(Args)]
pub(super) struct RestoreArgs {
    /// The folder with the downloaded reports.
    #[arg(long)]
    directory: PathBuf,
}

#[derive(Args)]
pub(super) struct BaselineArgs {
    /// The artifact of the reports to compare with.
    #[arg(long)]
    artifact: String,
    /// The events whose runs on `main` upload it.
    #[arg(long = "event", required = true)]
    events: Vec<String>,
    /// This run, which is no baseline of itself.
    #[arg(long, env = "GITHUB_RUN_ID")]
    run: u64,
    /// The id of this repository.
    #[arg(long, env = "GITHUB_REPOSITORY_ID")]
    repository: u64,
}

/// Sets the output `name` of the artifact with the reports of this content,
/// and `run` when an earlier run that this one trusts has it.
pub(super) fn find(args: &FindArgs) -> Result<()> {
    let (_, tree) = super::checked_out()?;
    let name = format!("coverage-group-{tree}");
    actions::output("name", &name)?;
    let github = GitHub::from_env()?;
    let found = list(&github, &name).and_then(|artifacts| {
        newest_of(artifacts, &name, Timestamp::now(), OLDEST, |id| {
            args.current
                .accepts(id, || github.get(&format!("actions/runs/{id}")))
        })
    });
    match found {
        Ok(Some(run)) => actions::output("run", &run.to_string())?,
        Ok(None) => println!("no run has measured this commit"),
        // The run then measures itself, which is slower and no less right.
        Err(error) => println!("::warning::earlier reports are unknown: {error:#}"),
    }
    Ok(())
}

fn list(github: &GitHub, name: &str) -> Result<Vec<Value>> {
    let endpoint = format!("actions/artifacts?name={name}&per_page=100");
    github.list(&endpoint, Some("artifacts"))
}

/// Whether `report` has both reports of everything, for the content `tree`.
fn is_whole(report: Option<&Report>, tree: &str) -> bool {
    report.is_some_and(|report| {
        report.tree == tree && report.mode == Mode::Full && report.gold.is_some()
    })
}

pub(super) fn restore(args: &RestoreArgs) -> Result<()> {
    let (_, tree) = super::checked_out()?;
    let report = read_report(&args.directory).unwrap_or_else(|error| {
        println!("::warning::the earlier reports can't be read: {error:#}");
        None
    });
    let hit = is_whole(report.as_ref(), &tree);
    actions::output("hit", &hit.to_string())
}

/// Whether the run that `run` describes made reports of `main` on one of
/// `events` in this repository.
fn is_of_main(run: &Value, args: &BaselineArgs) -> bool {
    run["head_branch"] == "main"
        && run["head_repository"]["id"].as_u64() == Some(args.repository)
        && run["event"]
            .as_str()
            .is_some_and(|event| args.events.iter().any(|wanted| wanted == event))
}

pub(super) fn baseline(args: &BaselineArgs) -> Result<()> {
    let github = GitHub::from_env()?;
    let found = list(&github, &args.artifact).and_then(|artifacts| {
        newest_of(
            artifacts,
            &args.artifact,
            Timestamp::now(),
            OLDEST_BASELINE,
            |id| {
                Ok(id != args.run
                    && is_of_main(&github.get(&format!("actions/runs/{id}"))?, args))
            },
        )
    });
    match found {
        Ok(Some(run)) => actions::output("run", &run.to_string())?,
        Ok(None) => println!("no run of `main` has reports to compare with"),
        Err(error) => println!("::warning::the reports of `main` are unknown: {error:#}"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::combine::{Gold, Unit};
    use super::*;

    fn artifact(id: u64, expired: bool) -> Value {
        json!({
            "name": "reports", "created_at": "2026-12-30T10:00:00Z", "expired": expired,
            "workflow_run": {"id": id},
        })
    }

    fn run(event: &str, commit: &str, repository: u64) -> Value {
        json!({
            "event": event, "head_branch": "gh-readonly-queue/main/pr-1", "head_sha": commit,
            "head_repository": {"id": repository},
        })
    }

    /// What a push to `main` takes, of the artifacts and their runs.
    fn taken(artifacts: Vec<Value>, run: &Value) -> Option<u64> {
        let current = Current {
            run: 99,
            event: "push".to_owned(),
            reference: "refs/heads/main".to_owned(),
            commit: "sha".to_owned(),
            branch: "main".to_owned(),
            repository: 42,
        };
        let now = "2026-12-30T12:00:00Z".parse().expect("a time");
        newest_of(artifacts, "reports", now, OLDEST, |id| {
            current.accepts(id, || Ok(run.clone()))
        })
        .expect("a search")
    }

    #[test]
    fn main_takes_the_report_of_its_merge_group() {
        let queue = run("merge_group", "sha", 42);
        assert_eq!(taken(vec![artifact(7, false)], &queue), Some(7));
    }

    #[test]
    fn a_missing_report_is_made_again() {
        assert_eq!(taken(Vec::new(), &run("merge_group", "sha", 42)), None);
    }

    /// A run that a newer group cancelled has uploaded no report, and one
    /// that has expired is gone.
    #[test]
    fn a_cancelled_group_and_an_expired_report_leave_nothing_to_take() {
        let mut cancelled = run("merge_group", "sha", 42);
        cancelled["conclusion"] = json!("cancelled");
        assert_eq!(taken(Vec::new(), &cancelled), None);
        assert_eq!(taken(vec![artifact(7, true)], &cancelled), None);
    }

    #[test]
    fn a_foreign_report_is_not_taken() {
        for foreign in [
            run("pull_request", "sha", 42),
            run("merge_group", "other", 42),
            run("merge_group", "sha", 7),
        ] {
            assert_eq!(taken(vec![artifact(7, false)], &foreign), None, "{foreign}");
        }
    }

    #[test]
    fn a_report_of_other_content_or_of_a_part_is_not_restored() {
        let report = |tree: &str, mode, gold: Option<Gold>| Report {
            schema: 1,
            commit: "c".to_owned(),
            tree: tree.to_owned(),
            mode,
            unit: Unit::default(),
            gold,
            integration_tests: Default::default(),
        };
        let whole = report("t", Mode::Full, Some(Gold::default()));
        assert!(is_whole(Some(&whole), "t"));
        assert!(!is_whole(Some(&whole), "other"));
        assert!(!is_whole(None, "t"));
        assert!(!is_whole(Some(&report("t", Mode::Changed, None)), "t"));
        assert!(!is_whole(Some(&report("t", Mode::Full, None)), "t"));
    }
}
