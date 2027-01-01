// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Work that goes on inside its run across the changes that cancel it
//! (SPC-0260).
//!
//! A resuming run starts on a snapshot as any run does. When a change
//! cancels what it did there, it asks the main loop for a newer snapshot
//! through the loopback, holding none. The main loop answers after the write
//! that cancelled the run, so the ask never adds to the snapshots that write
//! waited on. It hands over a snapshot of its current revision only when the
//! run's [`Reruns`] let it go on after the changes since the last one, and
//! it hands it over through the snapshot guard's claim (REQ-8796). The run
//! keeps its background permit across the snapshots it takes (REQ-1300). A
//! reload or storage rebuild refuses every ask, because the work can
//! retain input handles from its first snapshot.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use parking_lot::Mutex;
use tokio::sync::oneshot;
use vlie_salsa::VlieDatabase;

use super::reruns::{SnapshotRoute, SnapshotWanted};
use vlie_lsp_scheduling::revisions::{Reruns, SnapshotVersion, StartKind};
use super::{CancelHandle, Lease, Run, Work, unwound};
use crate::cancellation::revision_cancelled;
use vlie_lsp_scheduling::snapshots::Claim;
use crate::server::ServerState;
use vlie_lsp_scheduling::gates::{GateMark, TurnCause};

/// How a run's resuming work asks for newer snapshots: the loopback to the
/// main loop, the run's rerun rules, and the revision of the last snapshot
/// the run took, which a rerun of the run asks from as well.
#[derive(Clone)]
pub struct Resume {
    route: SnapshotRoute,
    reruns: Reruns,
    latest: Arc<Mutex<Latest>>,
}

/// The last snapshot a run took, or before its first one the revision it
/// asks from, with a mark no gate settles.
#[derive(Default)]
struct Latest {
    version: SnapshotVersion,
    gate: GateMark,
}

impl Latest {
    /// A snapshot taken in this turn of `state`.
    fn of(state: &ServerState) -> Self {
        Self {
            version: state.snapshot_version(),
            gate: state.workspace.gates.mark(),
        }
    }
}

impl Resume {
    /// Asks through `route` for a run of revision `started` that goes on
    /// as `reruns` allow.
    pub(super) fn new(route: SnapshotRoute, reruns: Reruns, started: SnapshotVersion) -> Self {
        Self {
            route,
            reruns,
            latest: Arc::new(Mutex::new(Latest {
                version: started,
                ..Latest::default()
            })),
        }
    }

    /// The revision of the last snapshot the run took.
    pub(super) fn latest(&self) -> SnapshotVersion {
        self.latest.lock().version
    }

    /// The script's write turn that cancelled the last snapshot the run
    /// took, if one did.
    pub(super) fn turn_cause(&self) -> Option<TurnCause> {
        self.latest.lock().gate.cause()
    }

    /// The run starts on a snapshot of `state`'s revision.
    pub(super) fn started_at(&self, state: &ServerState) {
        *self.latest.lock() = Latest::of(state);
    }

    /// What `answer` gives on the main loop at the ask's turn, blocking this
    /// analysis thread until then, or `None` once the server is shutting
    /// down.
    fn ask<A: Send + 'static>(
        &self,
        answer: impl FnOnce(&mut ServerState) -> A + Send + 'static,
    ) -> Option<A> {
        let (sender, receiver) = oneshot::channel();
        let wanted = SnapshotWanted::new(false, false, move |state| {
            // A run that stopped waiting takes no snapshot.
            if !sender.is_closed() {
                let _ = sender.send(answer(state));
            }
        });
        self.route.emit(wanted).ok()?;
        receiver.blocking_recv().ok()
    }
}

/// The snapshots a resuming run works on: the one the run started on, then
/// one of a newer revision each time the work asks, while the run's rerun
/// rules let it go on.
pub struct Snapshots {
    first: Option<VlieDatabase>,
    resume: Option<Resume>,
    cancel: Option<CancelHandle>,
}

impl Snapshots {
    /// The source of a run that started on `first` under `lease`.
    fn new(first: VlieDatabase, lease: &Lease) -> Self {
        Self {
            first: Some(first),
            resume: lease.resume.clone(),
            cancel: lease.cancel.clone(),
        }
    }

