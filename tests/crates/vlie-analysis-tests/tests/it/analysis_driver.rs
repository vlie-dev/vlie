// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_analysis::{
    DriverError, Jobs, Schedule, UnitReport, diagnostics_for, diagnostics_for_costed,
    diagnostics_for_streaming_at, diagnostics_resuming, forcing_totals,
};
use vlie_salsa::{AvailabilityLevel, SourceFile, TestDb};
use vlie_test_mocks::MemoryCostLedger as MemoryCosts;

fn files(sources: &[&str]) -> (TestDb, Vec<SourceFile>) {
    let mut db = TestDb::new();
    let units = sources.iter().map(|src| db.add_java(src).0).collect();
    // An unsealed workspace analyzes every file clean, which would let the
    // assertions below pass by comparing empty lists.
    db.seal_workspace();
    (db, units)
}

/// REQ-0788: a cancellation of the caller's handle reaches the handles of
/// the pool's workers. It comes from inside a body's inference, on a
/// worker, and each worker stops at its next query instead of finishing
/// the bodies that are left.
#[test]
fn cancelling_the_callers_handle_stops_every_worker() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use vlie_salsa::CallCancellation;

    const FILES: usize = 400;
    const WORKERS: usize = 4;
    for schedule in [Schedule::LongestFirst, Schedule::Given] {
        let cancellation = Arc::new(CallCancellation::default());
        let inferred = Arc::new(AtomicUsize::new(0));
        let mut db = TestDb::with_event_hook({
            let (cancellation, inferred) = (Arc::clone(&cancellation), Arc::clone(&inferred));
            move |event| {
                let on_worker = std::thread::current()
                    .name()
                    .is_some_and(|name| name.starts_with("vlie-analysis-"));
                if on_worker
                    && matches!(event.kind, salsa::EventKind::WillExecute { .. })
                    && format!("{:?}", event.kind).contains("inference")
                {
                    inferred.fetch_add(1, Ordering::AcqRel);
                    cancellation.cancel();
                }
            }
        });
        let units: Vec<SourceFile> = (0..FILES)
            .map(|n| {
                db.add_java(&format!("class C{n} {{ int f() {{ return {n}; }} }}"))
                    .0
            })
            .collect();
        db.seal_workspace();
        let jobs = Jobs::pool(WORKERS);
        let mut bound = db.db().clone();
        bound.set_call(Some(cancellation));
        let result = diagnostics_for(&bound, &units, &schedule, jobs);
        assert!(matches!(result, Err(DriverError::Cancelled)));
        // Each worker was in one body at most when the request came.
        let reached = inferred.load(Ordering::Acquire);
        assert!((1..=WORKERS).contains(&reached), "{reached} bodies");

        // The test's own handle isn't bound, so it answers the next batch.
        let reports = diagnostics_for(db.db(), &units, &schedule, jobs).unwrap();
        assert_eq!(reports.len(), FILES);
    }
}

/// REQ-9893: the same request gives the same diagnostics at every worker
/// count and after any earlier request.
#[test]
fn a_repeated_request_gives_the_same_answer() {
    let sources = [
        "class A { void f() { int x = \"s\"; undefined(); } }",
        "class B extends A { void g() { f(); missing.call(); } }",
        "class C { B b; void h() { b.g(); b.nope(); } }",
    ];
    let answer = |jobs: Jobs, warm_first: bool| {
        let (db, units) = files(&sources);
        if warm_first {
            let reversed: Vec<SourceFile> = units.iter().rev().copied().collect();
            diagnostics_for(db.db(), &reversed, &Schedule::Given, Jobs::Serial).unwrap();
        }
        diagnostics_for(db.db(), &units, &Schedule::Given, jobs)
            .unwrap()
            .into_iter()
            .map(|report| report.diagnostics.to_vec())
            .collect::<Vec<_>>()
    };

    let reference = answer(Jobs::Serial, false);
    assert!(
        reference.iter().any(|d| !d.is_empty()),
        "the fixture reports nothing"
    );
    assert_eq!(answer(Jobs::pool(2), false), reference);
    assert_eq!(answer(Jobs::pool(4), true), reference);
    assert_eq!(answer(Jobs::Serial, true), reference);
}

