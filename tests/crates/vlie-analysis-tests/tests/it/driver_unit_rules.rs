// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How one unit's failure is told from its cancellation, and what its
//! report says then.

use std::panic::resume_unwind;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use rowan::{TextRange, TextSize};
use vlie_analysis::DiagnosticReport;
use vlie_analysis::driver::longest_first::plan::{Plan, file_bodies};
use vlie_analysis::driver::longest_first::{Meter, run};
use vlie_analysis::driver::unit::{Unwound, catch_unit, internal_error, run_unit, run_unit_with};
use vlie_analysis::driver::{CostKey, DriverError, Jobs, UnitReport};
use vlie_core::{ContentHash, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_salsa::{CallCancellation, Db as _, SourceFile, TestDb, VlieDatabase};

fn java(source: &str) -> (TestDb, SourceFile) {
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    (db, file)
}

/// A handle of `db` bound to a call of its own.
fn bound(db: &TestDb) -> (VlieDatabase, Arc<CallCancellation>) {
    let call = Arc::new(CallCancellation::default());
    let mut handle = db.db().clone();
    handle.set_call(Some(Arc::clone(&call)));
    (handle, call)
}

/// What a panic carried is its message, and one without a text has a
/// placeholder in the log.
#[test]
fn a_panic_is_named_by_its_message() {
    let db = TestDb::new();
    let message = |payload: Box<dyn std::any::Any + Send>| match catch_unit(db.db(), || {
        resume_unwind(payload)
    }) {
        Err(Unwound::Panicked(message)) => message.to_string(),
        Err(Unwound::Cancelled(_)) => "cancelled".to_owned(),
        Ok(()) => "done".to_owned(),
    };
    assert_eq!(message(Box::new("a literal")), "a literal");
    assert_eq!(message(Box::new("a text".to_string())), "a text");
    assert_eq!(message(Box::new(42_u32)), "no message");
}

/// Work that ends hands back its value.
#[test]
fn work_that_ends_has_its_value() {
    let caught = catch_unit(TestDb::new().db(), || 7);
    assert!(matches!(caught, Ok(7)));
}

/// A call that was stopped starts no work.
#[test]
fn a_stopped_call_starts_no_unit() {
    let (handle, call) = bound(&TestDb::new());
    call.cancel();
    let caught = catch_unit(&handle, || panic!("the work started"));
    assert!(matches!(
        caught,
        Err(Unwound::Cancelled(salsa::Cancelled::Local))
    ));
}

/// Work that leaves at a checkpoint was stopped and didn't fail.
#[test]
fn leaving_at_a_checkpoint_is_a_cancellation() {
    let db = TestDb::new();
    let call = Arc::new(CallCancellation::default());
    let caught = call.scoped(|| {
        catch_unit(db.db(), || {
            call.cancel();
            vlie_runtime::cancellation::checkpoint();
        })
    });
    assert!(matches!(
        caught,
        Err(Unwound::Cancelled(salsa::Cancelled::Local))
    ));
}

/// A worker blocked on a query that unwound sees the same payload whatever
/// unwound it. It was a cancellation where the call was stopped, or where
/// the revision's text had changed on disk, and a panic otherwise.
#[test]
fn a_propagated_unwind_is_a_cancellation_only_with_a_cause() {
    let propagated = |handle: &VlieDatabase, before: &dyn Fn()| {
        let caught = catch_unit(handle, || {
            before();
            resume_unwind(Box::new(salsa::Cancelled::PropagatedPanic))
        });
        match caught {
            Ok(()) => "done",
            Err(Unwound::Cancelled(_)) => "cancelled",
            Err(Unwound::Panicked(_)) => "panicked",
        }
    };
    let (handle, _) = bound(&TestDb::new());
    assert_eq!(propagated(&handle, &|| {}), "panicked");
    let (handle, call) = bound(&TestDb::new());
    assert_eq!(propagated(&handle, &|| call.cancel()), "cancelled");
    let (handle, _) = bound(&TestDb::new());
    assert_eq!(
        propagated(&handle, &|| handle.mark_stale_load()),
        "cancelled"
    );
}

/// A report keeps what the analysis says about itself, and is the unit's.
#[test]
fn a_units_report_keeps_the_state_of_its_analysis() {
    let (db, unit) = java("class A {}");
    for (partial, capped) in [(false, false), (true, false), (false, true), (true, true)] {
        let found: Arc<[Diagnostic]> = Arc::from([internal_error(db.db(), unit, "HIR")]);
        let report = run_unit_with(db.db(), unit, || DiagnosticReport {
            diagnostics: Arc::clone(&found),
            partial,
            capped,
        })
        .unwrap();
        assert!(report.unit == unit);
        assert_eq!((report.partial, report.capped), (partial, capped));
        assert!(Arc::ptr_eq(&report.diagnostics, &found));
    }
}

/// The internal error covers the file's first line, which is empty in a file
/// that starts with a line end and in an empty file.
#[test]
fn an_internal_error_covers_the_first_line() {
    for (text, length) in [
        ("", 0),
        ("\nclass A {}", 0),
        ("class A {}", 10),
        ("class A {}\n", 10),
        ("class É {}\nclass B {}\n", 11),
    ] {
        let (db, unit) = java(text);
        let error = internal_error(db.db(), unit, "HIR");
        assert_eq!(
            error.range,
            TextRange::up_to(TextSize::new(length)),
            "{text:?}"
        );
        assert_eq!(error.args[0], "HIR");
    }
}

/// A file of no language of Vlie's own has the Java code.
#[test]
fn an_internal_error_of_another_language_has_the_java_code() {
    let mut db = TestDb::new();
    for (language, kind) in [
        (Language::Java, DiagnosticKind::JInternalError),
        (Language::Unknown, DiagnosticKind::JInternalError),
        (Language::Kotlin, DiagnosticKind::KInternalError),
        (Language::KotlinScript, DiagnosticKind::KInternalError),
    ] {
        let unit = db.add_file_lang("x", language).0;
        assert_eq!(
            internal_error(db.db(), unit, "HIR").kind,
            kind,
            "{language:?}"
        );
    }
}

/// A panic of a call that was stopped meanwhile is a cancellation, because
/// nothing of the batch is wanted any more.
#[test]
fn a_panic_after_the_call_was_stopped_is_a_cancellation() {
    let (db, unit) = java("class A {}");
    let (handle, call) = bound(&db);
    let result = run_unit_with(&handle, unit, || {
        call.cancel();
        panic!("the unit broke");
    });
    assert!(matches!(result, Err(DriverError::Cancelled)));
}

fn plan_of(db: &TestDb, units: &[SourceFile]) -> Plan {
    Plan::estimate(db.db(), units, |unit| file_bodies(db.db(), unit), None).unwrap()
}

/// The same holds for a panic while a body is forced, and for a file whose
/// failed preparation is still to be marked when the call is stopped.
#[test]
fn a_failed_body_of_a_stopped_call_is_a_cancellation() {
    let (db, unit) = java("interface A { default int a() { return 1; } }");
    for stop_while_forcing in [true, false] {
        let (handle, call) = bound(&db);
        let plan = plan_of(&db, &[unit]);
        let result = run(
            &handle,
            &plan,
            &Meter::new(&plan),
            Jobs::Serial,
            |_, _, _| {
                if stop_while_forcing {
                    call.cancel();
                }
                panic!("the body broke");
            },
            |_, unit| {
                assert!(!stop_while_forcing, "the batch was over");
                call.cancel();
                Ok(report_of(unit, Duration::ZERO))
            },
            |_, _| panic!("a stopped batch delivers nothing"),
        );
        assert!(
            matches!(result, Err(DriverError::Cancelled)),
            "stop_while_forcing={stop_while_forcing}"
        );
    }
}

/// A complete report without findings, which took `elapsed`.
fn report_of(unit: SourceFile, elapsed: Duration) -> UnitReport {
    UnitReport {
        unit,
        diagnostics: Arc::from([]),
        partial: false,
        capped: false,
        elapsed,
    }
}

/// A failed preparation is one internal error at the head of the report. A
/// report that says it is partial already has the error it needs.
#[test]
fn a_failed_preparation_marks_a_report_once() {
    let source = "interface A { default boolean a() { return 1; } }";
    for collected_partial in [false, true] {
        let (db, unit) = java(source);
        let plan = plan_of(&db, &[unit]);
        let reports = run(
            db.db(),
            &plan,
            &Meter::new(&plan),
            Jobs::Serial,
            |_, _, _| panic!("the body broke"),
            |db, unit| {
                run_unit(db, unit).map(|report| UnitReport {
                    partial: collected_partial,
                    ..report
                })
            },
            |_, _| {},
        )
        .unwrap();
        assert!(reports[0].partial);
        let codes: Vec<_> = reports[0]
            .diagnostics
            .iter()
            .map(Diagnostic::code)
            .collect();
        let expected: &[&str] = if collected_partial {
            &["J08001"]
        } else {
            &["J90001", "J08001"]
        };
        assert_eq!(codes, expected);
    }
}

/// A file costs the time of its bodies and of its collection. One that was
/// named twice has one cost, and one without a content hash has no name to
/// keep a cost under.
#[test]
fn a_file_costs_its_bodies_and_its_collection() {
    let mut db = TestDb::new();
    let units: Vec<SourceFile> = ["class A {}", "class B {}", "class C {}"]
        .iter()
        .map(|text| db.add_java(text).0)
        .collect();
    db.seal_workspace();
    salsa::Setter::to(units[1].set_content_hash(db.db_mut()), ContentHash::UNKNOWN);
    let batch = [units[0], units[1], units[2], units[0]];
    let plan = Plan::estimate(db.db(), &batch, |_| Vec::new(), None).unwrap();
    let took = Duration::from_micros;
    let reports: Vec<UnitReport> = batch
        .iter()
        .zip([5, 6, 7, 5])
        .map(|(&unit, micros)| report_of(unit, took(micros)))
        .collect();
    let file = |unit: SourceFile| CostKey::File(unit.content_hash(db.db()));

    let meter = Meter::new(&plan);
    assert_eq!(
        meter.measured(db.db(), &plan, &reports),
        [(file(units[0]), took(5)), (file(units[2]), took(7))]
    );
    // A file whose report is missing or partial has no cost.
    assert_eq!(
        meter.measured(db.db(), &plan, &reports[..1]),
        [(file(units[0]), took(5))]
    );
    let partial: Vec<UnitReport> = reports
        .into_iter()
        .map(|report| UnitReport {
            partial: report.unit == units[0],
            ..report
        })
        .collect();
    assert_eq!(
        meter.measured(db.db(), &plan, &partial),
        [(file(units[2]), took(7))]
    );
}

/// A file whose costing failed is collected, and keeps no cost.
#[test]
fn a_file_whose_costing_failed_has_no_cost() {
    let (db, unit) = java("class A {}");
    let plan = Plan::estimate(db.db(), &[unit], |_| panic!("costing broke"), None).unwrap();
    let meter = Meter::new(&plan);
    let collected = Mutex::new(0);
    let reports = run(
        db.db(),
        &plan,
        &meter,
        Jobs::Serial,
        |_, _, _| panic!("no body was planned"),
        |_, unit| {
            *collected.lock() += 1;
            Ok(report_of(unit, Duration::ZERO))
        },
        |_, _| {},
    )
    .unwrap();
    assert_eq!(collected.into_inner(), 1);
    assert!(reports[0].partial);
    assert!(meter.measured(db.db(), &plan, &reports).is_empty());
}