    /// The run's next snapshot: the one it started on, and after that one
    /// of the revision the main loop holds when it answers, or `None` when
    /// the changes since the last snapshot are ones the run doesn't go on
    /// after, the guard dropped the snapshot before this thread took it, a
    /// newer request superseded the run, or the server is shutting down.
    ///
    /// Call it holding no other snapshot of the run's: the write that
    /// cancelled the last one waits until every snapshot drops, and the main
    /// loop answers only after it.
    pub fn next_snapshot(&mut self) -> Option<VlieDatabase> {
        if self.cancel.as_ref().is_some_and(CancelHandle::is_cancelled) {
            self.first = None;
            return None;
        }
        if let Some(first) = self.first.take() {
            return Some(first);
        }
        let resume = self.resume.as_ref()?;
        let started = resume.latest();
        let reruns = resume.reruns;
        let latest = resume.latest.clone();
        let cancel = self.cancel.clone();
        let claim = resume.ask(move |state| {
            let (claim, granted) = grant(state, started, reruns, cancel.as_ref())?;
            *latest.lock() = granted;
            Some(claim)
        })??;
        claim.take()
    }

    /// Another snapshot of the revision of the last one, for work that
    /// dropped it to wait on a disk or a store, where it reaches no
    /// cancellation point and an edit would wait with it. `None` once
    /// anything changed since, even a change the run's rules go on after,
    /// because what the work read before then no longer holds. That ends the
    /// run as cancelled, and its rules decide whether it runs again. A
    /// semantic gate changed nothing, so the work goes on after one.
    ///
    /// Call it holding no other snapshot of the run's, as [`Self::next_snapshot`].
    pub fn again(&mut self) -> Option<VlieDatabase> {
        if self.cancel.as_ref().is_some_and(CancelHandle::is_cancelled) {
            return None;
        }
        let resume = self.resume.as_ref()?;
        let started = resume.latest();
        let latest = resume.latest.clone();
        let cancel = self.cancel.clone();
        let claim = resume.ask(move |state| {
            if !state.snapshot_version().has_inputs_of(started) {
                return None;
            }
            let claim = claim(state, cancel.as_ref())?;
            *latest.lock() = Latest::of(state);
            Some(claim)
        })??;
        claim.take()
    }

    /// The revision of the last snapshot, or `None` once anything changed
    /// since or the server is shutting down, for work whose last step waits
    /// on a disk or a store. It takes no snapshot, so work can ask while it
    /// keeps others from the store.
    pub fn current(&self) -> Option<SnapshotVersion> {
        if self.cancel.as_ref().is_some_and(CancelHandle::is_cancelled) {
            return None;
        }
        let resume = self.resume.as_ref()?;
        let started = resume.latest();
        resume
            .ask(move |state| state.snapshot_version().has_inputs_of(started))?
            .then_some(started)
    }

    /// Whether a write cancelled the revision of the last snapshot the run
    /// took, which tells a propagated panic the write caused from one a
    /// panicking query caused.
    fn revision_moved(&self) -> bool {
        if self.cancel.as_ref().is_some_and(CancelHandle::is_cancelled) {
            return true;
        }
        if let Some(first) = &self.first {
            return revision_cancelled(first);
        }
        let Some(resume) = &self.resume else {
            return false;
        };
        // Every write counts itself before it cancels the revision, and the
        // main loop answers after the write.
        let since = resume.latest();
        resume
            .ask(move |state| state.snapshot_version() != since)
            .unwrap_or(true)
    }
}

/// A snapshot of `state`'s current revision, claimed through the guard,
/// with what the run records of it, when `reruns` let a run whose last
/// snapshot was of revision `started` go on at it; `None` after storage
/// replacement or once a newer request superseded the run.
fn grant(
    state: &mut ServerState,
    started: SnapshotVersion,
    reruns: Reruns,
    cancel: Option<&CancelHandle>,
) -> Option<(Claim, Latest)> {
    let current = state.snapshot_version();
    if !current.same_storage(started) || !current.permits(started, reruns, StartKind::Rerun) {
        return None;
    }
    Some((claim(state, cancel)?, Latest::of(state)))
}