/// REQ-3120: the analysis of a classpath is the same with no prefetch,
/// with one joined first, with one running alongside, and with one
/// cancelled before it started. Each run owns copies of the archives, so
/// none reuses another's index.
#[test]
fn a_prefetch_never_changes_the_analysis() {
    use vlie_library_index::prefetch_archives;

    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures");
    let java_source = "import com.example.Dog; import com.example.Missing; \
             class A { void f(Dog d) { d.noSuchMember(); } }";
    let kotlin_source = "import com.example.KotlinDog\n\
             import com.example.NoSuchKotlin\n\
             fun g(d: KotlinDog) { d.noSuchMember() }";
    #[derive(Clone, Copy, Debug)]
    enum Mode {
        Off,
        Joined,
        Concurrent,
        Cancelled,
    }
    let analyze = |mode: Mode| {
        let tmp = tempfile::TempDir::new().unwrap();
        let jars: Vec<vlie_salsa::JarEntry> = ["java-fixtures.jar", "kotlin-fixtures.jar"]
            .into_iter()
            .map(|name| {
                let copy = tmp.path().join(name);
                std::fs::copy(fixtures.join(name), &copy).unwrap();
                // An unhashed entry's memo slot follows its path, so the
                // copy cannot share a slot with any other run.
                vlie_salsa::JarEntry::new(copy, [0; 16])
            })
            .collect();
        let mut db = TestDb::new();
        let units = vec![db.add_java(java_source).0, db.add_kotlin(kotlin_source).0];
        db.seal_workspace();
        let classpath =
            vlie_salsa::ClasspathInput::new(db.db(), std::sync::Arc::from(jars.as_slice()));
        db.db_mut().set_classpath(classpath);

        let running = match mode {
            Mode::Off => None,
            Mode::Cancelled => {
                // Dropping the handle cancels it, whatever it reached.
                drop(prefetch_archives(jars, 4));
                None
            }
            Mode::Joined => {
                prefetch_archives(jars, 4).join();
                None
            }
            Mode::Concurrent => Some(prefetch_archives(jars, 4)),
        };
        let reports = diagnostics_for(db.db(), &units, &Schedule::Given, Jobs::pool(2))
            .unwrap()
            .into_iter()
            .map(|report| format!("{:?}", report.diagnostics))
            .collect::<Vec<_>>();
        if let Some(prefetch) = running {
            prefetch.join();
        }
        reports
    };

    let reference = analyze(Mode::Off);
    // The unknown member shows that the fixture class resolved, so the
    // archives were read, and the other error is the deliberate import.
    for (report, (class, missing)) in reference
        .iter()
        .zip([("Dog", "Missing"), ("KotlinDog", "NoSuchKotlin")])
    {
        assert!(report.contains("noSuchMember"), "{report}");
        assert!(report.contains(missing), "{report}");
        assert!(
            !report.contains(&format!("\"com.example.{class}\"")),
            "{report}"
        );
    }
    for mode in [Mode::Joined, Mode::Concurrent, Mode::Cancelled] {
        assert_eq!(analyze(mode), reference, "{mode:?}");
    }
}

/// A request no longer wanted ends the run as cancelled.
#[test]
fn no_snapshot_ends_the_run_as_cancelled() {
    let (_db, units) = files(&["class A {}"]);
    let result = diagnostics_resuming::<vlie_salsa::VlieDatabase>(
        || None,
        &units,
        &Schedule::Given,
        Jobs::Serial,
        AvailabilityLevel::FullSemantic,
        |_, _| {},
    );
    assert!(matches!(result, Err(DriverError::Cancelled)));
}

