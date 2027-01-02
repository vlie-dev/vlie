// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use vlie_analysis::driver::unit::run_unit;
use vlie_analysis::driver::{
    CostKey, DriverError, DriverEvent, Jobs, Schedule, UnitReport, diagnostics_for,
    diagnostics_for_costed, fan_out, order_by_cost, resume_with,
};
use vlie_salsa::SourceFile;
use vlie_salsa::TestDb;

fn files(sources: &[&str]) -> (TestDb, Vec<SourceFile>) {
    let mut db = TestDb::new();
    let units = sources.iter().map(|src| db.add_java(src).0).collect();
    // An unsealed workspace analyzes every file clean, which would let the
    // assertions below pass by comparing empty lists.
    db.seal_workspace();
    (db, units)
}

/// REQ-9887: a unit cancelled mid-round doesn't stop the others, and the
/// batch runs again on the next snapshot until a round finishes clean.
#[test]
fn a_cancelled_unit_requeues_the_batch_on_the_next_revision() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let (db, units) = files(&["class A {}", "class B {}", "class C {}"]);
    let round = Arc::new(AtomicUsize::new(0));
    let mut events = Vec::new();
    let flaky = units[1];
    let result = resume_with(
        || {
            round.fetch_add(1, Ordering::SeqCst);
            Some(db.db().clone())
        },
        &units,
        &Schedule::Given,
        Jobs::Serial,
        |_, event| events.push(Step::of(event)),
        {
            let round = round.clone();
            move |db, unit| {
                if unit == flaky && round.load(Ordering::SeqCst) == 1 {
                    return Err(DriverError::Cancelled);
                }
                run_unit(db, unit)
            }
        },
    )
    .unwrap();

    assert_eq!(result.reports.len(), 3);
    assert_eq!(
        events,
        [
            Step::Finished(0),
            Step::Cancelled(1),
            Step::Finished(2),
            Step::Requeued(1),
            Step::Finished(0),
            Step::Finished(1),
            Step::Finished(2),
        ]
    );
}

/// A [`DriverEvent`] without its report, to compare.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Step {
    Finished(usize),
    Cancelled(usize),
    Requeued(usize),
}

impl Step {
    fn of(event: DriverEvent<'_>) -> Self {
        match event {
            DriverEvent::Finished(index, _) => Step::Finished(index),
            DriverEvent::Cancelled(index) => Step::Cancelled(index),
            DriverEvent::Requeued { cancelled } => Step::Requeued(cancelled),
        }
    }
}

/// A round reports each finished unit on the calling thread in schedule
/// order, with the snapshot the round ran on, and returns caller order;
/// each round's snapshot is gone before the next is asked for.
#[test]
fn a_round_reports_each_unit_with_its_snapshot_in_schedule_order() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let (db, units) = files(&[
        "class A {}",
        "class B { Missing field; }",
        "class C {}",
        "class D {}",
    ]);
    let schedule = Schedule::PriorityFirst(vec![units[2], units[1]]);
    for jobs in [Jobs::Serial, Jobs::pool(2), Jobs::pool(4)] {
        let round = Arc::new(AtomicUsize::new(0));
        let caller = std::thread::current().id();
        let mut seen = Vec::new();
        let reports = resume_with(
            || {
                // Only the base handle is left once the round drops its own.
                assert_eq!(db.db().outstanding_snapshots(), 0, "{jobs:?}");
                round.fetch_add(1, Ordering::SeqCst);
                Some(db.db().clone())
            },
            &units,
            &schedule,
            jobs,
            |snapshot, event| {
                assert_eq!(std::thread::current().id(), caller);
                if let DriverEvent::Finished(index, report) = event {
                    assert!(report.unit == units[index]);
                    let text = report.unit.content(snapshot);
                    assert!(text.starts_with("class "), "{text}");
                }
                seen.push((round.load(Ordering::SeqCst), Step::of(event)));
            },
            {
                let round = round.clone();
                let flaky = units[1];
                move |db, unit| {
                    if unit == flaky && round.load(Ordering::SeqCst) == 1 {
                        return Err(DriverError::Cancelled);
                    }
                    run_unit(db, unit)
                }
            },
        )
        .unwrap();
        assert_eq!(
            seen,
            [
                (1, Step::Finished(2)),
                (1, Step::Cancelled(1)),
                (1, Step::Finished(0)),
                (1, Step::Finished(3)),
                (1, Step::Requeued(1)),
                (2, Step::Finished(2)),
                (2, Step::Finished(1)),
                (2, Step::Finished(0)),
                (2, Step::Finished(3)),
            ],
            "{jobs:?}"
        );
        let reports = reports.reports;
        assert!(reports.iter().map(|r| r.unit).eq(units.iter().copied()));
        assert!(!reports[1].diagnostics.is_empty(), "{jobs:?}");
    }
}

