// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The state one run's values share: its snapshot, what it has spent and why
//! it must stop.
//!
//! A Starlark value must be `Send + Sync`, and a Salsa database isn't `Sync`,
//! so [`Run`] keeps the snapshot in a slot. Each host read takes it out,
//! queries it with no lock held and puts it back, an unwind included. No
//! host value holds anything borrowed from it, so nothing outlives the run
//! (REQ-0783).

use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use globset::GlobSet;
use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use salsa::{Cancelled, Database as _};
use smol_str::SmolStr;
use starlark::eval::Evaluator;
use vlie_core::{ContentHash, FileId};
use vlie_extension_starlark::Stability;
use vlie_parse_queries::LineIndex;
use vlie_runtime::evaluation::{EvalMode, Verify};
use vlie_salsa::{CallCancellation, SourceFile, VlieDatabase};

use crate::edit_set::{EditSet, Primitive};
use crate::error::ScriptError;
use crate::limits::{CALL_TICKS, Limits, RESNAPSHOT_TICKS, STAGED_READ_TICKS};
use crate::selection::Selection;
use crate::snapshot::{
    Analysis, CodeActionMode, OverlayError, Snapshot, StagedChange, StagedSnapshot, StagedTurns,
    TransactionHostError,
};
use vlie_script_api as api;
use vlie_script_api::PackagedScripts;

/// The refusal of anything that stages an edit in a `read_only` run.
pub const READ_ONLY_REFUSAL: &str = "transaction calls are forbidden in read_only mode";

/// Why a run must end before its script does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The caller cancelled it.
    Cancelled,
    /// A write waits for its snapshot to go.
    Changed,
    /// The deadline passed.
    Deadline { single_call: bool },
    /// A host call would pass the tick budget.
    Ticks(&'static str),
    /// A query this run waited for panicked on another thread.
    Panicked,
    /// A run with no workspace read it.
    NeedsWorkspace,
    /// An overlay passed to `workspace.diagnostics` failed validation.
    InvalidOverlay(String),
    /// A host attribute or check raised an error that must replace Starlark's
    /// generic attribute-missing failure.
    Raised(String),
}

/// Cached per-call staged overlay snapshot for a specific edit content revision.
struct CachedStaged {
    revision: u64,
    changes: Vec<StagedChange>,
    unchanged: Vec<FileId>,
    snapshot: Option<StagedSnapshot>,
}

/// The active read state, with the staged dependent-file selection.
struct StagedRead<'a> {
    db: &'a VlieDatabase,
    analysis: Option<&'a dyn Analysis>,
    checked: std::borrow::Cow<'a, [FileId]>,
}

impl<'a> StagedRead<'a> {
    fn new(
        base: &'a VlieDatabase,
        staged: Option<&'a StagedSnapshot>,
        unchanged: &'a [FileId],
    ) -> Self {
        let Some(snapshot) = staged else {
            return Self {
                db: base,
                analysis: None,
                checked: unchanged.into(),
            };
        };
        let checked = if unchanged.is_empty() {
            std::borrow::Cow::Borrowed(snapshot.checked.as_slice())
        } else {
            let mut ids = snapshot.checked.clone();
            ids.extend_from_slice(unchanged);
            ids.sort_unstable();
            ids.dedup();
            std::borrow::Cow::Owned(ids)
        };
        Self {
            db: snapshot.db.database(),
            analysis: snapshot.analysis.as_deref(),
            checked,
        }
    }
}

/// A rename preview names a file absent from the current snapshot.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the file is gone")]
pub struct MissingPreviewFile(
    /// The file requested by the rename preview.
    pub FileId,
);

