// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a batch runs, what it hands out on the way, and how it ends.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use parking_lot::Mutex;
use vlie_analysis::driver::unit::run_unit;
use vlie_analysis::driver::{DriverEvent, fan_out, resume_with};
use vlie_analysis::{
    CostKey, DriverError, Jobs, PHASE_TARGET, Schedule, diagnostics_for, diagnostics_for_costed,
    diagnostics_for_streaming_at, diagnostics_resuming,
};
use vlie_salsa::AvailabilityLevel::{FullSemantic, FullyParsed, OpenFilesParsed};
use vlie_salsa::{CallCancellation, SourceFile, TestDb, VlieDatabase};
use vlie_test_mocks::MemoryCostLedger;

type Logs = Arc<Mutex<Option<Vec<String>>>>;

fn logged(sources: &[&str]) -> (TestDb, Vec<SourceFile>, Logs) {
    let logs: Logs = Arc::default();
    let mut db = TestDb::with_logs(logs.clone());
    let units = sources.iter().map(|source| db.add_java(source).0).collect();
    db.seal_workspace();
    (db, units, logs)
}

/// An empty batch is done at once: no query runs, nothing is delivered, and
/// the ledger is left alone.
#[test]
fn an_empty_batch_runs_nothing() {
    let (db, _, logs) = logged(&["class A {}"]);
    *logs.lock() = Some(Vec::new());
    for schedule in [
        Schedule::Given,
        Schedule::LongestFirst,
        Schedule::PriorityFirst(Vec::new()),
    ] {
        for level in [OpenFilesParsed, FullSemantic] {
            let jobs = Jobs::pool(2);
            let reports =
                diagnostics_for_streaming_at(db.db(), &[], &schedule, jobs, level, |_, _| {
                    panic!("there is no unit to deliver")
                });
            assert_eq!(reports.unwrap().len(), 0, "{schedule:?} at {level:?}");
        }
    }
    let ledger = MemoryCostLedger::new();
    let costed = diagnostics_for_costed(db.db(), &[], Jobs::pool(2), &ledger);
    assert_eq!(costed.unwrap().len(), 0);
    assert!(ledger.take_recalled_batches().is_empty() && ledger.take_recorded_batches().is_empty());
    assert_eq!(logs.lock().take().unwrap(), Vec::<String>::new());
}

/// The level of a batch decides which stages run, under each schedule:
/// before full availability no body is inferred, so the longest-first
/// schedule has no body to force either.
#[test]
fn a_batch_runs_the_stages_of_its_level() {
    let source = "import p.Gone;\nclass A { int f() { return true } }";
    for schedule in [Schedule::Given, Schedule::LongestFirst] {
        for (level, codes) in [
            (OpenFilesParsed, &["J01001"][..]),
            (FullyParsed, &["J01001"]),
            (FullSemantic, &["J03001", "J08001", "J01001"]),
        ] {
            let (db, units, logs) = logged(&[source]);
            *logs.lock() = Some(Vec::new());
            let jobs = Jobs::Serial;
            let reports =
                diagnostics_for_streaming_at(db.db(), &units, &schedule, jobs, level, |_, _| {})
                    .unwrap();
            let found: Vec<_> = reports[0].diagnostics.iter().map(|d| d.code()).collect();
            assert_eq!(found, codes, "{schedule:?} at {level:?}");
            assert!(!reports[0].capped, "a level asked for is no cap");
            let inferred = logs.lock().take().unwrap().join("\n").contains("inference");
            assert_eq!(inferred, level == FullSemantic, "{schedule:?} at {level:?}");
        }
    }
}

