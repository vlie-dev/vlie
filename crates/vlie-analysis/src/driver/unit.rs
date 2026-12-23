// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One unit's analysis and the boundary its failures stop at: a
//! cancellation abandons the batch, and any other panic becomes one
//! internal-error diagnostic for that unit alone (REQ-9888).

use std::sync::Arc;
use std::time::Instant;

use smol_str::SmolStr;
use vlie_common::Diagnostic;
use vlie_salsa::{Db, SourceFile};

use super::{DriverError, UnitReport};

/// What unwinding out of one unit's work meant.
pub(super) enum Unwound {
    /// A newer revision cancelled the work; the batch has no useful answer.
    Cancelled,
    /// The work itself panicked, here or on a thread it was blocked on.
    Panicked(SmolStr),
}

/// Run `work`, telling a Salsa cancellation apart from any other panic.
///
/// A blocked worker sees PropagatedPanic even when the owner unwound
/// because of a pending write. Probe the revision to tell those apart.
pub(super) fn catch_unit<T>(db: &dyn Db, work: impl FnOnce() -> T) -> Result<T, Unwound> {
    // `AssertUnwindSafe`: callers pass closures that touch only a database
    // handle and Salsa input handles. Salsa's state survives an unwind through
    // a query — it releases the query and lets the next caller re-execute it —
    // and the driver discards everything the unwound unit built.
    vlie_common::isolation::catch(std::panic::AssertUnwindSafe(work)).map_err(|payload| {
        match payload.downcast_ref::<salsa::Cancelled>() {
            Some(salsa::Cancelled::PropagatedPanic) => {
                // The probe only reads the cancellation flag and holds no partial state.
                if salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
                    db.unwind_if_revision_cancelled();
                }))
                .is_err()
                {
                    Unwound::Cancelled
                } else {
                    Unwound::Panicked(SmolStr::new("a query on another thread panicked"))
                }
            }
            // `Local`, `PendingWrite`, and any variant a later Salsa adds:
            // the enum is non-exhaustive, and every other variant means a
            // newer revision or an explicit cancellation.
            Some(_) => Unwound::Cancelled,
            None => Unwound::Panicked(panic_message(payload.as_ref())),
        }
    })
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

/// What the internal-error diagnostic of a panicked unit says failed.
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
fn internal_error<D>(db: &D, unit: SourceFile) -> Diagnostic
where
    D: Db,
{
    let kind = match unit.language(db) {
        vlie_common::Language::Kotlin | vlie_common::Language::KotlinScript => {
            vlie_common::DiagnosticKind::KInternalError
        }
        _ => vlie_common::DiagnosticKind::JInternalError,
    };
    let content = unit.content(db);
    let first_line = content.find('\n').unwrap_or(content.len());
    let range = rowan::TextRange::up_to(rowan::TextSize::from(
        first_line.min(u32::MAX as usize) as u32
    ));
    Diagnostic {
        kind,
        range,
        args: Box::from([SmolStr::new("analysis"), SmolStr::new(PANIC_SUMMARY)]),
        context: None,
    }
}

/// Analyze one unit. A cancellation becomes an error for the batch; any other
/// panic becomes one internal-error diagnostic for this unit alone, so every
/// other unit keeps its results (REQ-9888).
pub(super) fn run_unit<D>(db: &D, unit: SourceFile) -> Result<UnitReport, DriverError>
where
    D: Db,
{
    run_unit_with(db, unit, || crate::all_diagnostics(db, unit))
}

/// [`run_unit`] with the analysis as a parameter, so a test can make one
/// unit's analysis panic.
pub(super) fn run_unit_with<D>(
    db: &D,
    unit: SourceFile,
    analyze: impl FnOnce() -> Arc<[Diagnostic]>,
) -> Result<UnitReport, DriverError>
where
    D: Db,
{
    let started = Instant::now();
    let caught = catch_unit(db, analyze);
    let elapsed = started.elapsed();
    let diagnostics = match caught {
        Ok(diagnostics) => diagnostics,
        Err(Unwound::Cancelled) => return Err(DriverError::Cancelled),
        Err(Unwound::Panicked(message)) => {
            log_panic(db, unit, "collecting", &message)?;
            return panicked_unit(db, unit, elapsed);
        }
    };
    Ok(UnitReport {
        unit,
        diagnostics,
        elapsed,
    })
}

/// Whether `report` is the one internal error of a unit whose analysis
/// panicked ([`panicked_unit`]).
pub(super) fn is_panicked(report: &UnitReport) -> bool {
    matches!(
        &report.diagnostics[..],
        [only] if matches!(
            only.kind,
            vlie_common::DiagnosticKind::JInternalError
                | vlie_common::DiagnosticKind::KInternalError
        ) && only.args.get(1).map(SmolStr::as_str) == Some(PANIC_SUMMARY)
    )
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
        db.unwind_if_revision_cancelled();
        tracing::error!(file = %unit.path(db), stage, message, "analysis panicked");
    }))
    .map_err(|_| DriverError::Cancelled)
}

/// The report of a unit whose analysis panicked: one internal-error
/// diagnostic and nothing else (REQ-9888).
pub(super) fn panicked_unit<D>(
    db: &D,
    unit: SourceFile,
    elapsed: std::time::Duration,
) -> Result<UnitReport, DriverError>
where
    D: Db,
{
    // The language and first line are Salsa inputs. This read-only fallback
    // leaves no partial state on cancellation.
    let error = salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
        db.unwind_if_revision_cancelled();
        internal_error(db, unit)
    }))
    .map_err(|_| DriverError::Cancelled)?;
    Ok(UnitReport {
        unit,
        diagnostics: Arc::from([error]),
        elapsed,
    })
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
        assert!(matches!(caught, Err(Unwound::Cancelled)));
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
        assert!(matches!(caught, Err(Unwound::Cancelled)));
    }

    /// The internal-error diagnostic names the stage and says a panic
    /// happened, the same words whatever the panic said, points at the
    /// file's first line, and takes the file's language (REQ-9888).
    #[test]
    fn internal_error_points_at_the_first_line() {
        let mut db = TestDb::new();
        let unit = db.add_kotlin("class A\nclass B\n").0;
        let diagnostic = internal_error(db.db(), unit);
        assert_eq!(diagnostic.kind, vlie_common::DiagnosticKind::KInternalError);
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
        assert_eq!(&*owner.diagnostics, [internal_error(db.db(), units[0])]);
    }
    /// A panic in a Kotlin script is a Kotlin internal error, `K90001`, and
    /// a Java file's is `J90001` (REQ-9888).
    #[test]
    fn internal_error_takes_the_script_language() {
        let mut db = TestDb::new();
        let script = db
            .add_file_lang("val a = 1\n", vlie_common::Language::KotlinScript)
            .0;
        let java = db.add_java("class A {}\n").0;
        let script = internal_error(db.db(), script);
        let java = internal_error(db.db(), java);
        assert_eq!(script.kind, vlie_common::DiagnosticKind::KInternalError);
        assert_eq!(java.kind, vlie_common::DiagnosticKind::JInternalError);
    }
}