/// One run's shared state.
pub struct Run {
    db: Mutex<Option<VlieDatabase>>,
    /// Per-call staged overlay snapshot built on demand after any `tx` edit.
    /// Dropped with [`Run`]; never published or cached as workspace state.
    staged: Mutex<Option<CachedStaged>>,
    /// The staging version whose re-snapshot the run has paid for.
    paid_version: AtomicU64,
    /// The host call currently executing, used when attributing a re-snapshot
    /// tick budget failure.
    current_call: Mutex<&'static str>,
    /// Cancels the queries of `db` and of every handle cloned from it, an
    /// analysis worker's too.
    cancellation: Arc<CallCancellation>,
    /// The workspace root's logical path, without a trailing slash.
    root: SmolStr,
    /// The transform's file-selection preconditions, if declared.
    pub(crate) selection: Option<Selection>,
    analysis: Arc<dyn Analysis>,
    scripts: PackagedScripts,
    /// The type of the object whose call is unpacking its arguments.
    called: Mutex<Option<&'static str>>,
    /// Whether no workspace is loaded, so the first read ends the run.
    detached: bool,
    stability: Stability,
    pub(crate) evaluation: Option<(EvalMode, Verify)>,
    limits: Limits,
    stopped: AtomicBool,
    stop: Mutex<Option<Stop>>,
    /// Ticks charged for host calls, which the evaluator doesn't count.
    charged: AtomicU64,
    /// A host charge exceeded the representable count. The count saturates,
    /// but even a run configured with the maximum budget must refuse it.
    charge_overflowed: AtomicBool,
    /// The evaluator's own ticks at the last host call that could read them.
    ticked: AtomicU64,
    /// When the script last reached a check or a host call.
    progress: Mutex<Instant>,
    lines: Mutex<FxHashMap<(FileId, ContentHash), Arc<LineIndex>>>,
    /// The primitives staged by this evaluator.
    pub(crate) edits: Mutex<EditSet>,
    /// Text provenance `(relative_path, source_name)` recorded by overlay
    /// diagnostic calls during this run.
    overlay_text_sources: Mutex<Vec<(String, String)>>,
}

impl std::fmt::Debug for Run {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Run")
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

/// The error a stopped host call raises. The run's own error replaces it.
pub fn stopped() -> starlark::Error {
    starlark::Error::new_other(ScriptError::Cancelled)
}

/// Whether a write waits for `db`'s revision to end or a lazy text load marked
/// the current revision stale. It can't clear while `db` lives on this revision,
/// so the answer stands for as long as the caller holds it.
fn is_outdated(db: &VlieDatabase) -> bool {
    use vlie_salsa::Db as _;
    // No query runs on this handle between two host calls, so the check
    // unwinds through none and leaves the database as it was.
    db.has_stale_load()
        || matches!(
            Cancelled::catch(AssertUnwindSafe(|| db.unwind_if_revision_cancelled())),
            Err(Cancelled::PendingWrite)
        )
}

/// An error in what the script asked for.
pub fn refuse(message: impl Into<String>) -> starlark::Error {
    starlark::Error::new_other(ScriptError::Raised(message.into()))
}

impl Run {
    /// Whether this run has a transform file-selection restriction.
    pub fn has_selection(&self) -> bool {
        self.selection.is_some()
    }

    /// Whether the run's selection admits this file.
    pub fn admits(&self, db: &VlieDatabase, file: SourceFile) -> bool {
        self.selection
            .as_ref()
            .is_none_or(|selection| selection.admits(self, db, file))
    }

    /// Store a primitive over the base snapshot and invalidate the staged projection.
    pub fn record_primitive(&self, primitive: Primitive) {
        let mut edits = self.edits.lock();
        edits.primitives.push(primitive);
        edits.content_revision = edits.content_revision.saturating_add(1);
    }

    /// Invalidate staged handles after a transaction staging call.
    pub fn advance_staged_version(&self) {
        let mut edits = self.edits.lock();
        edits.staged_version = edits.staged_version.saturating_add(1);
    }

    /// Select files for formatting or import organization on this transaction.
    pub fn postprocess(&self, ids: Vec<FileId>, format: bool) {
        let mut edits = self.edits.lock();
        if format {
            edits.format.extend(ids);
        } else {
            edits.organize.extend(ids);
        }
        edits.content_revision = edits.content_revision.saturating_add(1);
        if self.is_staging() {
            edits.staged_version = edits.staged_version.saturating_add(1);
        }
    }

    /// Request another evaluation pass over the result of this one.
    pub fn request_next_pass(&self) {
        self.edits.lock().next_pass = true;
    }

