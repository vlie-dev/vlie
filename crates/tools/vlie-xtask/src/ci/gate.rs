// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask ci verify-gate`: the verdict of the one required check.

use std::io::Write as _;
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
pub struct Job {
    pub result: String,
}

pub(crate) fn run(args: &VerifyGateArgs) -> Result<ExitCode> {
    let jobs: BTreeMap<String, Job> =
        serde_json::from_str(&args.needs).context("parsing the needed jobs")?;
    let expected: BTreeSet<&str> = args.expected.split_whitespace().collect();
    let problems = problems(&jobs, &expected);
    for (name, job) in &jobs {
        writeln!(std::io::stdout(), "{name}: {}", job.result).expect("writing task output");
    }
    for problem in &problems {
        writeln!(std::io::stdout(), "::error::{problem}").expect("writing task output");
    }
    Ok(if problems.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// A job may be skipped only when the run didn't select it. GitHub reports
/// `skipped` as well for a job whose own needs failed.
pub fn problems(jobs: &BTreeMap<String, Job>, expected: &BTreeSet<&str>) -> Vec<String> {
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

