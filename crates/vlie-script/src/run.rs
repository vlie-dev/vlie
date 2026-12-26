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

use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use salsa::{Cancelled, Database as _};
use smol_str::SmolStr;
use starlark::any::ProvidesStaticType;
use starlark::eval::Evaluator;
use vlie_common::FileId;
use vlie_common::evaluation::{EvalMode, Verify};
use vlie_parser::LineIndex;
use vlie_salsa::{CallCancellation, SourceFile, VlieDatabase};
use vlie_starlark::Stability;

use crate::api;
use crate::error::ScriptError;
use crate::limits::{CALL_TICKS, Limits};
use crate::snapshot::{Analysis, PackagedScripts, Snapshot};
use crate::workspace::Selection;

/// The refusal of anything that stages an edit in a `read_only` run.
pub(crate) const READ_ONLY_REFUSAL: &str = "transaction calls are forbidden in read_only mode";

/// Why a run must end before its script does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Stop {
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
}

/// The run as a global function reaches it, which has no host value to
/// reach it through.
#[derive(ProvidesStaticType)]
pub(crate) struct Host(pub(crate) Arc<Run>);

/// One run's shared state.
pub(crate) struct Run {
    db: Mutex<Option<VlieDatabase>>,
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
    /// The evaluator's own ticks at the last host call that could read them.
    ticked: AtomicU64,
    /// When the script last reached a check or a host call.
    progress: Mutex<Instant>,
    lines: Mutex<FxHashMap<FileId, Arc<LineIndex>>>,
    /// The primitives staged by this evaluator.
    pub(crate) edits: Mutex<crate::edits::EditSet>,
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
pub(crate) fn stopped() -> starlark::Error {
    starlark::Error::new_other(ScriptError::Cancelled)
}

/// Whether a write waits for `db`'s revision to end. It can't start while
/// `db` lives, so the answer stands for as long as the caller holds it.
fn is_outdated(db: &VlieDatabase) -> bool {
    // No query runs on this handle between two host calls, so the check
    // unwinds through none and leaves the database as it was.
    Cancelled::catch(AssertUnwindSafe(|| db.unwind_if_revision_cancelled())).is_err()
}

/// An error in what the script asked for.
pub(crate) fn refuse(message: impl Into<String>) -> starlark::Error {
    starlark::Error::new_other(ScriptError::Raised(message.into()))
}

impl Run {
    pub(crate) fn new(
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
            ticked: AtomicU64::new(0),
            progress: Mutex::new(Instant::now()),
            lines: Mutex::default(),
            edits: Mutex::default(),
            overlay_text_sources: Mutex::default(),
        }
    }

    /// Ends the run for `reason`, unless it is ending for another one, and
    /// unwinds the queries it and its workers are in.
    pub(crate) fn stop(&self, reason: Stop) {
        self.stop.lock().get_or_insert(reason);
        self.stopped.store(true, Ordering::Release);
        self.cancel_queries();
    }

    /// Unwinds the queries of a stopped run. Salsa may lose one request that
    /// arrives between two queries, so the watching thread repeats it.
    pub(crate) fn cancel_queries(&self) {
        self.cancellation.cancel();
    }

    /// Ends the run because its deadline passed. One native call took most
    /// of the time when the script reached no check for half of it.
    pub(crate) fn stop_for_deadline(&self) {
        let single_call = self.progress.lock().elapsed() >= self.limits.deadline / 2;
        self.stop(Stop::Deadline { single_call });
    }

    pub(crate) fn stop_reason(&self) -> Option<Stop> {
        self.stop.lock().clone()
    }

    pub(crate) fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    /// Whether a write waits for the snapshot currently held in `self.db`.
    pub(crate) fn is_outdated(&self) -> bool {
        self.db.lock().as_ref().is_some_and(is_outdated)
    }

