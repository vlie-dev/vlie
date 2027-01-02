// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use parking_lot::{Condvar, Mutex};

use smol_str::SmolStr;
use vlie_salsa::Db as _;
use vlie_test_mocks::TestDb;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use vlie_analysis::driver::longest_first::plan::{Plan, file_bodies};
use vlie_analysis::driver::longest_first::{Meter, run};
use vlie_analysis::driver::unit::{PANIC_SUMMARY, run_unit, run_unit_with};
use vlie_analysis::driver::{CostKey, CostLedger, DriverError, Jobs, UnitReport};
use vlie_salsa::SourceFile;

/// Long enough that only a missing worker reaches it.
const LATCH_TIMEOUT: Duration = Duration::from_secs(5);

fn files(sources: &[&str]) -> (TestDb, Vec<SourceFile>) {
    let mut db = TestDb::new();
    let units = sources.iter().map(|src| db.add_java(src).0).collect();
    // An unsealed workspace analyzes every file clean, which would let the
    // assertions below pass by comparing empty lists.
    db.seal_workspace();
    (db, units)
}

fn plan_of(db: &TestDb, units: &[SourceFile]) -> Plan {
    Plan::estimate(db.db(), units, |unit| file_bodies(db.db(), unit), None).unwrap()
}

fn render(reports: &[UnitReport]) -> Vec<Vec<String>> {
    reports
        .iter()
        .map(|r| r.diagnostics.iter().map(|d| format!("{d:?}")).collect())
        .collect()
}

/// Whether `report` is one internal error and nothing else.
fn is_internal_error(report: &UnitReport) -> bool {
    matches!(
        &report.diagnostics[..],
        [only] if only.kind == vlie_diagnostics::DiagnosticKind::JInternalError
            && only.args.get(1).map(SmolStr::as_str) == Some(PANIC_SUMMARY)
    )
}

/// REQ-7385: the schedule `vlie check` runs forces and collects on at
/// most `jobs` workers named `vlie-analysis-{i}`, and `Jobs::Serial` runs
/// on the calling thread.
#[test]
fn analysis_workers_never_exceed_jobs() {
    let caller = std::thread::current().id();
    for (jobs, count, threads) in [
        (Jobs::Serial, 4, 1),
        (Jobs::pool(2), 6, 2),
        (Jobs::pool(4), 12, 4),
        (Jobs::pool(8), 3, 3),
    ] {
        let sources: Vec<String> = (0..count)
            .map(|i| format!("interface F{i} {{ default int f() {{ return {i}; }} }}"))
            .collect();
        let sources: Vec<&str> = sources.iter().map(String::as_str).collect();
        let (db, units) = files(&sources);
        let plan = plan_of(&db, &units);
        // Every forced body waits for `threads` callers at once, so the
        // pool provably reaches its width and `peak` shows any excess.
        let rendezvous = std::sync::Barrier::new(threads);
        let (active, peak) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let seen = Mutex::new(Vec::new());
        let observe = || {
            let now = active.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(now, Ordering::SeqCst);
            let thread = std::thread::current();
            let worker = (
                thread.id() == caller,
                thread.name().unwrap_or_default().to_owned(),
            );
            let mut seen = seen.lock();
            if !seen.contains(&worker) {
                seen.push(worker);
            }
        };
        run(
            db.db(),
            &plan,
            &Meter::new(&plan),
            jobs,
            |db, _, func| {
                observe();
                rendezvous.wait();
                vlie_inference_bodies::inference(db, func);
                active.fetch_sub(1, Ordering::SeqCst);
            },
            |db, unit| {
                observe();
                let report = run_unit(db, unit);
                active.fetch_sub(1, Ordering::SeqCst);
                report
            },
            |_, _| {},
        )
        .unwrap();

        assert_eq!(peak.load(Ordering::SeqCst), threads, "{jobs:?}");
        let seen = seen.into_inner();
        assert_eq!(seen.len(), threads, "{jobs:?}: {seen:?}");
        assert!(
            seen.iter().all(|(on_caller, name)| if threads == 1 {
                *on_caller
            } else {
                !on_caller && name.starts_with("vlie-analysis-")
            }),
            "{jobs:?}: {seen:?}"
        );
    }
}

