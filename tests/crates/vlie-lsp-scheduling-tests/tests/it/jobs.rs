// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_lsp_scheduling::jobs::Jobs;

/// A result belongs to the job the workspace started last, so the
/// result of a job that a later one of its kind replaced is not delivered.
#[test]
fn a_later_job_of_the_kind_supersedes_the_earlier_one() {
    let mut jobs = Jobs::default();
    let first = jobs.start("publish");
    assert!(jobs.is_latest("publish", first));
    let second = jobs.start("publish");
    assert!(!jobs.is_latest("publish", first), "the late result is old");
    assert!(jobs.is_latest("publish", second));
}

/// Jobs of different kinds do different work, so neither ends the other.
#[test]
fn jobs_of_other_kinds_leave_a_result_its_owner() {
    let mut jobs = Jobs::default();
    let publish = jobs.start("publish");
    for _ in 0..3 {
        jobs.start("usage collection");
    }
    assert!(jobs.is_latest("publish", publish));
    assert!(!jobs.is_latest("usage collection", publish));
}

/// A generation counts the jobs of its kind, so no number that wasn't handed
/// out owns a result.
#[test]
fn generations_count_from_one_and_only_the_last_one_owns_a_result() {
    let mut jobs = Jobs::default();
    for generation in [0, 1] {
        assert!(!jobs.is_latest("rescan", generation), "{generation}");
    }
    let started: Vec<u64> = (0..3).map(|_| jobs.start("rescan")).collect();
    assert_eq!(started, [1, 2, 3]);
    for (generation, latest) in [(0, false), (2, false), (3, true), (4, false)] {
        assert_eq!(jobs.is_latest("rescan", generation), latest, "{generation}");
    }
}

#[test]
fn unstarted_job_kinds_reject_zero_one_and_arbitrary_generations() {
    let jobs = Jobs::default();
    for kind in [
        "",
        "publish",
        "rescan",
        "usage collection",
        "library refresh",
    ] {
        for generation in [0, 1, 2, 100, u64::MAX] {
            assert!(
                !jobs.is_latest(kind, generation),
                "unstarted {kind:?} at {generation}"
            );
        }
    }
}

#[test]
fn interleaved_starts_across_multiple_kinds_advance_each_kind_monotonically() {
    let mut jobs = Jobs::default();

    let p1 = jobs.start("publish");
    let u1 = jobs.start("usage");
    let l1 = jobs.start("library");
    assert_eq!((p1, u1, l1), (1, 1, 1));
    assert!(jobs.is_latest("publish", 1));
    assert!(jobs.is_latest("usage", 1));
    assert!(jobs.is_latest("library", 1));
    assert!(!jobs.is_latest("other", 1));

    // Advance `"usage"` to 5 and `"publish"` to 3 while `"library"` stays at 1.
    for expected in 2..=5 {
        assert_eq!(jobs.start("usage"), expected);
    }
    for expected in 2..=3 {
        assert_eq!(jobs.start("publish"), expected);
    }

    for g in 0..=6 {
        assert_eq!(jobs.is_latest("publish", g), g == 3, "publish gen {g}");
        assert_eq!(jobs.is_latest("usage", g), g == 5, "usage gen {g}");
        assert_eq!(jobs.is_latest("library", g), g == 1, "library gen {g}");
    }

    // Many monotonic starts on one kind invalidate every prior generation.
    for expected in 2..=64 {
        let next = jobs.start("library");
        assert_eq!(next, expected);
        assert!(!jobs.is_latest("library", expected - 1));
        assert!(jobs.is_latest("library", expected));
    }
    assert!(jobs.is_latest("publish", 3));
    assert!(jobs.is_latest("usage", 5));
}