    /// The evaluator's cancellation check. It never unwinds: a pending write
    /// is caught here and only marks the run (REQ-0788).
    pub(crate) fn must_stop(&self) -> bool {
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
    pub(crate) fn enter(
        &self,
        name: &'static str,
        eval: &Evaluator<'_, '_, '_>,
    ) -> starlark::Result<()> {
        // The arguments are bound, so no error is theirs any more.
        self.called.lock().take();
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
                vlie_ext_abi::SCRIPT_API_VERSION
            )));
        }
        self.charge(name)
    }

    /// [`Self::enter`] for an attribute, which the evaluator gives no tick
    /// count: the last one a call saw stands in for it.
    pub(crate) fn charge(&self, name: &'static str) -> starlark::Result<()> {
        if self.is_stopped() {
            return Err(stopped());
        }
        if self.is_over_budget() {
            self.stop(Stop::Ticks(name));
            return Err(stopped());
        }
        self.charge_items(CALL_TICKS);
        Ok(())
    }

    /// Records the evaluator's own ticks once it has none left to run.
    pub(crate) fn settle(&self, ticks: u64) {
        self.ticked.store(ticks, Ordering::Relaxed);
    }

    /// Whether the evaluator's ticks and the host's charges together pass
    /// the budget.
    pub(crate) fn is_over_budget(&self) -> bool {
        let ticked = self.ticked.load(Ordering::Relaxed);
        ticked.saturating_add(self.charged.load(Ordering::Relaxed)) > self.limits.ticks
    }

    /// Charges for the items a host call returned, or for ticks spent before
    /// the script's own evaluator starts.
    pub(crate) fn charge_items(&self, count: u64) {
        self.charged.fetch_add(count, Ordering::Relaxed);
    }

    /// Reads the snapshot.
    pub(crate) fn read<R>(&self, query: impl FnOnce(&VlieDatabase) -> R) -> starlark::Result<R> {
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
            // Only `stop` cancels this handle, so its reason stands.
            Cancelled::Local => Stop::Cancelled,
            // Salsa says this whenever the query it waited for on another
            // thread unwound, for a pending write as much as for a panic.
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

    pub(crate) fn analysis(&self) -> &dyn Analysis {
        &*self.analysis
    }

    pub(crate) fn scripts(&self) -> &PackagedScripts {
        &self.scripts
    }

    /// Records that a method of `owner` is being called.
    pub(crate) fn calling(&self, owner: &'static str) {
        *self.called.lock() = Some(owner);
    }

    /// The type whose method refused its arguments, if a method did.
    pub(crate) fn refused_by(&self) -> Option<&'static str> {
        self.called.lock().take()
    }

    /// The diagnostics of `files`, or with their fixes.
    pub(crate) fn analyze(
        &self,
        files: &[FileId],
        fixes: crate::snapshot::Fixes,
    ) -> starlark::Result<Vec<serde_json::Value>> {
        self.read(|db| {
            let answer = self.analysis.diagnostics(db, files, fixes);
            answer.unwrap_or_else(|| {
                // The analysis catches the cancellation of its own threads,
                // so this one looks for the request or the write behind it.
                db.unwind_if_revision_cancelled();
                self.stop(Stop::Changed);
                Vec::new()
            })
        })
    }

    /// The diagnostics of proposed source `overlays`, checked in a private
    /// workspace snapshot. Leaves `self.db` in its slot so a waiting editor
    /// write is observed promptly by the watching thread (REQ-0788).
    pub(crate) fn analyze_overlays(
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
        let result = self
            .analysis
            .overlay_diagnostics(overlays, paths, cancellation);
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
            Err(crate::snapshot::OverlayError::Invalid(message)) => {
                self.stop(Stop::InvalidOverlay(message));
                Err(stopped())
            }
            Err(crate::snapshot::OverlayError::Cancelled) => {
                self.stop(Stop::Cancelled);
                Err(stopped())
            }
            Err(crate::snapshot::OverlayError::Failed(message)) => Err(refuse(message)),
        }
    }

    /// Takes the text provenance recorded by overlay checks during this run.
    pub(crate) fn take_overlay_text_sources(&self) -> Vec<(String, String)> {
        std::mem::take(&mut *self.overlay_text_sources.lock())
    }

    /// `path` as the workspace shows it, relative to its root.
    pub(crate) fn shown_path<'a>(&self, path: &'a str) -> &'a str {
        path.strip_prefix(self.root.as_str())
            .and_then(|below| below.strip_prefix('/'))
            .filter(|_| !self.root.is_empty())
            .unwrap_or(path)
    }

    /// The workspace root's logical path.
    pub(crate) fn root(&self) -> &str {
        &self.root
    }

    /// The line starts of `file`, built once per run.
    pub(crate) fn lines(&self, db: &VlieDatabase, file: SourceFile) -> Arc<LineIndex> {
        let id = file.file_id(db);
        if let Some(lines) = self.lines.lock().get(&id) {
            return Arc::clone(lines);
        }
        let lines = Arc::new(LineIndex::new(file.content(db)));
        self.lines.lock().insert(id, Arc::clone(&lines));
        lines
    }
}
