// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One unit's analysis and the boundary its failures stop at: a
//! cancellation abandons the batch, and a panic marks a report partial
//! with an internal error for each failed stage (REQ-1228, REQ-9888).

use std::sync::Arc;
use std::time::Instant;

use smol_str::SmolStr;
use vlie_diagnostics::Diagnostic;
use vlie_salsa::{Db, SourceFile};

use super::{DriverError, UnitReport};

/// What unwinding out of one unit's work meant.
pub(super) enum Unwound {
    /// A newer revision cancelled the work; the batch has no useful answer.
    Cancelled(salsa::Cancelled),
    /// The work itself panicked, here or on a thread it was blocked on.
    Panicked(SmolStr),
}

/// Run `work`, telling a Salsa cancellation apart from any other panic.
///
/// A blocked worker sees PropagatedPanic even when the owner unwound
/// because of a pending write or a cancelled caller. Probe both to tell
/// those apart.
pub(super) fn catch_unit<T>(db: &dyn Db, work: impl FnOnce() -> T) -> Result<T, Unwound> {
    // Salsa drops a request that arrives between two queries, so each unit
    // of work asks before it starts.
    if db.call_cancelled() {
        return Err(Unwound::Cancelled(salsa::Cancelled::Local));
    }
    // Salsa releases query state on unwind. Stage output is accepted only
    // on return, and post-processing owns its buffer, which remains valid
    // if a pass stops midway, so asserting unwind safety is sound.
    vlie_runtime::isolation::catch(std::panic::AssertUnwindSafe(work)).map_err(|payload| {
        if vlie_runtime::cancellation::is_checkpoint(payload.as_ref()) {
            return Unwound::Cancelled(salsa::Cancelled::Local);
        }
        match payload.downcast::<salsa::Cancelled>() {
            Ok(cancelled)
                if matches!(*cancelled, salsa::Cancelled::PropagatedPanic)
                    && !db.call_cancelled()
                    && !db.has_stale_load() =>
            {
                match salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
                    db.unwind_if_revision_cancelled();
                })) {
                    Err(cancelled) => Unwound::Cancelled(cancelled),
                    Ok(()) => Unwound::Panicked(SmolStr::new("a query on another thread panicked")),
                }
            }
            Ok(cancelled) => Unwound::Cancelled(*cancelled),
            Err(payload) => Unwound::Panicked(panic_message(payload.as_ref())),
        }
    })
}

/// Recover failures of independent stages at the untracked boundary.
pub(crate) struct StageFailures<'db> {
    db: &'db dyn Db,
    unit: SourceFile,
    errors: Vec<Diagnostic>,
}

impl<'db> StageFailures<'db> {
    pub(crate) fn new(db: &'db dyn Db, unit: SourceFile) -> Self {
        Self {
            db,
            unit,
            errors: Vec::new(),
        }
    }

    pub(crate) fn run<T>(&mut self, stage: &str, work: impl FnOnce() -> T) -> Option<T> {
        match catch_unit(self.db, work) {
            Ok(value) => Some(value),
            Err(Unwound::Cancelled(cancelled)) => std::panic::resume_unwind(Box::new(cancelled)),
            Err(Unwound::Panicked(message)) => {
                log_panic_unwind(self.db, self.unit, stage, &message);
                self.errors.push(internal_error(self.db, self.unit, stage));
                None
            }
        }
    }

    pub(crate) fn finish(self, mut diagnostics: Vec<Diagnostic>) -> crate::DiagnosticReport {
        let partial = !self.errors.is_empty();
        // Internal errors bypass compiler suppression and per-position
        // deduplication, so even a source error at byte zero survives.
        diagnostics.extend(self.errors);
        // Stable ordering preserves stage order for equal ranges (REQ-9893).
        diagnostics.sort_by_key(|d| (d.range.start(), d.range.end()));
        crate::DiagnosticReport {
            diagnostics: Arc::from(diagnostics),
            partial,
            capped: false,
        }
    }
}

/// The message a panic carried, or a placeholder when it carried none.
fn panic_message(payload: &(dyn std::any::Any + Send)) -> SmolStr {
    if let Some(message) = payload.downcast_ref::<&str>() {
        SmolStr::new(message)
    } else if let Some(message) = payload.downcast_ref::<String>() {
        SmolStr::new(message)
    } else {
        SmolStr::new("no message")
    }
}

/// The stable panic summary used by internal-error diagnostics.
///
/// The same text for every panic, because the panic's own message is not:
/// a worker blocked on a query another worker runs sees that query's panic
/// only as `salsa::Cancelled::PropagatedPanic`, and Salsa answers a later
/// read of a cycle head that panicked the same way, so which unit gets the
/// message depends on which worker ran the query first. Output must not
/// depend on that (REQ-7370), so the message goes to the log
/// ([`log_panic`]) and the diagnostic says only that a panic happened.
pub(super) const PANIC_SUMMARY: &str = "a panic, whose message is in the log";

/// The internal-error diagnostic for a unit whose analysis panicked
/// (REQ-9888).
///
/// It points at the file's first line, the one place every file has, so an
/// editor shows it at the top. An empty file gets an empty range, built
/// directly because [`Diagnostic::new`] rejects empty ranges for diagnostics
/// about source text, and this one is about Vlie.
fn internal_error(db: &dyn Db, unit: SourceFile, stage: &str) -> Diagnostic {
    let kind = match unit.language(db) {
        vlie_core::Language::Kotlin | vlie_core::Language::KotlinScript => {
            vlie_diagnostics::DiagnosticKind::KInternalError
        }
        _ => vlie_diagnostics::DiagnosticKind::JInternalError,
    };
    let content = unit.content(db);
    let first_line = content.find('\n').unwrap_or(content.len());
    let range = rowan::TextRange::up_to(rowan::TextSize::from(
        first_line.min(u32::MAX as usize) as u32
    ));
    Diagnostic {
        kind,
        range,
        args: Box::from([SmolStr::new(stage), SmolStr::new(PANIC_SUMMARY)]),
        context: None,
    }
}

