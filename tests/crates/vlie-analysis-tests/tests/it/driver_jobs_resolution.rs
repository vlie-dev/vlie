// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis::driver::{Jobs, JobsSource};

/// The flag outranks the environment, which outranks the configuration.
/// `0` asks for the detected count on the surface that says it, and a
/// `VLIE_JOBS` that is no number says nothing.
#[test]
fn the_first_surface_that_names_a_job_count_decides_it() {
    let auto = Jobs::auto();
    let cases = [
        (
            (Some(2), Some("3"), Some(4)),
            (Jobs::pool(2), JobsSource::Flag),
        ),
        ((None, Some("3"), Some(4)), (Jobs::pool(3), JobsSource::Env)),
        ((None, Some(" 3 "), None), (Jobs::pool(3), JobsSource::Env)),
        ((None, None, Some(4)), (Jobs::pool(4), JobsSource::Config)),
        ((None, None, None), (auto, JobsSource::Auto)),
        ((Some(0), Some("3"), Some(4)), (auto, JobsSource::Flag)),
        ((None, Some("0"), Some(4)), (auto, JobsSource::Env)),
        ((None, None, Some(0)), (auto, JobsSource::Config)),
        (
            (None, Some("many"), Some(4)),
            (Jobs::pool(4), JobsSource::Config),
        ),
        ((None, Some("-1"), None), (auto, JobsSource::Auto)),
        ((Some(1), None, None), (Jobs::Serial, JobsSource::Flag)),
    ];
    for ((flag, env, config), expected) in cases {
        assert_eq!(
            vlie_analysis::driver::schedule::jobs_from(flag, env, config),
            expected,
            "--jobs {flag:?}, VLIE_JOBS {env:?}, [analysis] jobs {config:?}"
        );
    }
}
