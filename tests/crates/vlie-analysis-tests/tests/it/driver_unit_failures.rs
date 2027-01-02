// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_mocks::TestDb;

use smol_str::SmolStr;
use std::sync::Arc;
use vlie_analysis::driver::DriverError;
use vlie_analysis::driver::unit::{
    PANIC_SUMMARY, Unwound, catch_unit, internal_error, run_unit, run_unit_with,
};
use vlie_diagnostics::Diagnostic;
use vlie_salsa::{Db, SourceFile};

fn files(sources: &[&str]) -> (TestDb, Vec<SourceFile>) {
    let mut db = TestDb::new();
    let units = sources.iter().map(|src| db.add_java(src).0).collect();
    db.seal_workspace();
    (db, units)
}

/// A panic that isn't a Salsa cancellation is caught as a panic, with its
/// message, so the driver can report it for one unit (REQ-9888).
#[test]
fn catch_unit_reports_a_panic_with_its_message() {
    let caught = catch_unit(TestDb::new().db(), || -> u32 { panic!("lowering broke") });
    assert!(matches!(caught, Err(Unwound::Panicked(m)) if m == "lowering broke"));
}

/// A cancellation by a newer revision abandons the batch, so it must not
/// be mistaken for a panic (REQ-9888).
#[test]
fn catch_unit_tells_a_cancellation_from_a_panic() {
    let caught = catch_unit(TestDb::new().db(), || -> u32 {
        std::panic::resume_unwind(Box::new(salsa::Cancelled::PendingWrite))
    });
    assert!(matches!(caught, Err(Unwound::Cancelled(_))));
}

/// A panic propagated from another thread is a panic: no newer revision
/// fixes it, so it must not abandon the batch (REQ-9888).
#[test]
fn catch_unit_treats_a_propagated_panic_as_a_panic() {
    let caught = catch_unit(TestDb::new().db(), || -> u32 {
        std::panic::resume_unwind(Box::new(salsa::Cancelled::PropagatedPanic))
    });
    assert!(matches!(caught, Err(Unwound::Panicked(_))));
}

#[test]
fn a_propagated_panic_during_a_pending_write_cancels_the_batch() {
    use salsa::Database;

    let mut db = vlie_salsa::VlieDatabase::new();
    let snapshot = db.clone();
    let writer = std::thread::spawn(move || db.trigger_cancellation());
    // This read-only probe leaves no partial state. Holding the snapshot
    // keeps the write pending until both checks finish.
    while salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
        snapshot.unwind_if_revision_cancelled();
    }))
    .is_ok()
    {
        std::thread::yield_now();
    }
    let caught = catch_unit(&snapshot, || -> () {
        std::panic::resume_unwind(Box::new(salsa::Cancelled::PropagatedPanic))
    });
    drop(snapshot);
    writer.join().unwrap();
    assert!(matches!(caught, Err(Unwound::Cancelled(_))));
}

/// The internal-error diagnostic names the stage and says a panic
/// happened, the same words whatever the panic said, points at the
/// file's first line, and takes the file's language (REQ-9888).
#[test]
fn internal_error_points_at_the_first_line() {
    let mut db = TestDb::new();
    let unit = db.add_kotlin("class A\nclass B\n").0;
    let diagnostic = internal_error(db.db(), unit, "analysis");
    assert_eq!(
        diagnostic.kind,
        vlie_diagnostics::DiagnosticKind::KInternalError
    );
    assert_eq!(diagnostic.range, rowan::TextRange::up_to(7.into()));
    assert_eq!(
        &*diagnostic.args,
        &[SmolStr::new("analysis"), SmolStr::new(PANIC_SUMMARY)]
    );
}

/// A unit whose analysis panics reports the same bytes whether its
/// worker ran the failing query, and unwound with the panic, or was
/// blocked on another worker running it, and unwound with
/// `PropagatedPanic` (REQ-7370, REQ-9888).
#[test]
fn a_panic_reports_the_same_whoever_ran_the_failing_query() {
    let (db, units) = files(&["class A {}"]);
    let owner = run_unit_with(db.db(), units[0], || panic!("the query broke")).unwrap();
    let waiter = run_unit_with(db.db(), units[0], || {
        std::panic::resume_unwind(Box::new(salsa::Cancelled::PropagatedPanic))
    })
    .unwrap();
    assert_eq!(
        format!("{:?}", owner.diagnostics),
        format!("{:?}", waiter.diagnostics)
    );
    assert_eq!(
        &*owner.diagnostics,
        [internal_error(db.db(), units[0], "analysis")]
    );
}
#[salsa::tracked(returns(clone))]
fn panicking_stage(_db: &dyn Db, _file: SourceFile) -> Arc<[Diagnostic]> {
    panic!("injected diagnostic failure");
}

