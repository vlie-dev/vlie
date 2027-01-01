// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How the tests of the crates are spread over jobs: small crates share one, and
//! a crate whose manifest says so is split over several.

use std::collections::BTreeSet;
use std::num::NonZeroUsize;

use serde::{Deserialize, Serialize};

use super::{CrateTests, TestTool};

/// The most jobs that the crates without a tool of their own share.
const SHARED_JOBS: usize = 3;
/// The same for the crates that read a JDK and start no tool. In CI run
/// 53122666182, the four JDK jobs took between 54 seconds and 3 minutes
/// 41 seconds, whereas the plain jobs finished in under two minutes.
/// Allow more JDK shares as the test inventory grows.
const SHARED_JDK_JOBS: usize = 6;
/// A job that crates share gets about this many tests before another starts, so
/// a small change doesn't start several machines.
const TESTS_PER_JOB: usize = 250;
/// Tests of a crate that run in a job of their own, because what they need takes
/// long to prepare. The table `[package.metadata.vlie.test-group]`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub(in super::super) struct TestGroup {
    /// What the job's name says after the crate.
    name: String,
    /// The nextest filterset that picks the tests.
    filter: String,
    /// What these tests start.
    pub(in super::super) test_tools: Vec<TestTool>,
}

/// How the tests of a crate are spread over several jobs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in super::super) struct TestSplit {
    /// The jobs that share the tests outside the group.
    pub(in super::super) jobs: NonZeroUsize,
    /// What the tests outside the group start.
    pub(in super::super) tools: Vec<TestTool>,
    pub(in super::super) group: Option<TestGroup>,
}

/// A job that runs the tests of some crates.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub(in super::super) struct CrateJob {
    pub(super) name: String,
    /// The crates, separated by spaces.
    pub(in super::super) crates: String,
    pub(super) tools: BTreeSet<TestTool>,
    /// The tools to install, by their names in `mise.toml`.
    pub(super) mise: String,
    /// The tools to install from `tests/toolchains/sync`.
    pub(super) sync: String,
    /// The nextest filterset that picks the job's tests. Empty picks all.
    pub(super) filter: String,
    /// The part of the picked tests that the job runs, as `slice:1/3`. Empty
    /// runs all of them.
    pub(super) partition: String,
}

impl CrateJob {
    fn new(name: String, mut crates: Vec<CrateTests>) -> Self {
        crates.sort_by(|a, b| a.krate.cmp(&b.krate));
        let tools: BTreeSet<_> = crates.iter().flat_map(|c| c.tools.clone()).collect();
        let named = |pin: fn(TestTool) -> Option<&'static str>| {
            let names: Vec<_> = tools.iter().filter_map(|tool| pin(*tool)).collect();
            names.join(" ")
        };
        let names: Vec<_> = crates.iter().map(|c| c.krate.as_str()).collect();
        Self {
            name,
            crates: names.join(" "),
            mise: named(TestTool::mise),
            sync: named(TestTool::sync_toolchain),
            tools,
            filter: String::new(),
            partition: String::new(),
        }
    }
}

/// The jobs that run the tests of `crates`: each crate in one of them, or in the
/// parts that its manifest names.
pub(super) fn crate_jobs(crates: Vec<CrateTests>) -> Vec<CrateJob> {
    let mut jobs = Vec::new();
    let mut plain = Vec::new();
    let mut with_jdk = Vec::new();
    for krate in crates {
        if let Some(split) = krate.split.clone() {
            jobs.extend(parts(&krate, &split));
            continue;
        }
        match krate.tools.as_slice() {
            [] => plain.push(krate),
            [TestTool::Jdk] => with_jdk.push(krate),
            _ => jobs.push(CrateJob::new(krate.krate.clone(), vec![krate])),
        }
    }
    jobs.extend(shared_jobs("Crates", plain, SHARED_JOBS));
    jobs.extend(shared_jobs("Crates with a JDK", with_jdk, SHARED_JDK_JOBS));
    jobs
}