/// The server's rounds run at the level they are given as well.
#[test]
fn a_round_runs_the_stages_of_its_level() {
    for (level, found) in [(FullyParsed, 0), (FullSemantic, 1)] {
        let (db, units, _) = logged(&["class A { int f() { return true; } }"]);
        let finished = AtomicUsize::new(0);
        let round = diagnostics_resuming(
            || Some(db.db().clone()),
            &units,
            &Schedule::Given,
            Jobs::Serial,
            level,
            |_, event| {
                assert!(matches!(event, DriverEvent::Finished(0, _)));
                finished.fetch_add(1, Ordering::Relaxed);
            },
        )
        .unwrap();
        assert_eq!(round.reports[0].diagnostics.len(), found, "{level:?}");
        assert_eq!(finished.into_inner(), 1);
    }
}

/// The server's empty batch answers on a snapshot of the latest revision,
/// because its caller reads other things there, and ends like any other
/// where no snapshot is wanted any more.
#[test]
fn an_empty_round_takes_one_snapshot() {
    let (db, _, _) = logged(&["class A {}"]);
    for wanted in [true, false] {
        let mut taken = 0;
        let result = diagnostics_resuming(
            || {
                taken += 1;
                wanted.then(|| db.db().clone())
            },
            &[],
            &Schedule::Given,
            Jobs::pool(2),
            FullSemantic,
            |_, _| panic!("an empty batch has no event"),
        );
        assert_eq!(taken, 1);
        match result {
            Ok(round) => assert!(wanted && round.reports.is_empty()),
            Err(error) => {
                assert!(!wanted);
                assert_eq!(error, DriverError::Cancelled);
            }
        }
    }
}

/// What a run of rounds reported, without the reports.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Finished(usize),
    Cancelled(usize),
    Requeued(usize),
}

fn step(event: DriverEvent<'_>) -> Step {
    match event {
        DriverEvent::Finished(index, _) => Step::Finished(index),
        DriverEvent::Cancelled(index) => Step::Cancelled(index),
        DriverEvent::Requeued { cancelled } => Step::Requeued(cancelled),
    }
}

/// A round counts every unit it lost, and rounds follow until one loses
/// none or no snapshot is wanted any more, which ends the run although
/// units had finished.
#[test]
fn rounds_follow_until_one_is_clean_or_unwanted() {
    let (db, units, _) = logged(&["class A {}", "class B {}", "class C {}"]);
    // The units cancelled in each round, and how many snapshots there are.
    let lossy = [
        vec![Step::Cancelled(0), Step::Finished(1), Step::Cancelled(2)],
        vec![Step::Finished(0), Step::Finished(1), Step::Cancelled(2)],
        vec![Step::Finished(0), Step::Finished(1), Step::Finished(2)],
    ];
    for snapshots in 0..=3 {
        let rounds = Arc::new(AtomicUsize::new(0));
        let mut events = Vec::new();
        let result = resume_with(
            || {
                let round = rounds.fetch_add(1, Ordering::SeqCst);
                (round < snapshots).then(|| db.db().clone())
            },
            &units,
            &Schedule::Given,
            Jobs::Serial,
            |_, event| events.push(step(event)),
            {
                let (rounds, units) = (rounds.clone(), units.clone());
                move |db: &VlieDatabase, unit| {
                    let round = rounds.load(Ordering::SeqCst);
                    let lost = match round {
                        1 => unit != units[1],
                        2 => unit == units[2],
                        _ => false,
                    };
                    if lost {
                        Err(DriverError::Cancelled)
                    } else {
                        run_unit(db, unit)
                    }
                }
            },
        );
        let mut expected = Vec::new();
        for (round, lost) in lossy.iter().zip([2, 1, 0]).take(snapshots) {
            expected.extend(round.iter().map(|step| match step {
                Step::Finished(index) => Step::Finished(*index),
                Step::Cancelled(index) => Step::Cancelled(*index),
                Step::Requeued(count) => Step::Requeued(*count),
            }));
            expected.extend((lost > 0).then_some(Step::Requeued(lost)));
        }
        assert_eq!(events, expected, "{snapshots} snapshots");
        assert_eq!(result.is_ok(), snapshots == 3, "{snapshots} snapshots");
        // The fourth snapshot is never asked for.
        let asked = rounds.load(Ordering::SeqCst);
        assert_eq!(asked, (snapshots + 1).min(3));
    }
}

