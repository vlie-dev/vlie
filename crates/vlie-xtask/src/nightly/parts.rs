// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How the parts of a nightly run ended, and which of them may fail without
//! stopping the publication of its build.

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;

/// The parts of `nightly.yml` that a published build may have failed: the
/// comparisons with the compilers, the performance measurements, and the report,
/// which fails for each of them and for a figure outside its limit. Every other
/// part has to pass.
///
/// Without an entry, a build is published only when every part passed.
pub(super) const MAY_FAIL: &[&str] = &[
    "corpora",
    "first-use",
    "kotlin-probes",
    "lsp-budgets",
    "memory",
    "oracle",
    "report",
];

/// How a part ended that didn't succeed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    Failed,
    /// GitHub cancels a job that reaches its time limit as well.
    Cancelled,
    Skipped,
}

impl Failure {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Skipped => "skipped",
        }
    }
}

/// The parts that didn't succeed, by the names of their jobs.
pub(super) type Failures = BTreeMap<String, Failure>;

/// Reads the `needs` context of a job.
pub(super) fn failures(needs: &str) -> Result<Failures> {
    #[derive(Deserialize)]
    struct Job {
        result: String,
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
        failures.insert(name, failure);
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
pub(super) fn blocking<'a>(failures: &'a Failures, may_fail: &[&str]) -> Vec<&'a str> {
    failures
        .keys()
        .map(String::as_str)
        .filter(|name| !may_fail.contains(name))
        .collect()
}

/// The failures as one line, for the output of a job: `corpora=failed`.
pub(super) fn to_line(failures: &Failures) -> String {
    failures
        .iter()
        .map(|(name, failure)| format!("{name}={}", failure.name()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Reads what [`to_line`] wrote. A failure that stops the publication has no
/// place in it.
pub(super) fn from_line(line: &str) -> Result<Failures> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_result_but_success_is_a_failure() {
        let needs = r#"{"a": {"result": "success"}, "b": {"result": "failure"},
            "c": {"result": "cancelled"}, "d": {"result": "skipped"}, "e": {"result": "other"}}"#;
        assert_eq!(
            to_line(&failures(needs).unwrap()),
            "b=failed c=cancelled d=skipped e=failed"
        );
        for needs in ["{}", "", r#"{"a | @b": {"result": "success"}}"#] {
            assert!(failures(needs).is_err(), "{needs}");
        }
    }

    #[test]
    fn a_line_holds_only_what_may_fail() {
        for line in ["", "corpora=failed oracle=cancelled report=failed", "memory=skipped"] {
            assert_eq!(to_line(&from_line(line).unwrap()), line);
        }
        for line in ["build-and-test=failed", "corpora", "corpora=@someone", "corpora="] {
            assert!(from_line(line).is_err(), "{line}");
        }
    }
}
