// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask ci verify-gate`: the verdict of the one required check.

use std::collections::{BTreeMap, BTreeSet};
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::Args;
use serde::Deserialize;

#[derive(Args)]
pub(crate) struct VerifyGateArgs {
    /// The `needs` context of the job as JSON.
    #[arg(long, env = "NEEDS_JSON")]
    needs: String,
    /// The jobs that this run selected, separated by spaces, which must have
    /// run and succeeded.
    #[arg(long, env = "EXPECTED", default_value = "")]
    expected: String,
}

#[derive(Deserialize)]
struct Job {
    result: String,
}

pub(crate) fn run(args: &VerifyGateArgs) -> Result<ExitCode> {
    let jobs: BTreeMap<String, Job> =
        serde_json::from_str(&args.needs).context("parsing the needed jobs")?;
    let expected: BTreeSet<&str> = args.expected.split_whitespace().collect();
    let problems = problems(&jobs, &expected);
    for (name, job) in &jobs {
        println!("{name}: {}", job.result);
    }
    for problem in &problems {
        println!("::error::{problem}");
    }
    Ok(if problems.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// A job may be skipped only when the run didn't select it. GitHub reports
/// `skipped` as well for a job whose own needs failed.
fn problems(jobs: &BTreeMap<String, Job>, expected: &BTreeSet<&str>) -> Vec<String> {
    let mut problems: Vec<String> = expected
        .iter()
        .filter(|name| !jobs.contains_key(**name))
        .map(|name| format!("{name} was selected, and this job doesn't need it"))
        .collect();
    for (name, job) in jobs {
        let selected = expected.contains(name.as_str());
        match job.result.as_str() {
            "success" => {}
            "skipped" if !selected => {}
            "skipped" => problems.push(format!("{name} was selected and didn't run")),
            result => problems.push(format!("{name} ended with {result}")),
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verdict(results: &[(&str, &str)], expected: &[&str]) -> Vec<String> {
        let jobs = results
            .iter()
            .map(|(name, result)| {
                let result = (*result).to_owned();
                ((*name).to_owned(), Job { result })
            })
            .collect();
        problems(&jobs, &expected.iter().copied().collect())
    }

    #[test]
    fn an_unselected_job_may_be_skipped_and_a_selected_one_may_not() {
        let results = [("changes", "success"), ("guide", "skipped")];
        assert!(verdict(&results, &["changes"]).is_empty());
        assert_eq!(
            verdict(&results, &["changes", "guide"]),
            ["guide was selected and didn't run"]
        );
    }

    #[test]
    fn a_failed_or_cancelled_job_fails_the_gate_selected_or_not() {
        for result in ["failure", "cancelled"] {
            for expected in [&["guide"][..], &[]] {
                assert_eq!(
                    verdict(&[("guide", result)], expected),
                    [format!("guide ended with {result}")]
                );
            }
        }
    }

    #[test]
    fn a_selected_job_that_is_not_needed_fails_the_gate() {
        assert_eq!(verdict(&[("changes", "success")], &["editors"]).len(), 1);
    }
}
