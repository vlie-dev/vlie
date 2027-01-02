// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::task::Poll;

use futures::poll;
use vlie_analysis::Jobs;
use vlie_lsp_scheduling::priority::{Budget, PriorityLayer, Workers, scheduler};
use vlie_runtime::scheduler::Scheduler;

/// The budget a session shares with a scheduler of `slots` background
/// permits.
fn budget_of(slots: usize) -> Budget {
    let scheduler = Scheduler::new(slots, slots).unwrap();
    PriorityLayer::shared(&scheduler).budget()
}

/// REQ-1300, REQ-8796: the background budget is one smaller than the
/// job count, at least one, and never more than half the guard's limit
/// of 16 live snapshots, so a 16-CPU host's background work leaves an
/// update headroom.
#[test]
fn the_background_budget_leaves_half_the_guard_to_interactive_requests() {
    for (jobs, slots) in [
        (1, 1),
        (2, 1),
        (3, 2),
        (4, 3),
        (8, 7),
        (9, 8),
        (10, 8),
        (16, 8),
    ] {
        let budget = PriorityLayer::shared(&scheduler(Jobs::pool(jobs)).unwrap()).budget();
        assert_eq!(budget.slots(), slots, "jobs: {jobs}");
        assert_eq!(budget.taken(), 0, "jobs: {jobs}");
    }
}

/// REQ-1300: the sessions of a daemon share the scheduler's permits, so one
/// session's background work counts against another's.
#[test]
fn sessions_on_one_scheduler_share_its_permits() {
    let scheduler = Scheduler::new(4, 3).unwrap();
    let [first, second] = [0, 1].map(|_| PriorityLayer::shared(&scheduler).budget());
    let permit = first.pool().try_acquire_owned().unwrap();
    assert_eq!((first.taken(), second.taken()), (1, 1));
    drop(permit);
    assert_eq!((first.taken(), second.taken()), (0, 0));
    assert_eq!(budget_of(3).taken(), 0, "another scheduler has its own");
}

/// REQ-1300, REQ-8796, REQ-9882: a batch beside its coordinator's
/// permit runs a worker on each permit free but the two it leaves for
/// requests, never waits for one, and gives its permits back when
/// it ends. The coordinator also participates.
#[test]
fn a_batch_runs_only_the_workers_the_budget_has_free() {
    let budget = budget_of(8);
    let coordinator = budget.pool().try_acquire_owned().unwrap();
    let batch = budget.workers(16);
    assert_eq!(batch.jobs(), Jobs::pool(6));
    assert_eq!(budget.taken(), 6, "two permits stay free for requests");
    assert_eq!(
        budget.workers(16).jobs(),
        Jobs::Serial,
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

    let others: Vec<_> = (0..4)
        .map(|_| budget.pool().try_acquire_owned().unwrap())
        .collect();
    assert_eq!(
        budget.workers(16).jobs(),
        Jobs::pool(2),
        "one permit past the reserve allows two jobs"
    );
    assert_eq!(budget.taken(), 5, "the additional permit went back");
    drop((others, coordinator));
    assert_eq!(budget.taken(), 0);
}

/// A batch never runs more jobs than it has units for, its coordinator
/// included, and holds a permit for each job but that one.
#[test]
fn a_batch_takes_no_permit_it_has_no_unit_for() {
    let budget = budget_of(8);
    for (units, jobs, taken) in [
        (0, Jobs::Serial, 0),
        (1, Jobs::Serial, 0),
        (2, Jobs::pool(2), 1),
        (3, Jobs::pool(3), 2),
    ] {
        let batch = budget.workers(units);
        assert_eq!(batch.jobs(), jobs, "units: {units}");
        assert_eq!(budget.taken(), taken, "units: {units}");
    }
}

/// REQ-1300: the coordinator and each extra worker fit inside the
/// budget while two permits stay available for requests.
#[test]
fn a_small_budget_reserves_two_request_permits() {
    for (slots, jobs) in [
        (1, Jobs::Serial),
        (2, Jobs::Serial),
        (3, Jobs::Serial),
        (4, Jobs::pool(2)),
        (5, Jobs::pool(3)),
    ] {
        let budget = budget_of(slots);
        let coordinator = budget.pool().try_acquire_owned().unwrap();
        assert_eq!(budget.workers(16).jobs(), jobs, "slots: {slots}");
        assert_eq!(budget.taken(), 1, "slots: {slots}");
        drop(coordinator);
    }
}

/// REQ-1300: a batch on a budget that is already spent runs serially
/// instead of waiting for a permit.
#[test]
fn a_batch_on_a_spent_budget_runs_on_its_coordinator_alone() {
    let budget = budget_of(3);
    let spent: Vec<_> = (0..3)
        .map(|_| budget.pool().try_acquire_owned().unwrap())
        .collect();
    assert_eq!(budget.taken(), 3);
    assert_eq!(budget.workers(16).jobs(), Jobs::Serial);
    assert_eq!(budget.taken(), 3);
    drop(spent);
}

/// REQ-8796: a batch that unwinds, as an edit makes it, gives its workers'
/// permits back.
#[test]
fn a_batch_that_unwinds_gives_its_permits_back() {
    let budget = budget_of(8);
    let unwound = catch_unwind(AssertUnwindSafe(|| {
        let _batch = budget.workers(4);
        assert_eq!(budget.taken(), 3);
        resume_unwind(Box::new("an edit"));
    }));
    assert!(unwound.is_err());
    assert_eq!(budget.taken(), 0);
}

/// REQ-1300: a request that waits for a permit gets the next one, before
/// any batch that starts meanwhile.
#[tokio::test]
async fn a_waiting_request_gets_a_returned_permit_before_a_batch() {
    let budget = budget_of(4);
    let mut held: Vec<_> = (0..4)
        .map(|_| budget.pool().try_acquire_owned().unwrap())
        .collect();
    let mut request = Box::pin(budget.pool().acquire_owned());
    assert!(poll!(&mut request).is_pending());
    drop(held.pop());
    assert_eq!(budget.taken(), 4, "the permit went to the request");
    assert_eq!(budget.workers(16).jobs(), Jobs::Serial);
    assert!(matches!(poll!(request), Poll::Ready(Ok(_))));
}

/// REQ-1300: batches that start at once never take the two reserved permits
/// together, whichever of them is faster.
#[test]
fn batches_that_start_at_once_leave_the_reserve_alone() {
    let budget = budget_of(6);
    for round in 0..50 {
        let barrier = std::sync::Barrier::new(3);
        let batches: Vec<Workers> = std::thread::scope(|scope| {
            let start = || {
                barrier.wait();
                budget.workers(16)
            };
            let started = [0, 1, 2].map(|_| scope.spawn(start));
            started.map(|batch| batch.join().unwrap()).into()
        });
        let workers: usize = batches.iter().map(|batch| batch.jobs().threads() - 1).sum();
        assert!(workers <= 4, "round {round}: {workers} workers");
        assert_eq!(budget.taken(), workers, "round {round}");
        drop(batches);
        assert_eq!(budget.taken(), 0, "round {round}");
    }
}

/// A state without a budget runs its batches serially.
#[test]
fn a_batch_without_a_budget_is_serial() {
    assert_eq!(Workers::serial().jobs(), Jobs::Serial);
}