/// No barrier between forcing and collection: files whose bodies are
/// done are collected while another file's body is still forcing, and
/// reports still come back in caller order.
#[test]
fn a_file_is_collected_while_another_files_body_is_still_forcing() {
    let (db, units) = files(&[
        concat!(
            "interface Heavy { default int h(int a) { ",
            "int b = a + 1; int c = b * 2; return a + b + c; } }"
        ),
        "interface Light { default int l() { return 1; } }",
        "interface Empty {}",
    ]);
    let (heavy, light, empty) = (units[0], units[1], units[2]);
    let plan = plan_of(&db, &units);
    assert_eq!(plan.body_counts(), [1, 1, 0]);
    assert_eq!(
        plan.bodies()[0].slot,
        0,
        "the heavy body must be claimed first"
    );

    let collected = Mutex::new(Vec::new());
    let changed = Condvar::new();
    let mut delivered = Vec::new();
    let reports = run(
        db.db(),
        &plan,
        &Meter::new(&plan),
        Jobs::pool(2),
        |db, unit, func| {
            if unit == heavy {
                let mut guard = collected.lock();
                changed.wait_while_for(&mut guard, |done| done.len() < 2, LATCH_TIMEOUT);
                // Release the latch before a tracked function runs.
                drop(guard);
            }
            vlie_inference_bodies::inference(db, func);
        },
        |db, unit| {
            let report = run_unit(db, unit);
            collected.lock().push(unit);
            changed.notify_all();
            report
        },
        |index, _| delivered.push(index),
    )
    .unwrap();

    let collected = collected.into_inner();
    assert!(
        collected == [light, empty, heavy],
        "light and empty files must be collected before the heavy body finishes"
    );
    assert_eq!(delivered, [0, 1, 2]);
    assert!(reports.iter().map(|r| r.unit).eq(units.iter().copied()));
}

/// Serially too, a file is collected the moment its last body is
/// forced, and a report waits for every index before it: the body-less
/// file at index 0 is collected last, so nothing is delivered until it
/// is, then everything at once, in caller order.
#[test]
fn serial_collection_is_immediate_and_delivery_waits_for_caller_order() {
    let (db, units) = files(&[
        "interface Empty {}",
        "interface One { default int f() { return 1; } }",
    ]);
    let plan = plan_of(&db, &units);
    let events = Mutex::new(Vec::new());
    run(
        db.db(),
        &plan,
        &Meter::new(&plan),
        Jobs::Serial,
        |db, _, func| {
            vlie_inference_bodies::inference(db, func);
        },
        |db, unit| {
            let index = units.iter().position(|&u| u == unit).unwrap();
            events.lock().push(format!("collect {index}"));
            run_unit(db, unit)
        },
        |index, _| events.lock().push(format!("deliver {index}")),
    )
    .unwrap();
    assert_eq!(
        events.into_inner(),
        ["collect 1", "collect 0", "deliver 0", "deliver 1"]
    );
}