/// Spreads `crates` over at most `most` jobs: the crate with the most tests
/// first, each to the job with the fewest so far.
fn shared_jobs(name: &str, mut crates: Vec<CrateTests>, most: usize) -> Vec<CrateJob> {
    let tests: usize = crates.iter().map(|c| c.tests).sum();
    let count = tests.div_ceil(TESTS_PER_JOB).min(most).min(crates.len());
    if count == 0 {
        return Vec::new();
    }
    crates.sort_by(|a, b| b.tests.cmp(&a.tests).then_with(|| a.krate.cmp(&b.krate)));
    let mut shares: Vec<(usize, Vec<CrateTests>)> = vec![(0, Vec::new()); count];
    for krate in crates {
        // The first of equal ones, so the same list always gives the same jobs.
        if let Some((tests, share)) = shares.iter_mut().min_by_key(|(tests, _)| *tests) {
            *tests += krate.tests;
            share.push(krate);
        }
    }
    shares
        .into_iter()
        .enumerate()
        .map(|(index, (_, share))| CrateJob::new(format!("{name} {} of {count}", index + 1), share))
        .collect()
}

/// The jobs of a crate that is split. The group and the rest have opposite
/// filters, and the parts of the rest are slices of one list, so every test is in
/// exactly one job.
fn parts(krate: &CrateTests, split: &TestSplit) -> Vec<CrateJob> {
    let job = |name: String, tools: &[TestTool], filter: String, partition: String| {
        let tests = CrateTests {
            tools: tools.to_vec(),
            ..krate.clone()
        };
        CrateJob {
            filter,
            partition,
            ..CrateJob::new(name, vec![tests])
        }
    };
    let name = &krate.krate;
    let mut jobs = Vec::new();
    let mut rest = String::new();
    if let Some(group) = &split.group {
        rest = format!("not ({})", group.filter);
        jobs.push(job(
            format!("{name} {}", group.name),
            &group.test_tools,
            group.filter.clone(),
            String::new(),
        ));
    }
    let count = split.jobs.get();
    jobs.extend((1..=count).map(|part| {
        job(
            format!("{name} {part} of {count}"),
            &split.tools,
            rest.clone(),
            format!("slice:{part}/{count}"),
        )
    }));
    jobs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crates_share_jobs_of_about_the_same_size() {
        let krate = |name: &str, tests| CrateTests {
            krate: name.to_owned(),
            tools: Vec::new(),
            tests,
            split: None,
        };
        let list = [
            krate("a", 900),
            krate("b", 500),
            krate("c", 400),
            krate("d", 300),
            krate("e", 200),
        ];
        let shares = |crates: &[CrateTests]| -> Vec<(String, String)> {
            let jobs = shared_jobs("Crates", crates.to_vec(), 3);
            jobs.into_iter().map(|job| (job.name, job.crates)).collect()
        };
        let expected = [
            ("Crates 1 of 3", "a"),
            ("Crates 2 of 3", "b e"),
            ("Crates 3 of 3", "c d"),
        ];
        let expected = expected.map(|(name, crates)| (name.to_owned(), crates.to_owned()));
        assert_eq!(shares(&list), expected);
        // A few tests start one machine, not three.
        let few = [krate("a", 20), krate("b", 30)];
        assert_eq!(
            shares(&few),
            [("Crates 1 of 1".to_owned(), "a b".to_owned())]
        );
        assert!(shares(&[]).is_empty());
    }

    #[test]
    fn a_split_crate_runs_each_test_in_one_job() {
        let split = TestSplit {
            jobs: NonZeroUsize::new(2).expect("two jobs"),
            tools: vec![TestTool::Gradle, TestTool::Jdk],
            group: Some(TestGroup {
                name: "Bazel".to_owned(),
                filter: "test(/bazel/)".to_owned(),
                test_tools: vec![TestTool::Bazel],
            }),
        };
        let krate = |split| CrateTests {
            krate: "a".to_owned(),
            tools: vec![TestTool::Bazel, TestTool::Gradle, TestTool::Jdk],
            tests: 10,
            split: Some(split),
        };
        let shown = |split| -> Vec<[String; 5]> {
            let jobs = crate_jobs(vec![krate(split)]);
            jobs.into_iter()
                .map(|job| [job.name, job.crates, job.mise, job.filter, job.partition])
                .collect()
        };
        assert_eq!(
            shown(split.clone()),
            [
                ["a Bazel", "a", "bazel", "test(/bazel/)", ""],
                [
                    "a 1 of 2",
                    "a",
                    "gradle",
                    "not (test(/bazel/))",
                    "slice:1/2"
                ],
                [
                    "a 2 of 2",
                    "a",
                    "gradle",
                    "not (test(/bazel/))",
                    "slice:2/2"
                ],
            ]
        );
        let ungrouped = TestSplit {
            group: None,
            ..split
        };
        assert_eq!(
            shown(ungrouped),
            [
                ["a 1 of 2", "a", "gradle", "", "slice:1/2"],
                ["a 2 of 2", "a", "gradle", "", "slice:2/2"],
            ]
        );
    }
}
