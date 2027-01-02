// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a job count is chosen and named, and how a schedule shows in a log.

use vlie_analysis::driver::{Jobs, JobsSource, Schedule, resolve_jobs};
use vlie_salsa::TestDb;

/// One worker and none are the serial path, so there is one way to say it.
#[test]
fn a_pool_has_at_least_two_workers() {
    for (requested, jobs, threads) in [
        (0, Jobs::Serial, 1),
        (1, Jobs::Serial, 1),
        (2, Jobs::Pool(2.try_into().unwrap()), 2),
        (64, Jobs::Pool(64.try_into().unwrap()), 64),
    ] {
        assert_eq!(Jobs::pool(requested), jobs, "{requested}");
        assert_eq!(jobs.threads(), threads, "{requested}");
    }
    assert_eq!(Jobs::default(), Jobs::Serial);
}

/// The detected count is what the system grants this process, and not the
/// processors of the host.
#[test]
fn the_detected_count_is_what_the_system_grants() {
    let granted = std::thread::available_parallelism().map_or(1, usize::from);
    assert_eq!(Jobs::auto().threads(), granted);
}

/// The line `vlie check` prints names the count and the surface it came
/// from, and one worker is one job.
#[test]
fn a_source_is_named_with_its_count() {
    for (source, jobs, shown) in [
        (JobsSource::Flag, Jobs::Serial, "1 job (--jobs)"),
        (JobsSource::Flag, Jobs::pool(2), "2 jobs (--jobs)"),
        (JobsSource::Env, Jobs::pool(3), "3 jobs (VLIE_JOBS)"),
        (
            JobsSource::Config,
            Jobs::pool(4),
            "4 jobs ([analysis] jobs)",
        ),
        (JobsSource::Auto, Jobs::pool(8), "8 jobs (auto-detected)"),
    ] {
        assert_eq!(source.describe(jobs), shown);
    }
}

/// The command line decides whatever this process's environment says.
#[test]
fn the_command_line_outranks_the_process_environment() {
    assert_eq!(
        resolve_jobs(Some(3), Some(2)),
        (Jobs::pool(3), JobsSource::Flag)
    );
}

/// A log line of a schedule names its policy and how many units it puts
/// first, because a unit's handle says nothing readable.
#[test]
fn a_schedule_is_logged_by_its_policy() {
    let mut db = TestDb::new();
    let first = vec![db.add_java("class A {}").0, db.add_java("class B {}").0];
    for (schedule, shown) in [
        (Schedule::Given, "Given"),
        (Schedule::LongestFirst, "LongestFirst"),
        (
            Schedule::PriorityFirst(Vec::new()),
            "PriorityFirst(0 units)",
        ),
        (Schedule::PriorityFirst(first), "PriorityFirst(2 units)"),
    ] {
        assert_eq!(format!("{schedule:?}"), shown);
    }
    assert_eq!(format!("{:?}", Schedule::default()), "Given");
}