/// Without items there is no work and no delivery, on the caller or a pool.
#[test]
fn a_pass_over_nothing_does_nothing() {
    let db = TestDb::new();
    for jobs in [Jobs::Serial, Jobs::pool(4)] {
        let done = fan_out(
            db.db(),
            jobs,
            &[] as &[usize],
            |_, _| -> Result<(), DriverError> { panic!("there is no item") },
            |_, ()| panic!("there is no result"),
        );
        assert_eq!(done, Ok(()), "{jobs:?}");
    }
}

/// The first failed item ends a pass. What was delivered by then is a
/// prefix, in order, and the serial path starts no item after it.
#[test]
fn a_failed_item_ends_the_pass_after_a_prefix() {
    const FAILED: usize = 3;
    let db = TestDb::new();
    let items: Vec<usize> = (0..40).collect();
    for jobs in [Jobs::Serial, Jobs::pool(2), Jobs::pool(4)] {
        let started = Arc::new(AtomicUsize::new(0));
        let mut delivered = Vec::new();
        let result = fan_out(
            db.db(),
            jobs,
            &items,
            {
                let started = started.clone();
                move |_, &item| {
                    started.fetch_add(1, Ordering::SeqCst);
                    if item == FAILED {
                        Err(DriverError::Cancelled)
                    } else {
                        Ok(item * 10)
                    }
                }
            },
            |step, value| delivered.push((step, value)),
        );
        assert_eq!(result, Err(DriverError::Cancelled), "{jobs:?}");
        assert!(delivered.len() <= FAILED, "{jobs:?}: {delivered:?}");
        assert!(
            delivered
                .iter()
                .enumerate()
                .all(|(at, &(step, value))| at == step && value == at * 10),
            "{jobs:?}: {delivered:?}"
        );
        if jobs == Jobs::Serial {
            assert_eq!(delivered.len(), FAILED);
            assert_eq!(started.load(Ordering::SeqCst), FAILED + 1);
        }
    }
}

/// A worker's panic ends the pass as that panic on the calling thread, once
/// every worker has stopped.
#[test]
fn a_workers_panic_reaches_the_caller() {
    let db = TestDb::new();
    let running = Arc::new(AtomicUsize::new(0));
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        fan_out(
            db.db(),
            Jobs::pool(2),
            &[0, 1, 2, 3],
            {
                let running = running.clone();
                move |_, &item: &usize| {
                    running.fetch_add(1, Ordering::SeqCst);
                    let _done = scopeguard(&running);
                    if item == 1 {
                        std::panic::resume_unwind(Box::new("the item broke"));
                    }
                    Ok(item)
                }
            },
            |_, _| {},
        )
    }));
    let payload = unwound.expect_err("the panic reaches the caller");
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"the item broke"));
    assert_eq!(running.load(Ordering::SeqCst), 0);
}

/// Lowers `running` when an item ends, however it ends.
fn scopeguard(running: &AtomicUsize) -> impl Drop + '_ {
    struct Done<'a>(&'a AtomicUsize);
    impl Drop for Done<'_> {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
    Done(running)
}

