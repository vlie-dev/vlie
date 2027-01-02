// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! When a session with open documents gives mapped workspace pages back
//! (REQ-9897).

use std::time::{Duration, Instant};

use vlie_lsp_memory::Idle;

const MIB: u64 = 1 << 20;
/// How long a release that freed nothing holds the next one back.
const RETRY: Duration = Duration::from_secs(1);

fn idle(memory_limit: usize) -> Idle {
    let mut idle = Idle::default();
    idle.configure(None, memory_limit, None);
    idle
}

#[test]
fn a_release_starts_at_three_quarters_of_the_limit() {
    let now = Instant::now();
    for (limit, threshold) in [(400, 300 * MIB), (1, 786_432), (1907, 1_499_725_824)] {
        let idle = idle(limit);
        assert!(!idle.page_release_due(now, 0), "{limit} MiB");
        assert!(!idle.page_release_due(now, threshold - 1), "{limit} MiB");
        assert!(idle.page_release_due(now, threshold), "{limit} MiB");
        assert!(idle.page_release_due(now, u64::MAX), "{limit} MiB");
    }
}

#[test]
fn a_limit_of_zero_releases_nothing() {
    let now = Instant::now();
    let mut idle = idle(0);
    assert!(!idle.page_release_due(now, u64::MAX));
    idle.pages_released(now, 10, Some(10));
    assert!(!idle.page_release_due(now + RETRY, u64::MAX));
}

/// A release that left resident memory where it was, or higher, is tried
/// again after a second and no sooner.
#[test]
fn a_release_that_freed_nothing_waits_a_second() {
    let now = Instant::now();
    for after in [310, 311] {
        let mut idle = idle(400);
        idle.pages_released(now, 310 * MIB, Some(after * MIB));
        for (elapsed, due) in [
            (Duration::ZERO, false),
            (RETRY - Duration::from_nanos(1), false),
            (RETRY, true),
            (2 * RETRY, true),
        ] {
            assert_eq!(
                idle.page_release_due(now + elapsed, after * MIB),
                due,
                "{after} MiB left, after {elapsed:?}"
            );
        }
        assert!(
            !idle.page_release_due(now + RETRY, 300 * MIB - 1),
            "the headroom is back"
        );
    }
}

#[test]
fn a_release_that_freed_memory_holds_nothing_back() {
    let now = Instant::now();
    let mut idle = idle(400);
    idle.pages_released(now, 310 * MIB, Some(310 * MIB - 1));
    assert!(idle.page_release_due(now, 310 * MIB));
    // It also ends the delay of an earlier release that freed nothing.
    idle.pages_released(now, 310 * MIB, Some(310 * MIB));
    assert!(!idle.page_release_due(now, 310 * MIB));
    idle.pages_released(now, 400 * MIB, Some(310 * MIB));
    assert!(idle.page_release_due(now, 310 * MIB));
}

/// Without a reading after it, nothing says that the release failed.
#[test]
fn a_release_without_a_reading_holds_nothing_back() {
    let now = Instant::now();
    let mut idle = idle(400);
    idle.pages_released(now, 310 * MIB, None);
    assert!(idle.page_release_due(now, 310 * MIB));
}

/// The pages a release found absent can fault back in, which shows as growth
/// of a sixteenth of the limit over what the release left.
#[test]
fn growth_after_a_failed_release_ends_its_delay() {
    let now = Instant::now();
    let mut idle = idle(400);
    idle.pages_released(now, 300 * MIB, Some(310 * MIB));
    assert!(!idle.page_release_due(now, 335 * MIB - 1));
    assert!(idle.page_release_due(now, 335 * MIB));
}

#[test]
fn a_new_limit_forgets_a_failed_release_and_the_same_limit_keeps_it() {
    let now = Instant::now();
    let mut idle = idle(400);
    idle.pages_released(now, 310 * MIB, Some(310 * MIB));
    idle.configure(Some(2), 400, Some(7));
    assert!(!idle.page_release_due(now, 310 * MIB), "the same limit");
    idle.configure(Some(2), 401, Some(7));
    assert!(idle.page_release_due(now, 310 * MIB), "a new limit");
}
