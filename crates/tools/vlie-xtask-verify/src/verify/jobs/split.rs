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
pub struct TestGroup {
    /// What the job's name says after the crate.
    pub name: String,
    /// The nextest filterset that picks the tests.
    pub filter: String,
    /// What these tests start.
    pub test_tools: Vec<TestTool>,
}

/// How the tests of a crate are spread over several jobs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestSplit {
    /// The jobs that share the tests outside the group.
    pub jobs: NonZeroUsize,
    /// What the tests outside the group start.
    pub tools: Vec<TestTool>,
    pub group: Option<TestGroup>,
}

/// A job that runs the tests of some crates.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct CrateJob {
    pub name: String,
    /// The crates, separated by spaces.
    pub crates: String,
    pub tools: BTreeSet<TestTool>,
    /// The tools to install, by their names in `mise.toml`.
    pub mise: String,
    /// The tools to install from `tests/toolchains/sync`.
    pub sync: String,
    /// The nextest filterset that picks the job's tests. Empty picks all.
    pub filter: String,
    /// The part of the picked tests that the job runs, as `slice:1/3`. Empty
    /// runs all of them.
    pub partition: String,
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
pub fn crate_jobs(crates: Vec<CrateTests>) -> Vec<CrateJob> {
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