    pub fn new(
        snapshot: Snapshot,
        stability: Stability,
        limits: Limits,
        detached: bool,
        selection: Option<Selection>,
        evaluation: Option<(EvalMode, Verify)>,
    ) -> Self {
        let Snapshot {
            mut db,
            root,
            analysis,
            scripts,
        } = snapshot;
        let cancellation = Arc::new(CallCancellation::default());
        db.set_call(Some(Arc::clone(&cancellation)));
        Run {
            db: Mutex::new(Some(db)),
            staged: Mutex::new(None),
            paid_version: AtomicU64::new(0),
            current_call: Mutex::new("workspace"),
            cancellation,
            root,
            selection,
            analysis,
            scripts,
            called: Mutex::new(None),
            detached,
            stability,
            evaluation,
            limits,
            stopped: AtomicBool::new(false),
            stop: Mutex::new(None),
            charged: AtomicU64::new(0),
            charge_overflowed: AtomicBool::new(false),
            ticked: AtomicU64::new(0),
            progress: Mutex::new(Instant::now()),
            lines: Mutex::default(),
            edits: Mutex::default(),
            overlay_text_sources: Mutex::default(),
        }
    }

    /// Ends the run for `reason`, unless it is ending for another one, and
    /// unwinds the queries it and its workers are in.
    pub fn stop(&self, reason: Stop) {
        self.stop.lock().get_or_insert(reason);
        self.stopped.store(true, Ordering::Release);
        self.cancel_queries();
    }

    /// Unwinds the queries of a stopped run. Salsa may lose one request that
    /// arrives between two queries, so the watching thread repeats it.
    pub fn cancel_queries(&self) {
        self.cancellation.cancel();
    }

    /// Ends the run because its deadline passed. One native call took most
    /// of the time when the script reached no check for half of it.
    pub fn stop_for_deadline(&self) {
        let single_call = self.progress.lock().elapsed() >= self.limits.deadline / 2;
        self.stop(Stop::Deadline { single_call });
    }