#[test]
fn diagnostic_stage_panic_keeps_other_stages() {
    use vlie_salsa::AvailabilityLevel::FullSemantic;

    let (java, java_file) = TestDb::single_java(include_str!(
        "../../../../../tests/diagnostics/java/01-syntax/TryWithoutCatchFinally_beside_later_stage_errors.java"
    ));
    // This database omits the standard library, so the string literal's
    // unresolved type does not produce an initializer mismatch.
    let (kotlin, kotlin_file) = TestDb::single_kotlin(include_str!(
        "../../../../../tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_independent-stages.kt"
    ));
    for (db, file, failed, stage, expected) in [
        (
            &java,
            java_file,
            5,
            "HIR",
            &["J90001", "J03001", "J01068", "J08001"][..],
        ),
        (&kotlin, kotlin_file, 0, "syntax", &["K90001", "K06004"][..]),
    ] {
        let mut stages = vlie_analysis::composition::DIAGNOSTIC_STAGES;
        assert_eq!(stages[failed].name, stage);
        stages[failed].query = panicking_stage;
        let report = run_unit_with(db.db(), file, || {
            vlie_analysis::composition::collect_diagnostics(db.db(), file, FullSemantic, &stages)
        })
        .unwrap();
        assert!(report.partial, "{stage}");
        let codes: Vec<_> = report.diagnostics.iter().map(Diagnostic::code).collect();
        assert_eq!(codes, expected, "{stage}");
        assert_eq!(report.diagnostics[0].args[0], stage);

        let recovered = run_unit(db.db(), file).unwrap();
        assert!(!recovered.partial, "{stage}");
        let codes: Vec<_> = recovered.diagnostics.iter().map(Diagnostic::code).collect();
        assert_eq!(codes, &expected[1..], "{stage}");
    }
}

#[test]
fn diagnostic_post_processing_panic_keeps_collected_findings() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_salsa::AvailabilityLevel::FullSemantic;

    let (db, units) = files(&["class A { int f() { return true; } }"]);
    let file = units[0];
    let mut stages = vlie_analysis::composition::DIAGNOSTIC_STAGES;
    // The Java not-a-statement placement pass asks the CST to cover
    // this range, deliberately outside the file.
    stages[0].query = |_, _| {
        Arc::from([Diagnostic::new(
            DiagnosticKind::JNotAStatement,
            rowan::TextRange::new(100.into(), 101.into()),
        )])
    };
    let report = run_unit_with(db.db(), file, || {
        vlie_analysis::composition::collect_diagnostics(db.db(), file, FullSemantic, &stages)
    })
    .unwrap();
    assert!(report.partial);
    let codes: Vec<_> = report.diagnostics.iter().map(Diagnostic::code).collect();
    assert_eq!(codes, ["J90001", "J08001", "J01073"]);
    assert_eq!(report.diagnostics[0].args[0], "diagnostic post-processing");
}

#[test]
fn multiple_stage_errors_survive_suppression_and_a_shared_source_error_position() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_salsa::AvailabilityLevel::FullSemantic;

    let (db, units) = files(&["@SuppressWarnings({\"J90001\", \"J50001\"}) class A {}\n"]);
    let file = units[0];
    let range = rowan::TextRange::up_to(1.into());
    let suppressions = vlie_analysis::suppression::suppressions(db.db(), file);
    assert!(suppressions.iter().any(|entry| {
        entry.scope.contains_range(range) && entry.names.iter().any(|name| name == "J90001")
    }));
    let unused = Diagnostic::new(DiagnosticKind::UnusedImport, range);
    assert!(vlie_analysis::suppression::is_suppressed(
        &suppressions,
        &unused,
        unused.kind.default_severity()
    ));

    let mut stages = vlie_analysis::composition::DIAGNOSTIC_STAGES;
    stages[0].query = |_, _| {
        let at_start = rowan::TextRange::up_to(1.into());
        Arc::from([
            Diagnostic::new(DiagnosticKind::JNotAStatement, at_start),
            Diagnostic::new(DiagnosticKind::UnusedImport, at_start),
        ])
    };
    for stage in &mut stages {
        if matches!(stage.name, "HIR" | "external") {
            stage.query = panicking_stage;
        }
    }
    let report = run_unit_with(db.db(), file, || {
        vlie_analysis::composition::collect_diagnostics(db.db(), file, FullSemantic, &stages)
    })
    .unwrap();
    assert!(report.partial);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| { d.kind == DiagnosticKind::JNotAStatement && d.reported_at() == 0.into() })
    );
    assert!(
        !report
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::UnusedImport)
    );
    let failures: Vec<_> = report
        .diagnostics
        .iter()
        .filter(|d| d.kind == DiagnosticKind::JInternalError)
        .map(|d| (d.reported_at(), d.args[0].as_str()))
        .collect();
    assert_eq!(failures, [(0.into(), "HIR"), (0.into(), "external")]);
}

#[test]
fn diagnostic_stage_cancellation_abandons_the_unit() {
    use vlie_salsa::AvailabilityLevel::FullSemantic;

    let (db, units) = files(&["class A {}"]);
    let mut stages = vlie_analysis::composition::DIAGNOSTIC_STAGES;
    stages[0].query = |_, _| std::panic::resume_unwind(Box::new(salsa::Cancelled::Local));
    stages[1].query = |_, _| panic!("the next stage must never run");
    let result = run_unit_with(db.db(), units[0], || {
        vlie_analysis::composition::collect_diagnostics(db.db(), units[0], FullSemantic, &stages)
    });
    assert!(matches!(result, Err(DriverError::Cancelled)));
}

/// A panic in a Kotlin script is a Kotlin internal error, `K90001`, and
/// a Java file's is `J90001` (REQ-9888).
#[test]
fn internal_error_takes_the_script_language() {
    let mut db = TestDb::new();
    let script = db
        .add_file_lang("val a = 1\n", vlie_core::Language::KotlinScript)
        .0;
    let java = db.add_java("class A {}\n").0;
    let script = internal_error(db.db(), script, "analysis");
    let java = internal_error(db.db(), java, "analysis");
    assert_eq!(
        script.kind,
        vlie_diagnostics::DiagnosticKind::KInternalError
    );
    assert_eq!(java.kind, vlie_diagnostics::DiagnosticKind::JInternalError);
}