/// A one-file batch is sized by its bodies, so two bodies of one file
/// force at the same time, and the file is collected once, after both.
#[test]
fn one_file_forces_its_bodies_in_parallel_and_collects_once() {
    let (db, units) =
        files(&["interface Two { default int a() { return 1; } default int b() { return 2; } }"]);
    let plan = plan_of(&db, &units);
    assert_eq!(plan.body_counts(), [2]);

    let arrived = Mutex::new(0_usize);
    let all_in = Condvar::new();
    let met = AtomicUsize::new(0);
    let collections = Mutex::new(Vec::new());
    let reports = run(
        db.db(),
        &plan,
        &Meter::new(&plan),
        Jobs::pool(2),
        |db, _, func| {
            let mut count = arrived.lock();
            *count += 1;
            all_in.notify_all();
            let waited = all_in.wait_while_for(&mut count, |count| *count < 2, LATCH_TIMEOUT);
            if !waited.timed_out() {
                met.fetch_add(1, Ordering::SeqCst);
            }
            drop(count);
            vlie_inference_bodies::inference(db, func);
        },
        |db, unit| {
            collections.lock().push(met.load(Ordering::SeqCst));
            run_unit(db, unit)
        },
        |_, _| {},
    )
    .unwrap();

    assert_eq!(
        met.load(Ordering::SeqCst),
        2,
        "both bodies must force at once"
    );
    assert_eq!(collections.into_inner(), [2]);
    assert_eq!(reports.len(), 1);
}

/// A panic that happens once, while costing one file and while forcing
/// another's body, is reported for that file even though collecting it
/// again would succeed, and every sibling keeps its own diagnostics.
#[test]
fn a_one_time_panic_is_reported_even_when_a_retry_would_succeed() {
    let (db, units) = files(&[
        "interface Bad { default int f() { return true; } }",
        "interface Uncosted { default void g() { undefined(); } }",
        "interface Good { default void h() { undefined(); } }",
    ]);
    let (bad, uncosted) = (units[0], units[1]);
    for jobs in [Jobs::Serial, Jobs::pool(2)] {
        let costing_broke = AtomicBool::new(false);
        let plan = Plan::estimate(
            db.db(),
            &units,
            |unit| {
                if unit == uncosted && !costing_broke.swap(true, Ordering::SeqCst) {
                    panic!("costing broke");
                }
                file_bodies(db.db(), unit)
            },
            None,
        )
        .unwrap();
        assert_eq!(plan.body_counts(), [1, 0, 1]);

        let forcing_broke = AtomicBool::new(false);
        let reports = run(
            db.db(),
            &plan,
            &Meter::new(&plan),
            jobs,
            |db, unit, func| {
                if unit == bad && !forcing_broke.swap(true, Ordering::SeqCst) {
                    panic!("inference broke");
                }
                vlie_inference_bodies::inference(db, func);
            },
            run_unit,
            |_, _| {},
        )
        .unwrap();

        assert!(reports.iter().map(|r| r.unit).eq(units.iter().copied()));
        for (report, healthy_code) in reports.iter().zip(["J08001", "J06005"]) {
            assert!(report.partial);
            let mut codes: Vec<_> = report.diagnostics.iter().map(|d| d.code()).collect();
            codes.sort_unstable();
            assert_eq!(codes, [healthy_code, "J90001"]);
        }
        assert!(!reports[2].diagnostics.is_empty());
        assert!(!reports[2].partial);
    }
}

/// A file whose forcing or collection panicked records no file cost, since
/// what it took is the time to the panic; its sibling that finished does,
/// and so do the bodies that were forced.
#[test]
fn a_panicked_file_records_no_file_cost() {
    use super::driver_test_support::MemoryCosts;

    let (db, units) = files(&[
        "interface ForcePanic { default int f() { return 1; } }",
        "interface CollectPanic { default int g() { return 2; } }",
        "interface Fine { default int h() { return 3; } }",
    ]);
    let (forced, collected, fine) = (units[0], units[1], units[2]);
    let plan = plan_of(&db, &units);
    for jobs in [Jobs::Serial, Jobs::pool(2)] {
        let meter = Meter::new(&plan);
        let reports = run(
            db.db(),
            &plan,
            &meter,
            jobs,
            |db, unit, func| {
                if unit == forced {
                    panic!("inference broke");
                }
                vlie_inference_bodies::inference(db, func);
            },
            |db, unit| {
                run_unit_with(db, unit, || {
                    if unit == collected {
                        panic!("collection broke");
                    }
                    vlie_analysis::compute_file_diagnostics(
                        db,
                        unit,
                        vlie_salsa::AvailabilityLevel::FullSemantic,
                    )
                })
            },
            |_, _| {},
        )
        .unwrap();
        assert!(is_internal_error(&reports[0]));
        assert!(is_internal_error(&reports[1]));

        let ledger = MemoryCosts::default();
        ledger.record(&meter.measured(db.db(), &plan, &reports));
        let recorded = |unit: SourceFile| {
            let hash = unit.content_hash(db.db());
            ledger.0.lock().contains_key(&CostKey::File(hash))
        };
        assert!(!recorded(forced), "a forcing panic records no file cost");
        assert!(
            !recorded(collected),
            "a collection panic records no file cost"
        );
        assert!(recorded(fine));
    }
}