    pub fn stop_reason(&self) -> Option<Stop> {
        self.stop.lock().clone()
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    /// Whether a write waits for the snapshot currently held in `self.db`.
    pub fn is_outdated(&self) -> bool {
        self.db.lock().as_ref().is_some_and(is_outdated)
    }

    /// The evaluator's cancellation check. It never unwinds: a pending write
    /// is caught here and only marks the run (REQ-0788).
    pub fn must_stop(&self) -> bool {
        *self.progress.lock() = Instant::now();
        if self.is_stopped() {
            return true;
        }
        if self.is_outdated() {
            self.stop(Stop::Changed);
        }
        self.is_stopped()
    }

    /// Admits the host call `name` and charges for it (REQ-0784, REQ-0795).
    pub fn enter(&self, name: &'static str, eval: &Evaluator<'_, '_, '_>) -> starlark::Result<()> {
        // The arguments are bound, so no error is theirs any more.
        self.called.lock().take();
        *self.current_call.lock() = name;
        if name.starts_with("tx.")
            && self
                .evaluation
                .is_none_or(|(mode, _)| mode == EvalMode::ReadOnly)
            || name.starts_with("edits.")
                && self
                    .evaluation
                    .is_some_and(|(mode, _)| mode == EvalMode::ReadOnly)
        {
            return Err(refuse(READ_ONLY_REFUSAL));
        }
        self.ticked
            .store(eval.get_total_tick_count(), Ordering::Relaxed);
        if let Some(stability) = api::stability(name)
            && stability > self.stability
        {
            return Err(refuse(format!(
                "`{name}` is experimental in script API {}, so the manifest's `script_api` must be \
                 a range that holds that version",
                vlie_extension_abi::SCRIPT_API_VERSION
            )));
        }
        self.charge(name)
    }

    /// [`Self::enter`] for an attribute, which the evaluator gives no tick
    /// count: the last one a call saw stands in for it.
    pub fn charge(&self, name: &'static str) -> starlark::Result<()> {
        if self.is_stopped() {
            return Err(stopped());
        }
        *self.current_call.lock() = name;
        self.charge_items(CALL_TICKS);
        if self.is_over_budget() {
            self.stop(Stop::Ticks(name));
            return Err(stopped());
        }
        Ok(())
    }

    /// Charges a read of staged state against the tick budget before it, and
    /// the re-snapshot of a staging revision the run reads first.
    fn charge_staged(&self, name: &'static str) -> starlark::Result<()> {
        if self.is_stopped() {
            return Err(stopped());
        }
        let revision = self.content_revision();
        if self.paid_version.swap(revision, Ordering::AcqRel) != revision {
            self.charge_items(RESNAPSHOT_TICKS);
        }
        self.charge_items(STAGED_READ_TICKS);
        if self.is_over_budget() {
            self.stop(Stop::Ticks(name));
            return Err(stopped());
        }
        Ok(())
    }

    /// Whether this run is in a staging mode (`dry_run` or `commit`).
    pub fn is_staging(&self) -> bool {
        self.evaluation
            .is_some_and(|(mode, _)| mode != EvalMode::ReadOnly)
    }

    pub(crate) fn staged_version(&self) -> u64 {
        self.edits.lock().staged_version
    }

    pub(crate) fn content_revision(&self) -> u64 {
        self.edits.lock().content_revision
    }

    /// Snapshot version stamped onto host handles (`0` while reading the base
    /// snapshot, and `content_revision` once `tx` staging has activated the
    /// staged view so any later `tx` or `ctx.edits` change invalidates prior
    /// staged handles).
    pub fn handle_version(&self) -> u64 {
        let edits = self.edits.lock();
        if edits.staged_version == 0 {
            0
        } else {
            edits.content_revision
        }
    }

    /// Runs `work` inside this run's cancellation scope, catching both Salsa
    /// cancellations and `vlie_runtime::cancellation::checkpoint()` unwinds so
    /// no cancellation ever escapes into the Starlark evaluator as a panic.
    fn catch_interruption<R>(&self, work: impl FnOnce() -> R) -> Result<R, Stop> {
        let cancellation = Arc::clone(&self.cancellation);
        // The closure operates only on owned/isolated snapshot data and returns
        // owned results, so an unwind leaves no half-updated state behind.
        std::panic::catch_unwind(AssertUnwindSafe(|| cancellation.scoped(work))).map_err(
            |payload| {
                let outdated = self.is_outdated();
                if let Some(cancelled) = payload.downcast_ref::<Cancelled>() {
                    match cancelled {
                        Cancelled::Local if !outdated => Stop::Cancelled,
                        Cancelled::PropagatedPanic if !outdated => Stop::Panicked,
                        _ => Stop::Changed,
                    }
                } else if vlie_runtime::cancellation::is_checkpoint(payload.as_ref()) {
                    if outdated {
                        Stop::Changed
                    } else {
                        Stop::Cancelled
                    }
                } else {
                    std::panic::resume_unwind(payload);
                }
            },
        )
    }

    /// Ensures `self.staged` holds an up-to-date isolated snapshot for the
    /// current `content_revision`.
    fn ensure_staged(&self) -> starlark::Result<()> {
        let revision = self.content_revision();
        if self.detached {
            self.stop(Stop::NeedsWorkspace);
            return Err(stopped());
        }
        if self.must_stop() {
            return Err(stopped());
        }
        if self
            .staged
            .lock()
            .as_ref()
            .is_some_and(|cached| cached.revision == revision)
        {
            return Ok(());
        }
        let crate::edit_set::Projection { changes, unchanged } =
            self.read_base(|db| crate::edit_set::preview_changes(self, db))??;
        {
            let mut slot = self.staged.lock();
            if let Some(cached) = slot.as_mut()
                && cached.changes == changes
            {
                cached.revision = revision;
                cached.unchanged = unchanged;
                return Ok(());
            }
            // The previous trial no longer represents this edit state.
            slot.take();
        }
        let snapshot = if changes.is_empty() || self.analysis.staged_turns().is_some() {
            None
        } else {
            Some(self.build_staged(&changes)?)
        };
        *self.staged.lock() = Some(CachedStaged {
            revision,
            changes,
            unchanged,
            snapshot,
        });
        Ok(())
    }

    fn build_staged(&self, changes: &[StagedChange]) -> starlark::Result<StagedSnapshot> {
        let cancellation = Arc::clone(&self.cancellation);
        // Keep the base in its slot so the watcher sees waiting writes.
        let base = self
            .db
            .lock()
            .as_ref()
            .cloned()
            .ok_or_else(|| refuse("the workspace is already being read"))?;
        let built =
            self.catch_interruption(|| self.analysis.staged_snapshot(&base, changes, cancellation));
        *self.progress.lock() = Instant::now();
        let built = built.map_err(|reason| {
            self.stop(reason);
            stopped()
        })?;
        if self.must_stop() {
            return Err(stopped());
        }
        built.map_err(|error| self.refuse_overlay(error))
    }

    /// Hand off a cached trial only if it represents the returned transaction.
    /// A gate still validates admission against the owning workspace.
    pub fn retain_staged_trial(&self, tx: &vlie_ide_edit::transaction::RefactoringTransaction) {
        if self
            .staged
            .lock()
            .as_ref()
            .is_none_or(|cached| cached.snapshot.is_none())
        {
            return;
        }
        let Ok(Ok(projection)) = self.read_base(|db| crate::edit_set::transaction_changes(db, tx))
        else {
            return;
        };
        let mut slot = self.staged.lock();
        if slot
            .as_ref()
            .is_some_and(|cached| cached.changes == projection.changes)
            && let Some(trial) = slot
                .take()
                .and_then(|cached| cached.snapshot)
                .and_then(StagedSnapshot::into_trial)
        {
            self.analysis.retain_staged_trial(trial);
        }
    }

    /// Ends the run for a staged snapshot or turn that gave no state to read.
    pub fn refuse_overlay(&self, error: OverlayError) -> starlark::Error {
        match error {
            OverlayError::Changed => self.stop(Stop::Changed),
            OverlayError::Cancelled => {
                let outdated = self.is_outdated();
                self.stop(if outdated {
                    Stop::Changed
                } else {
                    Stop::Cancelled
                });
            }
            OverlayError::Invalid(message) | OverlayError::Failed(message) => {
                return refuse(message);
            }
        }
        stopped()
    }

    /// Runs every staged read under revision admission, reusing the owned
    /// draft of this source state while the turn validates the base revision.
    fn in_turn<R>(
        &self,
        turns: &dyn StagedTurns,
        cached: &mut CachedStaged,
        query: impl FnOnce(StagedRead<'_>) -> R,
    ) -> starlark::Result<R> {
        let Some(base) = self.db.lock().take() else {
            return Err(refuse("the workspace is already being read"));
        };
        let cancellation = Arc::clone(&self.cancellation);
        let mut query = Some(query);
        let mut answer = None;
        let mut stale = false;
        let turn = self.catch_interruption(|| {
            turns.read(
                base,
                &cached.changes,
                cancellation,
                &mut cached.snapshot,
                &mut |base, staged| {
                    if let Some(query) = query.take() {
                        let state = StagedRead::new(base, staged, &cached.unchanged);
                        let db = state.db;
                        answer = Some(Cancelled::catch(AssertUnwindSafe(|| query(state))));
                        stale = vlie_salsa::Db::has_stale_load(db);
                    }
                },
            )
        });
        *self.progress.lock() = Instant::now();
        let turn = turn.map_err(|reason| {
            self.stop(reason);
            stopped()
        })?;
        match turn {
            Ok(mut base) => {
                base.set_call(Some(Arc::clone(&self.cancellation)));
                *self.db.lock() = Some(base);
            }
            Err(error) => return Err(self.refuse_overlay(error)),
        }
        let Some(answer) = answer else {
            return Err(refuse("the write turn read nothing"));
        };
        let outdated = stale || self.is_outdated();
        if outdated {
            self.stop(Stop::Changed);
        }
        let answer = answer.map_err(|cancelled| match cancelled {
            Cancelled::Local if !outdated => Stop::Cancelled,
            Cancelled::PropagatedPanic if !outdated => Stop::Panicked,
            _ => Stop::Changed,
        });
        self.settle_staged(answer, stale)
    }

    /// The answer of a query on staged state, or why the run ends.
    fn settle_staged<R>(&self, answer: Result<R, Stop>, stale: bool) -> starlark::Result<R> {
        match answer {
            Ok(_) if self.is_stopped() => Err(stopped()),
            Ok(answer) => Ok(answer),
            Err(reason) => {
                let reason = if stale && matches!(reason, Stop::Cancelled | Stop::Panicked) {
                    Stop::Changed
                } else {
                    reason
                };
                self.stop(reason);
                Err(stopped())
            }
        }
    }

    /// Records the evaluator's own ticks once it has none left to run.
    pub fn settle(&self, ticks: u64) {
        self.ticked.store(ticks, Ordering::Relaxed);
    }

    /// Whether the evaluator's ticks and the host's charges together pass
    /// the budget.
    pub fn is_over_budget(&self) -> bool {
        let ticked = self.ticked.load(Ordering::Relaxed);
        ticked
            .checked_add(self.charged.load(Ordering::Relaxed))
            .is_none_or(|total| {
                total > self.limits.ticks
                    || (total == u64::MAX && self.charge_overflowed.load(Ordering::Relaxed))
            })
    }

    pub fn charged_ticks(&self) -> u64 {
        self.charged.load(Ordering::Relaxed)
    }

    /// Charges for the items a host call returned, or for ticks spent before
    /// the script's own evaluator starts.
    pub fn charge_items(&self, count: u64) {
        // A charge must never make the run appear farther from its budget.
        if self
            .charged
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |spent| {
                spent.checked_add(count)
            })
            .is_err()
        {
            self.charged.store(u64::MAX, Ordering::Relaxed);
            self.charge_overflowed.store(true, Ordering::Relaxed);
        }
    }

    /// Reads the base snapshot directly (used by staging primitives and final
    /// transaction merging so edit coordinates stay relative to the original
    /// revision).
    pub fn read_base<R>(&self, query: impl FnOnce(&VlieDatabase) -> R) -> starlark::Result<R> {
        /// Puts the snapshot back, on an unwind too.
        struct Lent<'a> {
            slot: &'a Mutex<Option<VlieDatabase>>,
            db: Option<VlieDatabase>,
        }
        impl Drop for Lent<'_> {
            fn drop(&mut self) {
                *self.slot.lock() = self.db.take();
            }
        }

