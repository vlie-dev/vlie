// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How the parts of a nightly run ended, and which of them may fail without
//! stopping the publication of its build.

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;

use vlie_xtask_core::report;

/// The parts of `nightly.yml` that a published build may have failed: the
/// comparisons with the compilers, the memory and correctness checks, the coverage
/// reports and the fuzzing.
/// Every other part has to pass. The report fails for each of these too, and
/// counts as in [`failures`].
///
/// Without an entry, a build is published only when every part passed.
pub const MAY_FAIL: &[&str] = &[
    "corpora",
    "coverage",
    "first-use",
    "fuzz",
    "kotlin-probes",
    "lsp-budgets",
    "memory",
    "oracle",
];

/// How a part ended that didn't succeed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Failed,
    /// GitHub cancels a job that reaches its time limit as well.
    Cancelled,
    Skipped,
}

impl Failure {
    pub fn name(self) -> &'static str {
        match self {
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Skipped => "skipped",
        }
    }
}

/// The parts that didn't succeed, by the names of their jobs.
pub type Failures = BTreeMap<String, Failure>;

/// Reads the `needs` context of a job.
///
/// The report names the parts that its failures come from. When it names no
/// failure of its own, those parts stand for it: one that ran to its end with a
/// figure outside its limit has failed as well. A report that was stopped, or
/// that broke before it named anything, is a failure of its own.
pub fn failures(needs: &str) -> Result<Failures> {
    #[derive(Deserialize)]
    struct Job {
        result: String,
        #[serde(default)]
        outputs: BTreeMap<String, String>,
    }
    let jobs: BTreeMap<String, Job> =
        serde_json::from_str(needs).context("parsing the needed jobs")?;
    ensure!(!jobs.is_empty(), "no job is needed");
    let mut failures = Failures::new();
    for (name, job) in jobs {
        ensure!(is_job(&name), "{name:?} is not the name of a job");
        let failure = match job.result.as_str() {
            "success" => continue,
            "skipped" => Failure::Skipped,
            "cancelled" => Failure::Cancelled,
            _ => Failure::Failed,
        };
        let named = job.outputs.get(report::FAILED).map_or("", String::as_str);
        let named: Vec<_> = named.split_whitespace().collect();
        if name != report::JOB
            || failure != Failure::Failed
            || named.is_empty()
            || named.contains(&report::JOB)
        {
            failures.insert(name, failure);
            continue;
        }
        for part in named {
            ensure!(is_job(part), "{part:?} is not the name of a job");
            failures.entry(part.to_owned()).or_insert(Failure::Failed);
        }
    }
    Ok(failures)
}

fn is_job(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// The failures that stop the publication when `may_fail` may fail.
pub fn blocking<'a>(failures: &'a Failures, may_fail: &[&str]) -> Vec<&'a str> {
    failures
        .keys()
        .map(String::as_str)
        .filter(|name| !may_fail.contains(name))
        .collect()
}

/// The failures as one line, for the output of a job: `corpora=failed`.
pub fn to_line(failures: &Failures) -> String {
    failures
        .iter()
        .map(|(name, failure)| format!("{name}={}", failure.name()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Reads what [`to_line`] wrote. A failure that stops the publication has no
/// place in it.
pub fn from_line(line: &str) -> Result<Failures> {
    let mut failures = Failures::new();
    for entry in line.split_whitespace() {
        let (name, failure) = entry
            .split_once('=')
            .with_context(|| format!("{entry} is no failed part"))?;
        ensure!(
            MAY_FAIL.contains(&name),
            "a build whose {name} failed is not published"
        );
        let failure = match failure {
            "failed" => Failure::Failed,
            "cancelled" => Failure::Cancelled,
            "skipped" => Failure::Skipped,
            _ => bail!("{failure} is no result of {name}"),
        };
        failures.insert(name.to_owned(), failure);
    }
    Ok(failures)
}

