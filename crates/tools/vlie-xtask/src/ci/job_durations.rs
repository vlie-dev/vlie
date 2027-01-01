// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An informational summary of the jobs that have finished in a CI run.

use std::cmp::Reverse;
use std::fmt::Write as _;

use anyhow::Result;
use clap::Args;
use jiff::{SignedDuration, Timestamp};
use serde::Deserialize;
use serde_json::Value;
use vlie_xtask_core::{actions, github::GitHub};

#[derive(Args)]
pub(crate) struct JobDurationsArgs {
    /// The run whose jobs are reported.
    #[arg(long, env = "GITHUB_RUN_ID")]
    run: u64,
}

#[derive(Deserialize)]
struct Timed {
    name: String,
    started_at: Option<Timestamp>,
    completed_at: Option<Timestamp>,
}

impl Timed {
    fn duration(&self) -> Option<SignedDuration> {
        Some(self.completed_at?.duration_since(self.started_at?))
    }
}

#[derive(Deserialize)]
struct Job {
    #[serde(flatten)]
    timed: Timed,
    conclusion: Option<String>,
    steps: Vec<Timed>,
}

pub(crate) fn run(args: &JobDurationsArgs) -> Result<()> {
    let jobs = GitHub::from_env()?.list(
        &format!("actions/runs/{}/jobs?per_page=100", args.run),
        Some("jobs"),
    )?;
    actions::summary(&summary(jobs)?)
}

/// Summarize the completed jobs from every page of the GitHub jobs API.
/// Shared builds count toward the totals but are exempt from the target.
pub fn summary(jobs: Vec<Value>) -> Result<String> {
    let jobs: Vec<Job> = jobs
        .into_iter()
        .map(serde_json::from_value)
        .collect::<Result<_, _>>()?;
    let mut completed: Vec<_> = jobs
        .iter()
        .filter(|job| job.conclusion.as_deref() != Some("skipped"))
        .filter_map(|job| Some((job.timed.duration()?, job)))
        .collect();
    completed.sort_by_key(|(duration, _)| Reverse(*duration));
    let minutes = |duration: SignedDuration| duration.as_secs_f64() / 60.0;
    let total: f64 = completed
        .iter()
        .map(|(duration, _)| minutes(*duration))
        .sum();
    let mut out = format!("## Job durations\nCompleted runner minutes: {total:.1}\n");
    let start = completed
        .iter()
        .filter_map(|(_, job)| job.timed.started_at)
        .min();
    let end = completed
        .iter()
        .filter_map(|(_, job)| job.timed.completed_at)
        .max();
    if let (Some(start), Some(end)) = (start, end) {
        writeln!(
            out,
            "Elapsed minutes through the completed jobs: {:.1}",
            minutes(end.duration_since(start))
        )?;
    }
    out.push_str("\nJobs over the ten-minute target (the shared builds are exempt):\n\n| Job | Minutes | Longest step | Step minutes |\n| --- | ---: | --- | ---: |\n");
    for (duration, job) in completed {
        let name = &job.timed.name;
        let subject = name.rsplit(" / ").next().unwrap_or(name);
        if duration <= SignedDuration::from_secs(600)
            || matches!(subject, "Debug" | "Build instrumented tests")
        {
            continue;
        }
        let longest = job
            .steps
            .iter()
            .filter_map(|step| Some((step.duration()?, step)))
            .max_by_key(|(duration, _)| *duration);
        let (detail, step_minutes) = longest.map_or_else(
            || ("—", "—".to_owned()),
            |(duration, step)| (step.name.as_str(), format!("{:.1}", minutes(duration))),
        );
        writeln!(
            out,
            "| {name} | {:.1} | {detail} | {step_minutes} |",
            minutes(duration)
        )?;
    }
    Ok(out)
}
