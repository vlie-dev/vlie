// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How many workers a batch gets from the scheduler it runs on, and what
//! happens to them when it ends early.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::thread::ThreadId;

use rustc_hash::FxHashSet;
use vlie_analysis::driver::{DriverError, Jobs, fan_out};
use vlie_analysis::{Schedule, diagnostics_for};
use vlie_runtime::scheduler::{Lane, Scheduler};
use vlie_salsa::TestDb;

/// Run `work` on a thread of `scheduler` in `lane`, as a request does.
fn on_lane<T: Send + 'static>(
    scheduler: &Scheduler,
    lane: Lane,
    work: impl FnOnce() -> T + Send + 'static,
) -> std::thread::Result<T> {
    scheduler
        .submit(lane, work)
        .blocking_recv()
        .expect("the request ran")
}

/// The threads other than the calling one that run the items of a pass of
/// four jobs. Each item waits until `width` of them run at once.
fn helpers(width: usize) -> usize {
    let db = TestDb::new();
    let all_in = Barrier::new(width);
    let caller = std::thread::current().id();
    let mut threads: FxHashSet<ThreadId> = FxHashSet::default();
    fan_out(
        db.db(),
        Jobs::pool(4),
        &[0; 12],
        move |_, _| {
            all_in.wait();
            Ok(std::thread::current().id())
        },
        |_, thread| {
            threads.insert(thread);
        },
    )
    .unwrap();
    threads.remove(&caller);
    threads.len()
}

/// A request a person waits for analyzes on its own thread, so it takes no
/// worker from the others.
#[test]
fn an_interactive_pass_stays_on_its_thread() {
    let scheduler = Scheduler::new(4, 2).unwrap();
    assert_eq!(
        on_lane(&scheduler, Lane::Interactive, || helpers(1)).unwrap(),
        0
    );
}

/// Work in the background got its permits when its database handles were
/// cloned, so it takes its workers without asking for more.
#[test]
fn a_background_pass_takes_workers_without_permits() {
    let scheduler = Scheduler::new(4, 3).unwrap();
    let batch = scheduler.batch();
    let taken = batch.available_permits();
    let held = batch
        .try_acquire_many_owned(taken.try_into().unwrap())
        .unwrap();
    assert_eq!(
        on_lane(&scheduler, Lane::Background, || helpers(4)).unwrap(),
        3
    );
    drop(held);
}

/// A batch takes the permits that are free and doesn't wait for others: with
/// none free it runs on its own thread, and it gives back what it took.
#[test]
fn a_batch_pass_takes_only_the_permits_that_are_free() {
    for (held, width) in [(4, 1), (3, 2), (2, 3), (1, 4)] {
        let scheduler = Scheduler::new(4, 1).unwrap();
        let batch = scheduler.batch();
        let _held = batch.clone().try_acquire_many_owned(held).unwrap();
        let free = batch.available_permits();
        let found = on_lane(&scheduler, Lane::Batch, move || helpers(width)).unwrap();
        assert_eq!(found, width - 1, "{held} permits were held");
        assert_eq!(batch.available_permits(), free, "{held} permits were held");
    }
}

/// A worker's panic ends the pass as that panic on the request's thread, and
/// one item's error as that error, with the permits given back either way.
#[test]
fn a_failed_worker_ends_a_shared_pass() {
    for panics in [true, false] {
        let scheduler = Scheduler::new(2, 1).unwrap();
        let batch = scheduler.batch();
        let free = batch.available_permits();
        let ended = on_lane(&scheduler, Lane::Batch, move || {
            let db = TestDb::new();
            let request = std::thread::current().id();
            let both_in = Barrier::new(2);
            fan_out(
                db.db(),
                Jobs::pool(2),
                &[0, 1],
                move |_, _| {
                    both_in.wait();
                    if std::thread::current().id() == request {
                        Ok(())
                    } else if panics {
                        std::panic::resume_unwind(Box::new("the worker broke"))
                    } else {
                        Err(DriverError::Cancelled)
                    }
                },
                |_, ()| {},
            )
        });
        if panics {
            let payload = ended.expect_err("the panic reaches the request");
            assert_eq!(payload.downcast_ref::<&str>(), Some(&"the worker broke"));
        } else {
            assert_eq!(ended.unwrap(), Err(DriverError::Cancelled));
        }
        assert_eq!(batch.available_permits(), free, "panics={panics}");
    }
}

/// An error on the request's own thread stops the pass: the items after the
/// one each thread holds are never started.
#[test]
fn an_error_stops_the_items_that_are_left() {
    let scheduler = Scheduler::new(2, 1).unwrap();
    let started = Arc::new(AtomicUsize::new(0));
    let counted = started.clone();
    let ended = on_lane(&scheduler, Lane::Batch, move || {
        let db = TestDb::new();
        let both_in = Barrier::new(2);
        fan_out(
            db.db(),
            Jobs::pool(2),
            &[0; 50],
            move |_, _| -> Result<(), DriverError> {
                counted.fetch_add(1, Ordering::SeqCst);
                both_in.wait();
                Err(DriverError::Cancelled)
            },
            |_, ()| panic!("nothing succeeded"),
        )
    });
    assert_eq!(ended.unwrap(), Err(DriverError::Cancelled));
    assert_eq!(started.load(Ordering::SeqCst), 2);
}

/// Both schedules report on a shared scheduler what they report alone, in
/// the caller's order.
#[test]
fn a_shared_pass_reports_what_a_serial_one_does() {
    let sources = [
        "interface A { default int a() { return true; } default int b() { return missing; } }",
        "class B {}",
        "class C { Missing f; }",
    ];
    let kotlin = "fun f(): Int = missing\nval x: Int = true";
    let codes = move |schedule: &Schedule, jobs| {
        let mut db = TestDb::new();
        let mut units: Vec<_> = sources.iter().map(|source| db.add_java(source).0).collect();
        units.extend([units[0], db.add_kotlin(kotlin).0]);
        db.seal_workspace();
        let reports = diagnostics_for(db.db(), &units, schedule, jobs).unwrap();
        assert!(reports.iter().map(|report| report.unit).eq(units));
        reports
            .iter()
            .map(|report| report.diagnostics.iter().map(|d| d.code()).collect())
            .collect::<Vec<Vec<_>>>()
    };
    let expected = [
        vec!["J08001", "J06004"],
        vec![],
        vec!["J06007"],
        vec!["J08001", "J06004"],
        vec!["K06004", "K08001"],
    ];
    for schedule in [Schedule::Given, Schedule::LongestFirst] {
        assert_eq!(codes(&schedule, Jobs::Serial), expected, "{schedule:?}");
        for lane in [Lane::Interactive, Lane::Batch, Lane::Background] {
            let scheduler = Scheduler::new(4, 2).unwrap();
            let schedule = schedule.clone();
            let name = format!("{schedule:?} in {lane:?}");
            let found = on_lane(&scheduler, lane, move || codes(&schedule, Jobs::pool(3)));
            assert_eq!(found.unwrap(), expected, "{name}");
        }
    }
}