/// Two bodies of one file that read one failing query: the worker that
/// runs the query unwinds with its panic, and the other, blocked on it,
/// with `PropagatedPanic`. Which body is which depends on the schedule,
/// so both orders, serially and on a pool, must report the same bytes.
#[test]
fn a_shared_failure_reports_the_same_whichever_body_owns_the_query() {
    let (db, units) = files(&[concat!(
        "interface Two { default int big(int a) { int b = a + 1; return a + b; } ",
        "default int small() { return 1; } }"
    )]);
    let plan = plan_of(&db, &units);
    let first = plan.bodies()[0].func.locate(db.db());
    let mut seen = Vec::new();
    for first_owns in [true, false] {
        for jobs in [Jobs::Serial, Jobs::pool(2)] {
            let reports = run(
                db.db(),
                &plan,
                &Meter::new(&plan),
                jobs,
                |_, _, func| {
                    if (func == first) == first_owns {
                        panic!("the shared query broke");
                    }
                    std::panic::resume_unwind(Box::new(salsa::Cancelled::PropagatedPanic));
                },
                run_unit,
                |_, _| {},
            )
            .unwrap();
            assert!(is_internal_error(&reports[0]));
            seen.push(render(&reports));
        }
    }
    assert!(seen.windows(2).all(|pair| pair[0] == pair[1]), "{seen:?}");
}

/// A cancellation while forcing abandons the whole batch, serially and
/// on a pool.
#[test]
fn a_cancelled_body_abandons_the_batch() {
    let (db, units) = files(&[
        "class A { int a() { return 1; } }",
        "class B { int b() { return 2; } }",
    ]);
    let plan = plan_of(&db, &units);
    for jobs in [Jobs::Serial, Jobs::pool(2)] {
        let result = run(
            db.db(),
            &plan,
            &Meter::new(&plan),
            jobs,
            |_, unit, _| {
                if unit == units[1] {
                    std::panic::resume_unwind(Box::new(salsa::Cancelled::Local));
                }
            },
            run_unit,
            |_, _| {},
        );
        assert!(matches!(result, Err(DriverError::Cancelled)));
    }
}

/// Interrupting the finite call cancels the cloned database a driver
/// uses while it is forcing a body, and stops the entire batch.
#[test]
fn an_interrupted_call_cancels_the_workers() {
    use salsa::Database as _;
    let (mut db, units) = files(&[
        "class A { int a() { return 1; } }",
        "class B { int b() { return 2; } }",
    ]);
    let call = Arc::new(vlie_salsa::CallCancellation::default());
    db.db_mut().set_call(Some(call.clone()));
    let plan = plan_of(&db, &units);
    let result = run(
        db.db(),
        &plan,
        &Meter::new(&plan),
        Jobs::pool(2),
        |worker, _, _| {
            call.cancel();
            assert!(worker.call_cancelled());
            assert!(worker.cancellation_token().is_cancelled());
            worker.unwind_if_revision_cancelled();
        },
        run_unit,
        |_, _| {},
    );
    assert!(matches!(result, Err(DriverError::Cancelled)));
    assert!(call.finish());
}