/// A batch asks its ledger once, for the bodies it has a name for, and hands
/// it what it measured once, after the last unit.
#[test]
fn a_costed_batch_asks_and_tells_its_ledger_once() {
    let (db, units, _) = logged(&[
        "interface A { default int a() { return 1; } default int b() { return 2; } }",
        "interface B {}",
    ]);
    let ledger = MemoryCostLedger::new();
    diagnostics_for_costed(db.db(), &units, Jobs::Serial, &ledger).unwrap();
    let asked = ledger.take_recalled_batches();
    let [keys] = &asked[..] else {
        panic!("one question: {asked:?}");
    };
    assert_eq!(keys.len(), 2);
    assert!(keys.iter().all(|key| matches!(key, CostKey::Body(_))));

    let given = ledger.take_recorded_batches();
    let [measured] = &given[..] else {
        panic!("one answer: {given:?}");
    };
    let (bodies, files): (Vec<_>, Vec<_>) = measured
        .iter()
        .map(|&(key, _)| key)
        .partition(|key| matches!(key, CostKey::Body(_)));
    assert_eq!(&bodies, keys);
    assert_eq!(
        files,
        units
            .iter()
            .map(|unit| CostKey::File(unit.content_hash(db.db())))
            .collect::<Vec<_>>()
    );
}

/// A batch that is abandoned measured nothing worth keeping.
#[test]
fn a_cancelled_costed_batch_records_nothing() {
    let cancellation = Arc::new(CallCancellation::default());
    let mut db = TestDb::with_event_hook({
        let cancellation = Arc::clone(&cancellation);
        move |event| {
            if matches!(event.kind, salsa::EventKind::WillExecute { .. })
                && format!("{:?}", event.kind).contains("inference")
            {
                cancellation.cancel();
            }
        }
    });
    let unit = db.add_java("class A { int a() { return 1; } }").0;
    db.seal_workspace();
    let mut bound = db.db().clone();
    bound.set_call(Some(cancellation));
    let ledger = MemoryCostLedger::new();
    let result = diagnostics_for_costed(&bound, &[unit], Jobs::Serial, &ledger);
    assert!(matches!(result, Err(DriverError::Cancelled)));
    assert_eq!(
        ledger.take_recalled_batches().len(),
        1,
        "the batch had been planned"
    );
    assert!(ledger.take_recorded_batches().is_empty());
}

/// `VLIE_PHASES` shows the two phases of a longest-first batch, with the
/// bodies it costed, and the other schedules have no phase to show.
#[test]
fn a_longest_first_batch_logs_its_phases() {
    use tracing_subscriber::layer::{Context, SubscriberExt as _};

    struct Phases(Arc<Mutex<Vec<String>>>);
    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Phases {
        fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
            struct Message(String);
            impl tracing::field::Visit for Message {
                fn record_debug(
                    &mut self,
                    field: &tracing::field::Field,
                    value: &dyn std::fmt::Debug,
                ) {
                    if field.name() == "message" {
                        self.0 = format!("{value:?}");
                    }
                }
            }
            if event.metadata().target() == PHASE_TARGET {
                let mut message = Message(String::new());
                event.record(&mut message);
                self.0.lock().push(message.0);
            }
        }
    }

    // With a single dispatcher alive, `tracing` decides whether an event is
    // on from the thread that reaches it first, which can be another test's.
    let _second = tracing::Dispatch::new(tracing_subscriber::registry());
    for (schedule, phases) in [
        (Schedule::Given, &[][..]),
        (Schedule::LongestFirst, &["estimate", "analyze"]),
    ] {
        let (db, units, _) =
            logged(&["interface A { default int a() { return 1; } default void b() {} }"]);
        let shown = Arc::new(Mutex::new(Vec::new()));
        let subscriber = tracing_subscriber::registry().with(Phases(Arc::clone(&shown)));
        tracing::subscriber::with_default(subscriber, || {
            diagnostics_for(db.db(), &units, &schedule, Jobs::Serial).unwrap();
        });
        let shown = shown.lock();
        assert_eq!(shown.len(), phases.len(), "{schedule:?}: {shown:?}");
        for (line, phase) in shown.iter().zip(phases) {
            assert!(line.contains(&format!("[phase] {phase} ")), "{line}");
        }
        if let [estimate, _] = &shown[..] {
            assert!(estimate.ends_with(" n=2"), "two bodies: {estimate}");
        }
    }
}