/// REQ-7385: analysis runs on at most `jobs` workers named
/// `vlie-analysis-{i}`, and `Jobs::Serial` runs on the calling thread.
#[test]
fn analysis_workers_never_exceed_jobs() {
    use parking_lot::Mutex;
    use std::collections::BTreeSet;
    use std::sync::Barrier;
    use std::sync::atomic::AtomicUsize;

    let (db, _) = files(&["class A {}"]);
    let caller = std::thread::current().id();
    for (jobs, items, threads) in [
        (Jobs::Serial, 5, 1),
        (Jobs::pool(2), 6, 2),
        (Jobs::pool(4), 12, 4),
        (Jobs::pool(8), 3, 3),
    ] {
        let order: Vec<usize> = (0..items).collect();
        // Every call waits for `threads` callers at once, so the pool
        // provably reaches its width and `peak` shows any excess.
        let rendezvous = Arc::new(Barrier::new(threads));
        let (active, peak) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let seen = Arc::new(Mutex::new(BTreeSet::new()));
        let mut delivered = Vec::new();
        fan_out(
            db.db(),
            jobs,
            &order,
            {
                let (peak, seen) = (peak.clone(), seen.clone());
                move |_, &item| {
                    let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(now, Ordering::SeqCst);
                    let thread = std::thread::current();
                    seen.lock().insert((
                        thread.id() == caller,
                        thread.name().unwrap_or_default().to_owned(),
                    ));
                    rendezvous.wait();
                    active.fetch_sub(1, Ordering::SeqCst);
                    Ok(item)
                }
            },
            |step, item| delivered.push((step, item)),
        )
        .unwrap();

        assert_eq!(peak.load(Ordering::SeqCst), threads, "{jobs:?}");
        assert_eq!(
            delivered,
            order.iter().copied().enumerate().collect::<Vec<_>>(),
            "{jobs:?}"
        );
        let seen = seen.lock();
        if threads == 1 {
            assert_eq!(seen.len(), 1, "{jobs:?}");
            assert!(seen.iter().all(|(on_caller, _)| *on_caller), "{jobs:?}");
        } else {
            assert_eq!(seen.len(), threads, "{jobs:?}");
            assert!(
                seen.iter()
                    .all(|(on_caller, name)| { !on_caller && name.starts_with("vlie-analysis-") }),
                "{seen:?}"
            );
        }
    }
}

/// REQ-9956: every worker of a batch, under either schedule, works in the
/// context of the batch's caller, which decides whose log its events go to.
#[test]
fn analysis_workers_work_in_the_context_of_their_batch() {
    use std::sync::Barrier;
    use vlie_runtime::context::{self, Context};

    const WORKERS: usize = 4;
    let db = TestDb::new();
    let seen_by_each_worker = || {
        // Every item waits for the others, so each worker runs one.
        let all_in = Arc::new(Barrier::new(WORKERS));
        let mut seen = Vec::new();
        fan_out(
            db.db(),
            Jobs::pool(WORKERS),
            &[(); WORKERS],
            move |_, ()| {
                all_in.wait();
                let context = context::current();
                Ok(context.and_then(|context| context.get::<u32>().map(|value| *value)))
            },
            |_, value| seen.push(value),
        )
        .unwrap();
        seen
    };
    let entered = Context::new(Arc::new(7_u32)).enter();
    assert_eq!(seen_by_each_worker(), [Some(7); WORKERS]);
    drop(entered);
    assert_eq!(seen_by_each_worker(), [None; WORKERS]);
}

/// A costed batch reports what an uncosted one does and records every body
/// and file it measured, and a later batch on a fresh database recalls
/// those costs by content and orders by them.
#[test]
fn a_costed_batch_records_what_it_measured_and_recalls_it_next_time() {
    use vlie_analysis::driver::CostLedger;
    use vlie_test_mocks::MemoryCostLedger;

    let sources = [
        "class A { void f() { undefined(); } int g() { return 1; } }",
        "class B { int h() { return 2; } }",
        "class C {}",
    ];
    let render = |reports: &[UnitReport]| -> Vec<Vec<String>> {
        reports
            .iter()
            .map(|r| r.diagnostics.iter().map(|d| format!("{d:?}")).collect())
            .collect()
    };
    let (db, units) = files(&sources);
    let plain = diagnostics_for(db.db(), &units, &Schedule::LongestFirst, Jobs::Serial).unwrap();
    assert!(plain.iter().any(|r| !r.diagnostics.is_empty()));

    let ledger = MemoryCostLedger::new();
    for jobs in [Jobs::Serial, Jobs::pool(2)] {
        let (db, units) = files(&sources);
        let costed = diagnostics_for_costed(db.db(), &units, jobs, &ledger).unwrap();
        assert_eq!(render(&costed), render(&plain));
    }
    let file_keys = sources.map(|text| CostKey::File(vlie_core::ContentHash::of(text)));
    assert!(ledger.recall(&file_keys).iter().all(Option::is_some));
    let plan = vlie_analysis::driver::longest_first::plan::Plan::estimate(
        db.db(),
        &units,
        |unit| vlie_analysis::driver::longest_first::plan::file_bodies(db.db(), unit),
        None,
    )
    .unwrap();
    let body_keys: Vec<_> = plan.bodies().iter().filter_map(|body| body.key).collect();
    assert!(
        body_keys.len() >= 3,
        "every body with source text has a key"
    );
    assert!(ledger.recall(&body_keys).iter().all(Option::is_some));

    // Pin the recorded file costs, then order a fresh database's files by
    // them: the content names the cost, not the database that measured it.
    let (fresh, fresh_units) = files(&sources);
    let file = |at: usize| CostKey::File(vlie_core::ContentHash::of(sources[at]));
    for (at, micros) in [(0, 10), (1, 900), (2, 50)] {
        ledger.record(&[(file(at), Duration::from_micros(micros))]);
    }
    assert_eq!(order_by_cost(fresh.db(), &fresh_units, &ledger), [1, 2, 0]);
    let again = diagnostics_for_costed(fresh.db(), &fresh_units, Jobs::Serial, &ledger).unwrap();
    assert_eq!(render(&again), render(&plain));
}