/// A cancellation while collecting a file abandons the batch, serially
/// and on a pool, and delivers nothing past it.
#[test]
fn a_cancelled_collection_abandons_the_batch() {
    let (db, units) = files(&[
        "class A { int a() { return 1; } }",
        "class B { int b() { return 2; } }",
        "class C {}",
    ]);
    let plan = plan_of(&db, &units);
    for jobs in [Jobs::Serial, Jobs::pool(2)] {
        let mut delivered = Vec::new();
        let result = run(
            db.db(),
            &plan,
            &Meter::new(&plan),
            jobs,
            |db, _, func| {
                vlie_inference_bodies::inference(db, func);
            },
            |db, unit| {
                run_unit_with(db, unit, || {
                    if unit == units[0] {
                        std::panic::resume_unwind(Box::new(salsa::Cancelled::Local));
                    }
                    vlie_analysis::compute_file_diagnostics(
                        db,
                        unit,
                        vlie_salsa::AvailabilityLevel::FullSemantic,
                    )
                })
            },
            |index, _| delivered.push(index),
        );
        assert!(matches!(result, Err(DriverError::Cancelled)));
        assert!(
            delivered.is_empty(),
            "nothing follows the cancelled first file"
        );
    }
}

/// A delivery callback that unwinds while workers still have reports
/// to send stops the batch: the coordinator drops the receiver and
/// raises the stop flag, so every worker blocked on the bounded channel
/// or claiming work exits, and the unwind reaches the caller.
#[test]
fn an_unwinding_callback_releases_every_worker() {
    let sources: Vec<String> = (0..16)
        .map(|i| format!("interface F{i} {{ default int f() {{ return {i}; }} }}"))
        .collect();
    let sources: Vec<&str> = sources.iter().map(String::as_str).collect();
    let (db, units) = files(&sources);
    let plan = plan_of(&db, &units);
    let collected = AtomicUsize::new(0);
    // `AssertUnwindSafe`: after the unwind the test reads only the
    // counter, an atomic every write leaves whole, and drops the
    // database, whose Salsa state survives an unwind through a query.
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run(
            db.db(),
            &plan,
            &Meter::new(&plan),
            Jobs::pool(2),
            |db, _, func| {
                vlie_inference_bodies::inference(db, func);
            },
            |db, unit| {
                collected.fetch_add(1, Ordering::SeqCst);
                run_unit(db, unit)
            },
            |_, _| panic!("callback broke"),
        )
    }));
    let Err(payload) = unwound else {
        panic!("the callback's panic must reach the caller");
    };
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"callback broke"));
    assert!(collected.load(Ordering::SeqCst) <= units.len());
}

/// A file named twice is costed and collected once and reported at
/// both of its indices.
#[test]
fn a_repeated_file_is_collected_once_and_reported_at_each_index() {
    let (db, units) = files(&["class A { void f() { undefined(); } }", "class B {}"]);
    let batch = [units[0], units[1], units[0]];
    let plan = plan_of(&db, &batch);

    for jobs in [Jobs::Serial, Jobs::pool(2)] {
        let collections = AtomicUsize::new(0);
        let mut delivered = Vec::new();
        let reports = run(
            db.db(),
            &plan,
            &Meter::new(&plan),
            jobs,
            |db, _, func| {
                vlie_inference_bodies::inference(db, func);
            },
            |db, unit| {
                collections.fetch_add(1, Ordering::SeqCst);
                run_unit(db, unit)
            },
            |index, _| delivered.push(index),
        )
        .unwrap();
        assert_eq!(collections.load(Ordering::SeqCst), 2);
        assert_eq!(delivered, [0, 1, 2]);
        assert!(reports.iter().map(|r| r.unit).eq(batch.iter().copied()));
        assert!(Arc::ptr_eq(
            &reports[0].diagnostics,
            &reports[2].diagnostics
        ));
    }
}
