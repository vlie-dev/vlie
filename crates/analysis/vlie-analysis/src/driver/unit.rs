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
pub enum Unwound {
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
///
/// # Errors
/// Returns the classified unwind when work does not complete.
pub fn catch_unit<T>(db: &dyn Db, work: impl FnOnce() -> T) -> Result<T, Unwound> {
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
pub const PANIC_SUMMARY: &str = "a panic, whose message is in the log";

/// The internal-error diagnostic for a unit whose analysis panicked
/// (REQ-9888).
///
/// It points at the file's first line, the one place every file has, so an
/// editor shows it at the top. An empty file gets an empty range, built
/// directly because [`Diagnostic::new`] rejects empty ranges for diagnostics
/// about source text, and this one is about Vlie.
pub fn internal_error(db: &dyn Db, unit: SourceFile, stage: &str) -> Diagnostic {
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
/// as partial.
///
/// # Errors
/// Returns a cancellation when the batch is no longer current.
pub fn run_unit<D>(db: &D, unit: SourceFile) -> Result<UnitReport, DriverError>
where
    D: Db,
{
    run_unit_with(db, unit, || {
        crate::compute_file_diagnostics(db, unit, vlie_salsa::AvailabilityLevel::FullSemantic)
    })
}

/// [`run_unit`] using the caller’s analysis.
///
/// # Errors
/// Returns a cancellation when the revision becomes stale.
pub fn run_unit_with<D>(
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