/// REQ-9887: an unrelated body edit reuses a completed file's stage
/// memos when the driver composes the report for the next revision.
#[test]
fn an_edit_elsewhere_reuses_a_finished_units_diagnostics() {
    use parking_lot::Mutex;
    use salsa::{Setter, plumbing::AsId};

    let logs = Arc::new(Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let units = [
        db.add_java("class A { int f() { return true; } }").0,
        db.add_java("class B { int g() { return 2; } }").0,
    ];
    db.seal_workspace();
    let before = diagnostics_for(db.db(), &units, &Schedule::Given, Jobs::Serial).unwrap();
    assert_eq!(before[0].diagnostics[0].code(), "J08001");

    let edited = "class B { int g() { try {} return false; } }";
    units[1]
        .set_content_hash(db.db_mut())
        .to(vlie_core::ContentHash::of(edited));
    units[1]
        .set_text(db.db_mut())
        .to(vlie_salsa::SourceText::from(edited));
    *logs.lock() = Some(Vec::new());
    let after = diagnostics_resuming(
        || Some(db.db().clone()),
        &units,
        &Schedule::Given,
        Jobs::Serial,
        AvailabilityLevel::FullSemantic,
        |_, _| {},
    )
    .unwrap();

    assert_eq!(before[0].diagnostics, after.reports[0].diagnostics);
    assert!(!after.reports[0].partial);
    let events = logs.lock().take().unwrap();
    let executes = |stage: &str, file: SourceFile| {
        let query = format!("{stage}({:?})", file.as_id());
        events.iter().any(|event| event.contains(&query))
    };
    for stage in ["syntax_diagnostics", "type_diagnostics"] {
        assert!(
            executes(stage, units[1]),
            "expected execution of {stage} for the edited file: {events:?}"
        );
        assert!(
            !executes(stage, units[0]),
            "recomputed {stage} for the unaffected file"
        );
    }
}

#[test]
fn streaming_follows_priority_on_the_caller_and_returns_input_order() {
    let (db, units) = files(&[
        "class A {}",
        "class B { Missing field; }",
        "class C {}",
        "class D {}",
    ]);
    let schedule = Schedule::PriorityFirst(vec![units[2], units[1]]);
    for jobs in [Jobs::Serial, Jobs::pool(2), Jobs::pool(4)] {
        let mut seen = Vec::new();
        let caller = std::thread::current().id();
        let level = AvailabilityLevel::FullSemantic;
        let reports = diagnostics_for_streaming_at(
            db.db(),
            &units,
            &schedule,
            jobs,
            level,
            |index, report| {
                assert_eq!(std::thread::current().id(), caller);
                assert!(report.unit == units[index]);
                seen.push(index);
            },
        )
        .unwrap();
        assert_eq!(seen, [2, 1, 0, 3]);
        assert!(reports.iter().map(|r| r.unit).eq(units.iter().copied()));
    }
}

/// Scheduling decides what is computed first, never what is reported first.
/// If those ever diverge, the driver's own configuration becomes observable
/// in its output — the class of bug the jobs-invariance harness exists for.
#[test]
fn results_keep_caller_order_under_every_schedule() {
    let (db, units) = files(&[
        "class A { \u{0007} }",
        "class B {}",
        "class C { int c() { return 1; int y = 2; return y; } }",
    ]);

    let given = diagnostics_for(db.db(), &units, &Schedule::Given, Jobs::Serial).unwrap();
    let prioritized = diagnostics_for(
        db.db(),
        &units,
        &Schedule::PriorityFirst(vec![units[2], units[1]]),
        Jobs::Serial,
    )
    .unwrap();

    let order: Vec<SourceFile> = given.iter().map(|r| r.unit).collect();
    assert!(
        order == units,
        "results must follow the caller's order, not the schedule's"
    );
    let render = |reports: &[UnitReport]| -> Vec<Vec<String>> {
        reports
            .iter()
            .map(|r| r.diagnostics.iter().map(|d| format!("{d:?}")).collect())
            .collect()
    };
    assert_eq!(
        render(&given),
        render(&prioritized),
        "a schedule changed the diagnostics, not just the order of work"
    );
    assert!(
        given.iter().any(|r| !r.diagnostics.is_empty()),
        "the comparison above would be vacuous with no diagnostics anywhere"
    );
}

#[test]
fn empty_batch_is_a_successful_empty_result() {
    let db = TestDb::new();
    let out = diagnostics_for(db.db(), &[], &Schedule::Given, Jobs::Serial).unwrap();
    assert!(out.is_empty());
}

/// A longest-first batch adds its forcing pass to the process totals that
/// `vlie check` reports under `VLIE_PHASES=1`: one pass, every body the
/// estimate measured. Other tests in this process add theirs too, so the
/// totals only ever grow by at least this batch's share.
#[test]
fn a_longest_first_batch_adds_its_forcing_pass_to_the_totals() {
    let (db, units) = files(&["class A { int a() { return 1; } int b() { return 2; } }"]);
    let bodies = vlie_hir_queries::file_functions(db.db(), units[0]).len() as u64;
    assert!(bodies >= 2, "the batch must hold bodies to estimate");

    let before = forcing_totals();
    diagnostics_for(db.db(), &units, &Schedule::LongestFirst, Jobs::Serial).unwrap();
    let after = forcing_totals();

    assert!(after.passes > before.passes);
    assert!(after.bodies >= before.bodies + bodies);
    assert!(after.estimate >= before.estimate);
    assert!(after.force >= before.force);
}

/// REQ-0788: a request cancelled before a costed batch starts ends it as
/// cancelled. The shared queries run before the first unit, so the
/// cancellation reaches them first, and it must not unwind to the caller.
#[test]
fn a_costed_batch_cancelled_before_its_first_unit_ends_as_cancelled() {
    use vlie_salsa::CallCancellation;

    let (db, units) = files(&["class A { int a() { return 1; } }"]);
    let cancellation = Arc::new(CallCancellation::default());
    cancellation.cancel();
    let mut bound = db.db().clone();
    bound.set_call(Some(cancellation));

    let result = diagnostics_for_costed(&bound, &units, Jobs::Serial, &MemoryCosts::default());

    assert!(matches!(result, Err(DriverError::Cancelled)));
}

/// A shared query that panics during the warm-up doesn't end the batch.
/// A unit that reads it again fails at its own boundary while the panic
/// lasts, and has its full report when it doesn't.
#[test]
fn a_shared_query_panic_in_the_warm_up_stays_in_the_units() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    for (panics, partial) in [(1, false), (usize::MAX, true)] {
        let left = Arc::new(AtomicUsize::new(0));
        let mut db = TestDb::with_event_hook({
            let left = Arc::clone(&left);
            move |event| {
                if matches!(event.kind, salsa::EventKind::WillExecute { .. })
                    && format!("{:?}", event.kind).contains("module_graph(")
                    && left
                        .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1))
                        .is_ok()
                {
                    panic!("the shared query broke");
                }
            }
        });
        let (unit, _) = db.add_java("class A { int a() { return true; } }");
        db.seal_workspace();
        left.store(panics, Ordering::Release);

        let reports =
            diagnostics_for_costed(db.db(), &[unit], Jobs::Serial, &MemoryCosts::default())
                .unwrap();

        assert_ne!(left.load(Ordering::Acquire), panics, "no query panicked");
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].partial, partial);
        assert!(reports[0].diagnostics.iter().any(|d| d.code() == "J08001"));
    }
}