/// A snapshot of `state`'s current revision, claimed through the guard, or
/// `None` once a newer request superseded the run `cancel` cancels.
fn claim(state: &mut ServerState, cancel: Option<&CancelHandle>) -> Option<Claim> {
    if cancel.is_some_and(CancelHandle::is_cancelled) {
        return None;
    }
    let snapshot = state.snapshot();
    let claim = state.workspace.snapshots.hand_off(snapshot);
    if let Some(cancel) = cancel {
        cancel.track_claim(claim.slot());
    }
    Some(claim)
}

/// Work that takes the snapshots it needs from [`Snapshots`], answering
/// `None` when they gave out, which ends its run as cancelled.
pub struct Resuming<F>(pub F);

impl<T, F> Work for Resuming<F>
where
    T: Send + 'static,
    F: FnOnce(&mut Snapshots) -> Option<T> + Send + 'static,
{
    type Output = T;

    fn run(self, snapshot: VlieDatabase, lease: &Lease) -> Run<T> {
        let mut snapshots = Snapshots::new(snapshot, lease);
        // AssertUnwindSafe: the work is consumed by this call, and an unwind
        // drops every snapshot it took before the source is read again.
        let ran = catch_unwind(AssertUnwindSafe(|| (self.0)(&mut snapshots)));
        match ran {
            Ok(Some(value)) => Run::Done(value),
            Ok(None) => Run::Cancelled,
            Err(payload) => unwound(&*payload, || snapshots.revision_moved()),
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_core::FileId;

    use vlie_lsp_tests::scheduling::{holding, write_within};
    use super::*;
    use crate::guard::Update;
    use vlie_lsp_scheduling::snapshots::MAX_OUTSTANDING_SNAPSHOTS;

    /// The text of `file` on `db`.
    fn text(db: &VlieDatabase, file: FileId) -> String {
        db.lookup_file(file)
            .map(|source| source.content(db).to_string())
            .unwrap_or_default()
    }

    /// `state` with `file` holding `class A {}`, then `class B {}` after an
    /// edit, an internal change first when `internal`, and the version
    /// before the edit.
    fn edited(internal: bool) -> (ServerState, FileId, SnapshotVersion) {
        let file = FileId::new(0);
        let mut state = ServerState::for_test();
        state.workspace.db = holding(VlieDatabase::new(), file, "class A {}");
        let started = state.snapshot_version();
        if internal {
            state.internal_change();
        }
        state.before_db_mutation(Update::Document);
        let db = std::mem::replace(&mut state.workspace.db, VlieDatabase::new());
        state.workspace.db = write_within(db, file, "class B {}");
        (state, file, started)
    }

    /// REQ-9887: a run an edit cancelled, which goes on after edits, gets a
    /// snapshot of the edited text through the guard, and its latest
    /// revision moves to the one it got.
    #[test]
    fn a_granted_round_takes_the_edited_revision_through_the_guard() {
        let (mut state, file, started) = edited(false);
        let (claim, granted) =
            grant(&mut state, started, Reruns::ALWAYS, None).expect("the round was refused");
        assert_eq!(granted.version, state.snapshot_version());
        assert_ne!(granted.version, started);
        assert_eq!(state.workspace.db.outstanding_snapshots(), 1);
        let snapshot = claim.take().expect("nothing shed the snapshot");
        assert_eq!(text(&snapshot, file), "class B {}");
    }

    /// A run whose rules don't go on after the change that cancelled it
    /// takes no snapshot: a publish after an edit, which publishes again
    /// itself, and any run after a reload, which renumbered its files.
    #[test]
    fn a_refused_round_takes_no_snapshot() {
        let (mut state, _, started) = edited(false);
        assert!(grant(&mut state, started, Reruns::AFTER_INTERNAL, None).is_none());
        assert!(grant(&mut state, started, Reruns::NEVER, None).is_none());
        assert_eq!(state.workspace.db.outstanding_snapshots(), 0);

        let (mut state, _, started) = edited(true);
        assert!(grant(&mut state, started, Reruns::AFTER_INTERNAL, None).is_some());
        let (mut state, _, started) = edited(true);
        assert!(grant(&mut state, started, Reruns::AFTER_EDITS, None).is_none());

        let (mut state, _, started) = edited(false);
        state.workspace.rebuilds.reloaded();
        assert!(grant(&mut state, started, Reruns::TO_COMPLETION, None).is_none());
        assert_eq!(state.workspace.db.outstanding_snapshots(), 0);
    }

    /// Dropping a snapshot for I/O or another diagnostic round must not
    /// allow its handles to be read from a replacement storage.
    #[test]
    fn a_storage_rebuild_refuses_in_run_reads_but_allows_fresh_work() {
        let mut state = ServerState::for_test();
        let file = FileId::new(0);
        state.workspace.db = holding(VlieDatabase::new(), file, "class A {}");
        let started = state.snapshot_version();
        let snapshot = state.snapshot();
        assert_eq!(text(&snapshot, file), "class A {}");
        drop(snapshot);
        crate::idle::rebuild(&mut state);
        let current = state.snapshot_version();
        assert!(
            !current.has_inputs_of(started),
            "read_again must refuse the old storage"
        );
        assert!(grant(&mut state, started, Reruns::TO_COMPLETION, None).is_none());
        assert_eq!(state.workspace.db.outstanding_snapshots(), 0);
        assert!(current.permits(started, Reruns::AFTER_INTERNAL, StartKind::Rerun));
        assert!(current.permits(started, Reruns::TO_COMPLETION, StartKind::Rerun));
        assert_eq!(text(&state.workspace.db, file), "class A {}");
    }

    /// REQ-1355: a round a newer request superseded takes no snapshot, and
    /// superseding the run drops a snapshot handed to it but not yet taken.
    #[test]
    fn a_superseded_round_takes_no_snapshot() {
        let tracker = vlie_lsp_scheduling::superseding::Superseding::default();
        let uri = gen_lsp_types::Uri::from("file:///w/A.java");
        let first = tracker.begin(&uri);
        let (mut state, _, started) = edited(false);
        let (claim, _) = grant(&mut state, started, Reruns::ALWAYS, Some(&first.cancel))
            .expect("the round was refused");
        let _newer = tracker.begin(&uri);
        assert_eq!(state.workspace.db.outstanding_snapshots(), 0);
        assert!(claim.take().is_none());
        assert!(grant(&mut state, started, Reruns::ALWAYS, Some(&first.cancel)).is_none());
    }

    /// REQ-8796: a round's snapshot waits in a claim the guard sheds when a
    /// write finds more than 16 live snapshots, so the write never waits on
    /// a run that hasn't taken it yet.
    #[test]
    fn the_guard_sheds_a_round_no_thread_took() {
        let (mut state, file, started) = edited(false);
        let held: Vec<_> = (0..MAX_OUTSTANDING_SNAPSHOTS)
            .map(|_| state.snapshot())
            .collect();
        let (claim, _) =
            grant(&mut state, started, Reruns::ALWAYS, None).expect("the round was refused");
        assert_eq!(state.workspace.db.outstanding_snapshots(), 17);
        state.before_db_mutation(Update::Document);
        drop(held);
        let db = std::mem::replace(&mut state.workspace.db, VlieDatabase::new());
        state.workspace.db = write_within(db, file, "class C {}");
        assert!(claim.take().is_none());
    }

    /// A run that never asked for another snapshot tells a write's
    /// cancellation from a panic on the snapshot it started on, and a run
    /// with no way to ask ends its snapshots after the first.
    #[test]
    fn the_first_snapshot_answers_for_the_run_until_it_is_taken() {
        let file = FileId::new(0);
        let db = holding(VlieDatabase::new(), file, "class A {}");
        let lease = Lease::default();
        let mut snapshots = Snapshots::new(db, &lease);
        assert!(!snapshots.revision_moved());
        let first = snapshots.next_snapshot().expect("the first snapshot");
        assert_eq!(text(&first, file), "class A {}");
        drop(first);
        assert!(snapshots.next_snapshot().is_none());
        assert!(!snapshots.revision_moved());
    }
}