/// Analyze one unit at full availability. Report interrupted diagnostic work
/// as partial and return an error for the batch on cancellation.
pub(super) fn run_unit<D>(db: &D, unit: SourceFile) -> Result<UnitReport, DriverError>
where
    D: Db,
{
    run_unit_with(db, unit, || {
        crate::compute_file_diagnostics(db, unit, vlie_salsa::AvailabilityLevel::FullSemantic)
    })
}

/// [`run_unit`] with the analysis as a parameter, so a test can make one
/// unit's analysis panic.
pub(super) fn run_unit_with<D>(
    db: &D,
    unit: SourceFile,
    analyze: impl FnOnce() -> crate::DiagnosticReport,
) -> Result<UnitReport, DriverError>
where
    D: Db,
{
    let started = Instant::now();
    let caught = catch_unit(db, analyze);
    let elapsed = started.elapsed();
    let report = match caught {
        Ok(report) => report,
        Err(Unwound::Cancelled(_)) => return Err(DriverError::Cancelled),
        Err(Unwound::Panicked(message)) => {
            log_panic(db, unit, "collecting", &message)?;
            return panicked_unit(db, unit, elapsed);
        }
    };
    Ok(UnitReport {
        unit,
        diagnostics: report.diagnostics,
        partial: report.partial,
        capped: report.capped,
        elapsed,
    })
}

/// Log the panic `message` raised while `stage` ran for `unit`, every
/// panic, wherever it was caught: the diagnostic doesn't carry it
/// ([`PANIC_SUMMARY`]), so the log is where it is read.
pub(super) fn log_panic(
    db: &dyn Db,
    unit: SourceFile,
    stage: &str,
    message: &str,
) -> Result<(), DriverError> {
    // The path is a Salsa input. This read-only probe leaves no partial
    // state on cancellation.
    salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
        log_panic_unwind(db, unit, stage, message);
    }))
    .map_err(|_| DriverError::Cancelled)
}

fn log_panic_unwind(db: &dyn Db, unit: SourceFile, stage: &str, message: &str) {
    db.unwind_if_revision_cancelled();
    tracing::error!(file = %unit.path(db), stage, message, "analysis panicked");
}

/// Mark a unit partial due to a panic outside a diagnostic stage.
pub(super) fn mark_unit_panicked(db: &dyn Db, report: &mut UnitReport) -> Result<(), DriverError> {
    let report_with_error = salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
        db.unwind_if_revision_cancelled();
        let mut diagnostics = report.diagnostics.to_vec();
        diagnostics.push(internal_error(db, report.unit, "analysis"));
        diagnostics.sort_by_key(|d| (d.range.start(), d.range.end()));
        Arc::from(diagnostics)
    }))
    .map_err(|_| DriverError::Cancelled)?;
    report.diagnostics = report_with_error;
    report.partial = true;
    Ok(())
}

fn panicked_unit(
    db: &dyn Db,
    unit: SourceFile,
    elapsed: std::time::Duration,
) -> Result<UnitReport, DriverError> {
    let mut report = UnitReport {
        unit,
        diagnostics: Arc::from([]),
        partial: false,
        capped: false,
        elapsed,
    };
    mark_unit_panicked(db, &mut report)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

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
            let mut stages = crate::composition::DIAGNOSTIC_STAGES;
            assert_eq!(stages[failed].name, stage);
            stages[failed].query = panicking_stage;
            let report = run_unit_with(db.db(), file, || {
                crate::composition::collect_diagnostics(db.db(), file, FullSemantic, &stages)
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
        let mut stages = crate::composition::DIAGNOSTIC_STAGES;
        // The Java not-a-statement placement pass asks the CST to cover
        // this range, deliberately outside the file.
        stages[0].query = |_, _| {
            Arc::from([Diagnostic::new(
                DiagnosticKind::JNotAStatement,
                rowan::TextRange::new(100.into(), 101.into()),
            )])
        };
        let report = run_unit_with(db.db(), file, || {
            crate::composition::collect_diagnostics(db.db(), file, FullSemantic, &stages)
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
        let suppressions = crate::suppression::suppressions(db.db(), file);
        assert!(suppressions.iter().any(|entry| {
            entry.scope.contains_range(range) && entry.names.iter().any(|name| name == "J90001")
        }));
        let unused = Diagnostic::new(DiagnosticKind::UnusedImport, range);
        assert!(crate::suppression::is_suppressed(
            &suppressions,
            &unused,
            unused.kind.default_severity()
        ));

        let mut stages = crate::composition::DIAGNOSTIC_STAGES;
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
            crate::composition::collect_diagnostics(db.db(), file, FullSemantic, &stages)
        })
        .unwrap();
        assert!(report.partial);
        assert!(
            report.diagnostics.iter().any(|d| {
                d.kind == DiagnosticKind::JNotAStatement && d.reported_at() == 0.into()
            })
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
        let mut stages = crate::composition::DIAGNOSTIC_STAGES;
        stages[0].query = |_, _| std::panic::resume_unwind(Box::new(salsa::Cancelled::Local));
        stages[1].query = |_, _| panic!("the next stage must never run");
        let result = run_unit_with(db.db(), units[0], || {
            crate::composition::collect_diagnostics(db.db(), units[0], FullSemantic, &stages)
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
}