        if self.is_stopped() {
            return Err(stopped());
        }
        if self.detached {
            self.stop(Stop::NeedsWorkspace);
            return Err(stopped());
        }
        let taken = self.db.lock().take();
        let Some(db) = taken else {
            return Err(refuse("the workspace is already being read"));
        };
        let lent = Lent {
            slot: &self.db,
            db: Some(db),
        };
        let Some(db) = &lent.db else {
            return Err(refuse("the workspace is already being read"));
        };
        // Salsa leaves a database usable after its own cancellation, and any
        // other unwind goes through, so nothing broken is seen again.
        let answer = Cancelled::catch(AssertUnwindSafe(|| query(db)));
        let answer = answer.map_err(|cancelled| match cancelled {
            // Only `stop` cancels this handle while the revision is current;
            // a stale lazy load also unwinds with `Cancelled::Local` so the
            // run restarts on the next revision as `Stop::Changed`.
            Cancelled::Local if !is_outdated(db) => Stop::Cancelled,
            // Salsa says this whenever the query it waited for on another
            // thread unwound, for a pending write or stale lazy load as much
            // as for a panic.
            Cancelled::PropagatedPanic if !is_outdated(db) => Stop::Panicked,
            _ => Stop::Changed,
        });
        drop(lent);
        *self.progress.lock() = Instant::now();
        match answer {
            Ok(_) if self.is_stopped() => Err(stopped()),
            Ok(answer) => Ok(answer),
            Err(reason) => {
                // A run that is ending already keeps its reason.
                self.stop(reason);
                Err(stopped())
            }
        }
    }

