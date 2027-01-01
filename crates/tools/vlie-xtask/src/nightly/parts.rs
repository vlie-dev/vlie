// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How the parts of a nightly run ended, and which of them may fail without
//! stopping the publication of its build.

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;

use vlie_xtask_core::report;

/// The parts of `nightly.yml` that a published build may have failed: the
/// comparisons with the compilers, the performance measurements, the coverage
/// reports and the fuzzing.
/// Every other part has to pass. The report fails for each of these too, and
/// counts as in [`failures`].
///
/// Without an entry, a build is published only when every part passed.
pub(super) const MAY_FAIL: &[&str] = &[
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
///
/// The report names the parts that its failures come from. When it names no
/// failure of its own, those parts stand for it: one that ran to its end with a
/// figure outside its limit has failed as well. A report that was stopped, or
/// that broke before it named anything, is a failure of its own.
pub(super) fn failures(needs: &str) -> Result<Failures> {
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
    fn the_parts_that_the_report_names_stand_for_it() {
        let line = |result: &str, failed: &str| {
            let needs = serde_json::json!({
                "corpora": {"result": "cancelled", "outputs": {}},
                "memory": {"result": "success", "outputs": {}},
                "report": {"result": result, "outputs": {"failed": failed}},
            });
            failures(&needs.to_string()).map(|failures| to_line(&failures))
        };
        assert_eq!(
            line("failure", "corpora memory").unwrap(),
            "corpora=cancelled memory=failed"
        );
        for (result, failed, own) in [
            ("failure", "", "failed"),
            ("failure", "memory report", "failed"),
            ("cancelled", "memory", "cancelled"),
            ("skipped", "", "skipped"),
        ] {
            let expected = format!("corpora=cancelled report={own}");
            assert_eq!(line(result, failed).unwrap(), expected, "{result} {failed}");
        }
        assert!(line("failure", "a|b").is_err());
    }

    #[test]
    fn a_line_holds_only_what_may_fail() {
        for line in ["", "corpora=failed oracle=cancelled", "memory=skipped"] {
            assert_eq!(to_line(&from_line(line).unwrap()), line);
        }
        for line in [
            "build-and-test=failed",
            "report=failed",
            "corpora",
            "corpora=@someone",
            "corpora=",
        ] {
            assert!(from_line(line).is_err(), "{line}");
        }
    }
}