/// REQ-7418: the shared queries execute before the first body is
/// inferred, so no body's measured cost includes them.
#[test]
fn a_costed_batch_warms_the_shared_queries_before_it_measures_a_body() {
    use parking_lot::Mutex;

    let logs = Arc::new(Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let units: Vec<SourceFile> = [
        "class A { int a() { return 1; } }",
        "class B { int b() { return 2; } }",
    ]
    .iter()
    .map(|src| db.add_java(src).0)
    .collect();
    db.seal_workspace();

    *logs.lock() = Some(Vec::new());
    diagnostics_for_costed(db.db(), &units, Jobs::Serial, &MemoryCosts::default()).unwrap();
    let ran = logs.lock().take().unwrap();

    let first = |name: &str| ran.iter().position(|event| event.contains(name));
    let inference = first("inference").expect("the batch infers its bodies");
    for shared in [
        "module_graph",
        "workspace_type_index",
        "classpath_module_names",
    ] {
        let at = first(shared).unwrap_or_else(|| panic!("{shared} never ran: {ran:?}"));
        assert!(
            at < inference,
            "{shared} ran after the first inference: {ran:?}"
        );
    }
}

fn delivered_order(db: &TestDb, units: &[SourceFile], schedule: &Schedule) -> Vec<usize> {
    let mut delivered = Vec::new();
    diagnostics_for_streaming_at(
        db.db(),
        units,
        schedule,
        Jobs::Serial,
        AvailabilityLevel::FullSemantic,
        |index, report| {
            assert!(report.unit == units[index]);
            delivered.push(index);
        },
    )
    .unwrap();
    delivered
}

#[test]
fn given_schedule_computes_in_source_order() {
    let (db, units) = files(&["class A {}", "class B {}"]);
    assert_eq!(delivered_order(&db, &units, &Schedule::Given), [0, 1]);
}

#[test]
fn priority_schedule_puts_named_units_first() {
    let (db, units) = files(&["class A {}", "class B {}", "class C {}"]);
    let schedule = Schedule::PriorityFirst(vec![units[2], units[0]]);
    assert_eq!(delivered_order(&db, &units, &schedule), [2, 0, 1]);
}

/// An editor's open-file list is not filtered against the batch, and may
/// name the same file twice. Either would corrupt the result if the
/// schedule produced anything other than a permutation.
#[test]
fn priority_schedule_ignores_unknown_and_repeated_units() {
    let (mut db, units) = files(&["class A {}", "class B {}"]);
    let absent = db.add_java("class Elsewhere {}").0;
    let schedule = Schedule::PriorityFirst(vec![units[1], absent, units[1]]);
    assert_eq!(delivered_order(&db, &units, &schedule), [1, 0]);
}

mod cost_order {
    use std::time::Duration;
    use vlie_analysis::driver::{CostKey, CostLedger, order_by_cost};
    use vlie_salsa::TestDb;

    const fn ns(nanos: u64) -> Option<Duration> {
        Some(Duration::from_nanos(nanos))
    }

    struct Fixed(Vec<Option<Duration>>);

    impl CostLedger for Fixed {
        fn recall(&self, keys: &[CostKey]) -> Vec<Option<Duration>> {
            assert_eq!(keys.len(), self.0.len());
            self.0.clone()
        }
        fn record(&self, _: &[(CostKey, Duration)]) {}
    }

    /// Files are ordered by recalled cost, and unseen files by their size at the
    /// recalled rate.
    #[test]
    fn files_are_ordered_across_a_batch_by_recalled_then_predicted_cost() {
        let mut db = TestDb::new();
        let small = db.add_java("class A {}").0;
        let big = db
            .add_java("class B { int f() { return 1 + 2 + 3 + 4; } }")
            .0;
        let slow = db.add_java("class C {}").0;
        let units = [small, big, slow];
        // `big` is the largest file but recalled as nearly free, and `slow`
        // is tiny but recalled as slow; the unseen `small` is priced between
        // them by the rate those two imply.
        let ledger = Fixed(vec![None, ns(1), ns(1_000_000_000)]);
        assert_eq!(order_by_cost(db.db(), &units, &ledger), [2, 0, 1]);
    }
}
