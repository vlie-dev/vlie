// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_lsp_scheduling::priority::PriorityLayer;


/// REQ-1300, REQ-8796: the background budget is one smaller than the
/// job count, at least one, and never more than half the guard's limit
/// of 16 live snapshots, so a 16-CPU host's background work leaves an
/// update headroom.
#[test]
fn the_background_budget_leaves_half_the_guard_to_interactive_requests() {
    for (jobs, slots) in [(1, 1), (2, 1), (4, 3), (8, 7), (9, 8), (16, 8), (64, 8)] {
        let budget = PriorityLayer::for_jobs(vlie_analysis::Jobs::pool(jobs)).budget();
        assert_eq!(budget.slots(), slots, "jobs: {jobs}");
        assert_eq!(budget.taken(), 0, "jobs: {jobs}");
    }
}

/// REQ-1300, REQ-8796, REQ-9882: a batch beside its coordinator's
/// permit runs a worker on each permit free but the two it leaves for
/// requests, never waits for one, and gives its permits back when
/// it ends. The coordinator also participates.
#[test]
fn a_batch_runs_only_the_workers_the_budget_has_free() {
    let budget = PriorityLayer::new(8).budget();
    let coordinator = budget.pool().try_acquire_owned().unwrap();
    let batch = budget.workers(16);
    assert_eq!(batch.jobs(), vlie_analysis::Jobs::pool(6));
    assert_eq!(budget.taken(), 6, "two permits stay free for requests");
    assert_eq!(
        budget.workers(16).jobs(),
        vlie_analysis::Jobs::Serial,
        "a second batch takes none of the reserve, without waiting"
    );
    assert_eq!(budget.taken(), 6, "the second batch gave its permit back");
    let requests: Vec<_> = (0..2).map(|_| budget.pool().try_acquire_owned()).collect();
    assert!(
        requests.iter().all(Result::is_ok),
        "two requests start beside the batch"
    );
    drop((batch, requests));
    assert_eq!(budget.taken(), 1, "the batch gave its permits back");

    assert_eq!(budget.workers(3).jobs(), vlie_analysis::Jobs::pool(3));
    assert_eq!(budget.taken(), 1, "a dropped batch holds nothing");
    assert_eq!(budget.workers(1).jobs(), vlie_analysis::Jobs::Serial);

    let others: Vec<_> = (0..4)
        .map(|_| budget.pool().try_acquire_owned().unwrap())
        .collect();
    assert_eq!(
        budget.workers(16).jobs(),
        vlie_analysis::Jobs::pool(2),
        "one permit past the reserve allows two jobs"
    );
    assert_eq!(budget.taken(), 5, "the additional permit went back");
    drop((others, coordinator));
    assert_eq!(budget.taken(), 0);
}

/// REQ-1300: the coordinator and each extra worker fit inside the
/// budget while two permits stay available for requests.
#[test]
fn a_small_budget_reserves_two_request_permits() {
    for (slots, jobs) in [
        (3, vlie_analysis::Jobs::Serial),
        (4, vlie_analysis::Jobs::pool(2)),
        (5, vlie_analysis::Jobs::pool(3)),
    ] {
        let budget = PriorityLayer::new(slots).budget();
        let coordinator = budget.pool().try_acquire_owned().unwrap();
        assert_eq!(budget.workers(16).jobs(), jobs, "slots: {slots}");
        assert_eq!(budget.taken(), 1, "slots: {slots}");
        drop(coordinator);
    }
}