    /// Reads the active snapshot: the per-call staged overlay snapshot once
    /// any `tx` edit has been staged, or the base snapshot otherwise.
    pub fn read<R>(&self, query: impl FnOnce(&VlieDatabase) -> R) -> starlark::Result<R> {
        if self.staged_version() == 0 {
            return self.read_base(query);
        }
        self.with_staged(|staged| query(staged.db))
    }

    fn with_staged<R>(&self, query: impl FnOnce(StagedRead<'_>) -> R) -> starlark::Result<R> {
        struct LentStaged<'a> {
            slot: &'a Mutex<Option<CachedStaged>>,
            staged: Option<CachedStaged>,
        }
        impl Drop for LentStaged<'_> {
            fn drop(&mut self) {
                *self.slot.lock() = self.staged.take();
            }
        }

        let call = *self.current_call.lock();
        self.charge_staged(call)?;
        self.ensure_staged()?;
        let taken = self.staged.lock().take();
        let Some(cached) = taken else {
            return Err(refuse("the workspace is already being read"));
        };
        let mut lent = LentStaged {
            slot: &self.staged,
            staged: Some(cached),
        };
        let Some(cached) = &mut lent.staged else {
            return Err(refuse("the workspace is already being read"));
        };
        if let Some(turns) = self.analysis.staged_turns() {
            return self.in_turn(turns, cached, query);
        }
        let Some(snapshot) = &cached.snapshot else {
            return self.read_base(|db| query(StagedRead::new(db, None, &cached.unchanged)));
        };
        let answer = self.catch_interruption(|| {
            query(StagedRead::new(
                snapshot.db.database(),
                Some(snapshot),
                &cached.unchanged,
            ))
        });
        let stale = vlie_salsa::Db::has_stale_load(snapshot.db.database()) || self.is_outdated();
        if stale {
            self.stop(Stop::Changed);
        }
        drop(lent);
        *self.progress.lock() = Instant::now();
        self.settle_staged(answer, stale)
    }

    pub fn analysis(&self) -> &dyn Analysis {
        &*self.analysis
    }

    pub fn input_target(&self, target: &str) -> Result<String, TransactionHostError> {
        match vlie_ide_navigation_targets::target::target_path(target) {
            Some((path, suffix)) => Ok(format!("{}{suffix}", self.analysis.input_path(path)?)),
            None => Ok(target.to_owned()),
        }
    }

    pub fn scripts(&self) -> &PackagedScripts {
        &self.scripts
    }

    /// Records that a method of `owner` is being called.
    pub fn calling(&self, owner: &'static str) {
        *self.called.lock() = Some(owner);
    }

    /// The type whose method refused its arguments, if a method did.
    pub fn refused_by(&self) -> Option<&'static str> {
        self.called.lock().take()
    }

    /// The diagnostics of the files `select` names, or with their fixes. Both
    /// run in one read of the active snapshot, so a host call takes one write
    /// turn and is charged once. `select` also gets the files a staged state
    /// lists for a check, and answers `None` to analyze nothing.
    pub fn analyze_selected(
        &self,
        fixes: CodeActionMode,
        select: impl FnOnce(&VlieDatabase, Option<&[FileId]>) -> Option<Vec<FileId>>,
    ) -> starlark::Result<Option<Vec<serde_json::Value>>> {
        let diagnose = |analysis: &dyn Analysis, db: &VlieDatabase, files: &[FileId]| {
            let answer = analysis.diagnostics(db, files, fixes);
            answer.unwrap_or_else(|| {
                // The analysis catches the cancellation of its own threads,
                // so this one looks for the request or the write behind it.
                db.unwind_if_revision_cancelled();
                self.stop(Stop::Changed);
                Vec::new()
            })
        };
        if self.staged_version() == 0 {
            return self.read_base(|db| {
                select(db, None).map(|files| diagnose(&*self.analysis, db, &files))
            });
        }
        self.with_staged(|staged| {
            let analysis = staged.analysis.unwrap_or(&*self.analysis);
            select(staged.db, Some(&staged.checked))
                .map(|files| diagnose(analysis, staged.db, &files))
        })
    }

    /// Diagnostics for `tx.check(paths)` on the staged state (or the base
    /// snapshot when nothing has been staged yet), with `codeActions` included.
    pub fn check_staged(
        &self,
        globs: Option<&GlobSet>,
    ) -> starlark::Result<Vec<serde_json::Value>> {
        let found = self.analyze_selected(CodeActionMode::Include, |db, checked| {
            if globs.is_none()
                && let Some(checked) = checked
            {
                return Some(checked.to_vec());
            }
            let ids: Vec<FileId> = crate::selection::matching_files(self, db, globs)
                .iter()
                .map(|file| file.file_id(db))
                .collect();
            Some(if globs.is_some() {
                ids
            } else {
                self.analysis.checked(db, ids)
            })
        })?;
        Ok(found.unwrap_or_default())
    }

    /// The diagnostics of proposed source `overlays`, checked in a private
    /// workspace snapshot (layered over staged edits when any `tx` call has
    /// staged changes). Leaves `self.db` in its slot so a waiting editor write
    /// is observed promptly by the watching thread (REQ-0788).
    pub fn analyze_overlays(
        &self,
        overlays: &[(std::path::PathBuf, Arc<str>)],
        paths: Option<&dyn Fn(&str) -> bool>,
    ) -> starlark::Result<Vec<serde_json::Value>> {
        if self.is_stopped() {
            return Err(stopped());
        }
        if self.detached {
            self.stop(Stop::NeedsWorkspace);
            return Err(stopped());
        }
        if self.must_stop() {
            return Err(stopped());
        }
        let cancellation = Arc::clone(&self.cancellation);
        let result = if self.staged_version() == 0 {
            match self.catch_interruption(|| {
                self.analysis
                    .overlay_diagnostics(overlays, paths, cancellation)
            }) {
                Ok(result) => result,
                Err(reason) => {
                    self.stop(reason);
                    return Err(stopped());
                }
            }
        } else {
            self.with_staged(|staged| {
                let analysis = staged.analysis.unwrap_or(&*self.analysis);
                analysis.staged_overlay_diagnostics(staged.db, overlays, paths, cancellation)
            })?
        };
        *self.progress.lock() = Instant::now();
        if self.is_stopped() {
            return Err(stopped());
        }
        match result {
            Ok(found) => {
                if !found.text_sources.is_empty() {
                    let mut recorded = self.overlay_text_sources.lock();
                    for (path, source) in found.text_sources {
                        if let Some(entry) = recorded.iter_mut().find(|(p, _)| *p == path) {
                            entry.1 = source;
                        } else {
                            recorded.push((path, source));
                        }
                    }
                }
                Ok(found.diagnostics)
            }
            Err(OverlayError::Invalid(message)) => {
                self.stop(Stop::InvalidOverlay(message));
                Err(stopped())
            }
            Err(OverlayError::Cancelled) => {
                self.stop(if self.is_outdated() {
                    Stop::Changed
                } else {
                    Stop::Cancelled
                });
                Err(stopped())
            }
            Err(OverlayError::Failed(message)) => Err(refuse(message)),
            Err(error @ OverlayError::Changed) => Err(self.refuse_overlay(error)),
        }
    }

    /// Takes the text provenance recorded by overlay checks during this run.
    pub fn take_overlay_text_sources(&self) -> Vec<(String, String)> {
        std::mem::take(&mut *self.overlay_text_sources.lock())
    }

    /// `path` as the workspace shows it, relative to its root.
    pub fn shown_path<'a>(&self, path: &'a str) -> &'a str {
        if self.root.is_empty() {
            return path;
        }
        if self.root.as_str() == "/" {
            return path.strip_prefix('/').unwrap_or(path);
        }
        path.strip_prefix(self.root.as_str())
            .and_then(|below| below.strip_prefix('/'))
            .unwrap_or(path)
    }

    /// Project a rename preview's moves onto workspace-relative paths in
    /// path and new-name order.
    ///
    /// # Errors
    /// Returns an error if any file has disappeared from the snapshot.
    pub fn preview_moves(
        &self,
        db: &VlieDatabase,
        moves: &[(FileId, String)],
    ) -> Result<Vec<(String, String)>, MissingPreviewFile> {
        let mut out = Vec::with_capacity(moves.len());
        for (file, new_name) in moves {
            let file = db.lookup_file(*file).ok_or(MissingPreviewFile(*file))?;
            out.push((self.shown_path(file.path(db)).to_owned(), new_name.clone()));
        }
        out.sort();
        Ok(out)
    }

    /// The workspace root's logical path.
    pub fn root(&self) -> &str {
        &self.root
    }

    /// The line starts of `file`, keyed by `(FileId, ContentHash)` so staged
    /// overlay snapshots never reuse stale line starts from the base snapshot.
    pub fn lines(&self, db: &VlieDatabase, file: SourceFile) -> Arc<LineIndex> {
        let key = (file.file_id(db), file.content_hash(db));
        if let Some(lines) = self.lines.lock().get(&key) {
            return Arc::clone(lines);
        }
        let lines = Arc::new(LineIndex::new(file.content(db)));
        self.lines.lock().insert(key, Arc::clone(&lines));
        lines
    }
}
