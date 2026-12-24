// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! When a cancelled run goes on, and on what (SPC-0260).
//!
//! A cancelled run asks the main loop for a snapshot of its current
//! revision through the loopback, and [`Reruns`] decides from the changes
//! the revision took since the run started whether the run goes on. The
//! main loop handles the ask after the write that cancelled the run, so a
//! rerun never adds to the snapshots that write waited on (REQ-8796). A run
//! that prepares its work from the file table waits while the workspace
//! index is built, and prepares it again once it is (REQ-9865).

use std::future::Future;
use std::ops::ControlFlow;
use std::sync::Arc;

use async_lsp::{ErrorCode, ResponseError};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};

use super::resuming::Resume;
use super::{CancelHandle, Lease, Run, Started, Work, start_prepared};
use crate::bridge::Client;
use crate::router::Router;
use crate::server::ServerState;

/// What the main loop does with the server state when a run's turn comes.
type Hand = Box<dyn FnOnce(&mut ServerState) + Send>;

/// A deferred start or retry sent to the main loop. Only an admitted run
/// clones a snapshot and hands it straight to the analysis thread.
pub(super) struct SnapshotWanted {
    /// Whether the run prepares its work from the file table, and so waits
    /// while the workspace index is built.
    pub(super) waits_for_index: bool,
    pub(super) hand: Hand,
}

/// Where the workspace index stands for runs that wait for it (`REQ-9865`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum IndexState {
    /// A usable workspace index is installed (or there are no workspace
    /// folders).
    #[default]
    Ready,
    /// Indexing is in flight; runs that prepare from the workspace file table
    /// wait.
    Building,
    /// The latest indexing did not produce a usable index.
    Failed { code: ErrorCode, message: String },
}

/// The rebuilds of the workspace index: how many reloads replaced the file
/// table, whether the index is ready, building or unavailable, and the runs
/// waiting for the index being built.
#[derive(Default)]
pub(crate) struct Rebuilds {
    reloads: u64,
    index: IndexState,
    waiting: Vec<Hand>,
}

impl Rebuilds {
    /// A reload replaced the file table, which gives every file a new id,
    /// and indexes the workspace again.
    pub(crate) fn reloaded(&mut self) {
        self.reloads += 1;
        self.index = IndexState::Building;
    }

    /// An indexing of the workspace starts.
    pub(crate) fn indexing(&mut self) {
        self.index = IndexState::Building;
    }

    #[cfg(test)]
    pub(crate) fn is_building(&self) -> bool {
        matches!(self.index, IndexState::Building)
    }
}

/// The indexing in flight installed a usable workspace index: each run that
/// waited for it takes its turn.
pub(crate) fn indexed(state: &mut ServerState) {
    // A cancelled scan can still load the platform for open documents.
    // Workspace requests must keep seeing the failure until a new scan starts.
    if matches!(state.rebuilds.index, IndexState::Failed { .. }) {
        return;
    }
    state.rebuilds.index = IndexState::Ready;
    for hand in std::mem::take(&mut state.rebuilds.waiting) {
        hand(state);
    }
}

/// The indexing in flight ended without producing a usable index (cancelled
/// or failed): fail each run that waited for it explicitly instead of
/// running against an empty file table.
pub(crate) fn indexing_failed(state: &mut ServerState, code: ErrorCode, message: String) {
    state.rebuilds.index = IndexState::Failed { code, message };
    for hand in std::mem::take(&mut state.rebuilds.waiting) {
        hand(state);
    }
}

/// Whether a [`SnapshotWanted`] loopback asks to start a deferred initial run
/// (e.g. after waiting for a `PriorityLayer` permit or workspace indexing) or
/// to rerun after an earlier run ended in `Run::Cancelled`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum StartKind {
    Initial,
    Rerun,
}

/// The changes a run's revision had taken, which say what cancelled it.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct SnapshotVersion {
    internal_changes: u64,
    pub(super) reloads: u64,
    db_mutations: u64,
}

impl SnapshotVersion {
    pub(super) fn current(state: &ServerState) -> Self {
        Self {
            internal_changes: state.internal_changes,
            reloads: state.rebuilds.reloads,
            db_mutations: state.db_mutations,
        }
    }

    /// Whether `reruns` lets a run of revision `started` go on at this one.
    pub(super) fn permits(self, started: Self, reruns: Reruns, kind: StartKind) -> bool {
        if self.reloads != started.reloads {
            reruns.reload
        } else if self.internal_changes != started.internal_changes {
            reruns.internal
        } else if kind == StartKind::Initial {
            // A pull waiting for its first snapshot has no revision to
            // cancel. An edit replaces only jobs that the edit reschedules.
            reruns != Reruns::AFTER_INTERNAL || self.db_mutations == started.db_mutations
        } else {
            reruns.edits
        }
    }
}

/// Which cancellations a run of some work is run again after, told apart
/// by the count of internal changes and of reloads: a cancellation that
/// moved the reload count came from a reload, which gives every file a new
/// id; one that moved only the internal count came from another internal
/// change, such as new usage counts; and one that moved neither came from
/// document edits alone.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Reruns {
    /// Run again after document edits alone.
    edits: bool,
    /// Run again after an internal change, with or without edits.
    internal: bool,
    /// Run again after a reload, with work prepared again from the server
    /// state, which only [`super::on_snapshot_to_completion`] does.
    reload: bool,
}

impl Reruns {
    /// Never run again.
    pub(crate) const NEVER: Reruns = Reruns {
        edits: false,
        internal: false,
        reload: false,
    };

    /// Run again after document edits, as a request does (REQ-9922).
    pub(super) const AFTER_EDITS: Reruns = Reruns {
        edits: true,
        internal: false,
        reload: false,
    };

    /// Run again after an internal change, as a job an edit makes stale
    /// does: the edit's own debounced publish, the pull that follows it or
    /// the collection its debounce or its save starts does the work again
    /// for the new text, but no internal change, such as new usage counts,
    /// starts any of them, so dropping the run would lose its work. A
    /// reload's indexing starts every such job again when it ends.
    pub(crate) const AFTER_INTERNAL: Reruns = Reruns {
        edits: false,
        internal: true,
        reload: false,
    };

    /// Run again after any change but a reload, as a job whose work no edit
    /// does again does, such as a library refresh, which a reload's
    /// indexing starts again when it ends.
    pub(crate) const ALWAYS: Reruns = Reruns {
        edits: true,
        internal: true,
        reload: false,
    };

    /// Run again after any change, a reload included, as a request the
    /// client can't send again does.
    pub(super) const TO_COMPLETION: Reruns = Reruns {
        edits: true,
        internal: true,
        reload: true,
    };
}

/// How a cancelled run gets a run on a newer revision.
#[derive(Clone)]
struct Snapshots {
    client: Client,
}

impl Snapshots {
    /// The run of the work `prepare` gives on the revision the main loop
    /// holds when the run's turn comes, which [`rerun_on_state`] starts or
    /// refuses, or `None` once the server is shutting down.
    async fn request_run<T, P, W>(
        &self,
        started: SnapshotVersion,
        reruns: Reruns,
        kind: StartKind,
        prepare: Arc<P>,
        lease: Lease,
    ) -> Option<Rerun<T>>
    where
        T: Send + 'static,
        P: Fn(&ServerState) -> W + Send + Sync + 'static,
        W: Work<Output = T>,
    {
        if lease.is_cancelled() {
            return Some(Rerun::Refused);
        }
        let (sender, receiver) = oneshot::channel();
        let wanted = wanted_run(sender, started, reruns, kind, prepare, lease);
        self.client.emit(wanted).ok()?;
        receiver.await.ok()
    }

    /// Wait, holding nothing, until the workspace index being built is
    /// installed or fails, or `None` once the server is shutting down.
    async fn indexed(&self) -> Option<()> {
        let (sender, receiver) = oneshot::channel();
        let wanted = SnapshotWanted {
            waits_for_index: true,
            hand: Box::new(move |_: &mut ServerState| {
                let _ = sender.send(());
            }),
        };
        self.client.emit(wanted).ok()?;
        receiver.await.ok()
    }
}

/// The ask for a run's turn, which parks until the workspace index is built
/// when the run waits for it, unless the run holds a background permit:
/// that one never parks, and gives the permit back at its turn instead
/// (`Rerun::Unindexed`), so no permit is held while the index is built.
fn wanted_run<T, P, W>(
    sender: oneshot::Sender<Rerun<T>>,
    started: SnapshotVersion,
    reruns: Reruns,
    kind: StartKind,
    prepare: Arc<P>,
    lease: Lease,
) -> SnapshotWanted
where
    T: Send + 'static,
    P: Fn(&ServerState) -> W + Send + Sync + 'static,
    W: Work<Output = T>,
{
    SnapshotWanted {
        waits_for_index: reruns.reload && !lease.holds_permit(),
        hand: Box::new(move |state| {
            // A dropped request takes no snapshot and prepares no work.
            if !sender.is_closed() {
                let run = rerun_on_state(state, started, reruns, kind, &*prepare, lease);
                let _ = sender.send(run);
            }
        }),
    }
}

/// What a cancelled or deferred run goes on with.
enum Rerun<T> {
    /// A run on the newer revision, with that revision's version.
    Started {
        run: Started<T>,
        version: SnapshotVersion,
    },
    /// The change that cancelled the run is one `reruns` doesn't run again
    /// after.
    Refused,
    /// Rebuilding the workspace index failed or was cancelled, so a run that
    /// depends on the full index fails explicitly.
    Failed(ResponseError),
    /// The run held a background permit while the workspace index is being
    /// built, so it gave the permit back to wait for the index without one.
    Unindexed,
}

/// Start the work `prepare` gives on `state`'s current revision when
/// `reruns` lets a run of revision `started` go on at it, and clone
/// nothing otherwise.
fn rerun_on_state<T, P, W>(
    state: &mut ServerState,
    started: SnapshotVersion,
    reruns: Reruns,
    kind: StartKind,
    prepare: &P,
    lease: Lease,
) -> Rerun<T>
where
    T: Send + 'static,
    P: Fn(&ServerState) -> W,
    W: Work<Output = T>,
{
    if lease.is_cancelled() {
        return Rerun::Refused;
    }
    if reruns.reload {
        match &state.rebuilds.index {
            IndexState::Failed { code, message } => {
                return Rerun::Failed(ResponseError::new(*code, message.clone()));
            }
            // Only a run holding a permit gets here while the index is
            // built, since every other one parked until it was.
            IndexState::Building => return Rerun::Unindexed,
            IndexState::Ready => {}
        }
    }
    let version = SnapshotVersion::current(state);
    if !version.permits(started, reruns, kind) {
        return Rerun::Refused;
    }
    Rerun::Started {
        run: start_prepared(state, prepare, lease),
        version,
    }
}

/// Start the work `prepare` gives on a snapshot of `state`'s revision, or
/// defer it until the workspace index is ready and, for background work, a
/// permit of the `background` budget is free (REQ-1300), then await it and
/// each rerun.
///
/// The request and its worker share a permit across reruns. Cancellation
/// cannot free the slot before the worker exits. Waiting for the workspace
/// index gives it back so that other jobs can make progress.
pub(super) fn runs<T, P, W>(
    state: &mut ServerState,
    prepare: P,
    reruns: Reruns,
    background: Option<Arc<Semaphore>>,
    cancel: Option<CancelHandle>,
) -> impl Future<Output = Result<T, Run<T>>> + Send + 'static + use<T, P, W>
where
    T: Send + 'static,
    P: Fn(&ServerState) -> W + Send + Sync + 'static,
    W: Work<Output = T>,
{
    let prepare = Arc::new(prepare);
    let version = SnapshotVersion::current(state);
    let waits = reruns.reload && matches!(state.rebuilds.index, IndexState::Building);
    let permit = background.as_ref().and_then(|pool| {
        if waits {
            None
        } else {
            pool.clone().try_acquire_owned().ok().map(Arc::new)
        }
    });
    let resume = Resume::new(state.client.clone(), reruns, version);
    let first = if reruns.reload
        && let IndexState::Failed { code, message } = &state.rebuilds.index
    {
        let error = ResponseError::new(*code, message.clone());
        Some(Box::pin(std::future::ready(Run::Failed(error))) as Started<T>)
    } else if waits || (background.is_some() && permit.is_none()) {
        None
    } else {
        let lease = Lease::new(cancel.clone(), permit.clone()).resuming(resume.clone());
        Some(start_prepared(state, &*prepare, lease))
    };
    let snapshots = Snapshots {
        client: state.client.clone(),
    };
    async move {
        let (snapshots, prepare, cancel, background) = (&snapshots, &prepare, &cancel, &background);
        let resume = &resume;
        let fresh = |version, kind, mut permit: Option<Arc<OwnedSemaphorePermit>>| async move {
            loop {
                if permit.is_none()
                    && let Some(pool) = background
                {
                    permit = Some(Arc::new(pool.clone().acquire_owned().await.ok()?));
                }
                let lease = Lease::new(cancel.clone(), permit.clone()).resuming(resume.clone());
                match snapshots
                    .request_run(version, reruns, kind, prepare.clone(), lease)
                    .await?
                {
                    Rerun::Unindexed => {
                        permit = None;
                        snapshots.indexed().await?;
                    }
                    ended => return Some((ended, permit)),
                }
            }
        };
        with_reruns(first, version, reruns, permit, Some(resume), fresh).await
    }
}

/// Await the first run and each allowed retry. Pass the permit back to
/// `fresh` so it can release it if the workspace index needs rebuilding.
/// A panic ends the request because the same revision would fail again.
/// A cancelled run of resuming work asks from the revision of the last
/// snapshot `resume` handed it.
async fn with_reruns<T, Fresh, Wait>(
    first: Option<Started<T>>,
    mut version: SnapshotVersion,
    reruns: Reruns,
    mut permit: Option<Arc<OwnedSemaphorePermit>>,
    resume: Option<&Resume>,
    fresh: Fresh,
) -> Result<T, Run<T>>
where
    Fresh: Fn(SnapshotVersion, StartKind, Option<Arc<OwnedSemaphorePermit>>) -> Wait,
    Wait: Future<Output = Option<(Rerun<T>, Option<Arc<OwnedSemaphorePermit>>)>>,
{
    let mut kind = StartKind::Initial;
    let mut next = first;
    loop {
        let run = match next.take() {
            Some(run) => run,
            None => match fresh(version, kind, permit).await {
                Some((
                    Rerun::Started {
                        run,
                        version: newer,
                    },
                    acquired,
                )) => {
                    permit = acquired;
                    version = newer;
                    run
                }
                Some((Rerun::Failed(error), _)) => return Err(Run::Failed(error)),
                Some((Rerun::Refused | Rerun::Unindexed, _)) | None => {
                    return Err(Run::Cancelled);
                }
            },
        };
        match run.await {
            Run::Done(value) => return Ok(value),
            Run::Cancelled if reruns != Reruns::NEVER => {
                kind = StartKind::Rerun;
                if let Some(resume) = resume {
                    version = resume.latest();
                }
            }
            ended => return Err(ended),
        }
    }
}

/// Give the run that asked for `wanted` its turn now, or park it until the
/// workspace index is built when it waits for that.
fn take_turn(state: &mut ServerState, wanted: SnapshotWanted) {
    if wanted.waits_for_index && matches!(state.rebuilds.index, IndexState::Building) {
        state.rebuilds.waiting.push(wanted.hand);
    } else {
        (wanted.hand)(state);
    }
}

/// Register the loopback event that hands a rerun its fresh snapshot.
pub fn register(router: &mut Router<ServerState>) {
    router.event::<SnapshotWanted>(|state, wanted| {
        take_turn(state, wanted);
        ControlFlow::Continue(())
    });
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    use parking_lot::Mutex;
    use salsa::Database;
    use vlie_common::FileId;
    use vlie_salsa::VlieDatabase;

    use super::super::tests::{holding, occupied, write_within};
    use super::super::{Lease, reused, start, start_on};
    use super::*;
    use crate::guard::{MAX_OUTSTANDING_SNAPSHOTS, SnapshotGuard, Update};

    /// REQ-9922: an edit that lands while a request runs cancels the run,
    /// and the request answers from a rerun on the edited text, never as
    /// cancelled.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_edit_during_a_request_gets_an_answer_on_the_new_text() {
        let (answered, runs) = change_during_a_run(Reruns::AFTER_EDITS, 0, 0).await;
        assert!(matches!(answered, Ok(ref text) if text == "class B {}"));
        assert_eq!(runs, 2);
    }

    /// REQ-9817: an internal change, such as a project reload, that lands
    /// while a request runs answers it as cancelled, with no rerun.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_internal_change_during_a_request_cancels_it() {
        let (answered, runs) = change_during_a_run(Reruns::AFTER_EDITS, 1, 0).await;
        assert!(matches!(answered, Err(Run::Cancelled)));
        assert_eq!(runs, 1);
    }

    /// REQ-9923: a job an internal change cancels, such as a publish the
    /// new usage counts cancel after a save, runs again on the newer
    /// revision and delivers, because nothing else does its work again.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_job_an_internal_change_cancels_still_delivers() {
        let (answered, runs) = change_during_a_run(Reruns::AFTER_INTERNAL, 1, 0).await;
        assert!(matches!(answered, Ok(ref text) if text == "class B {}"));
        assert_eq!(runs, 2);
    }

    /// A job an edit cancels is dropped when the edit starts its own, and
    /// runs again when no edit does its work.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_job_an_edit_cancels_reruns_only_when_no_edit_redoes_it() {
        let (dropped, runs) = change_during_a_run(Reruns::AFTER_INTERNAL, 0, 0).await;
        assert!(matches!(dropped, Err(Run::Cancelled)));
        assert_eq!(runs, 1);
        let (answered, runs) = change_during_a_run(Reruns::ALWAYS, 0, 0).await;
        assert!(matches!(answered, Ok(ref text) if text == "class B {}"));
        assert_eq!(runs, 2);
    }

    /// REQ-9865: a reload gives every file a new id, so a job prepared
    /// before it never runs again, its indexing starting its own, while a
    /// request the client can't send again runs on after it.
    #[tokio::test(flavor = "multi_thread")]
    async fn after_a_reload_only_a_request_to_completion_runs_again() {
        for reruns in [Reruns::AFTER_INTERNAL, Reruns::ALWAYS] {
            let (dropped, runs) = change_during_a_run(reruns, 1, 1).await;
            assert!(matches!(dropped, Err(Run::Cancelled)), "{reruns:?}");
            assert_eq!(runs, 1);
        }
        let (answered, runs) = change_during_a_run(Reruns::TO_COMPLETION, 1, 1).await;
        assert!(matches!(answered, Ok(ref text) if text == "class B {}"));
        assert_eq!(runs, 2);
    }

    /// REQ-8309: a request that meets a propagated panic ends with it at
    /// once, rerunning nothing, because a rerun on the same revision meets
    /// it again.
    #[tokio::test]
    async fn a_propagated_panic_ends_the_request_without_a_rerun() {
        let reruns = AtomicUsize::new(0);
        let propagated: Started<u8> = Box::pin(async { Run::Propagated });
        let ended = with_reruns(
            Some(propagated),
            SnapshotVersion::default(),
            Reruns::AFTER_EDITS,
            None,
            None,
            |_, _, _| {
                reruns.fetch_add(1, Ordering::SeqCst);
                async { None }
            },
        )
        .await;
        assert!(matches!(ended, Err(Run::Propagated)));
        assert_eq!(reruns.load(Ordering::SeqCst), 0);
    }

    /// REQ-1299: a request the client cancelled while its rerun waited for
    /// the main loop takes no snapshot and prepares no work at its turn.
    #[test]
    fn a_cancelled_request_takes_no_snapshot_at_its_turn() {
        let mut state = ServerState::for_test();
        let prepared = Arc::new(AtomicUsize::new(0));
        let counted = prepared.clone();
        let prepare = move |_: &ServerState| {
            counted.fetch_add(1, Ordering::SeqCst);
            |_: &VlieDatabase| ()
        };
        let (sender, receiver) = oneshot::channel::<Rerun<()>>();
        drop(receiver);
        let started = SnapshotVersion::current(&state);
        let wanted = wanted_run(
            sender,
            started,
            Reruns::AFTER_EDITS,
            StartKind::Rerun,
            Arc::new(prepare),
            Lease::default(),
        );
        take_turn(&mut state, wanted);
        assert_eq!(prepared.load(Ordering::SeqCst), 0);
        assert_eq!(state.db.outstanding_snapshots(), 0);
    }

    /// REQ-9865: a run to completion that asks while the workspace is
    /// indexed waits with no snapshot, and prepares its work from the
    /// server state once the indexing ends.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_run_to_completion_waits_for_the_index_and_prepares_then() {
        let mut state = ServerState::for_test();
        state.rebuilds.reloaded();
        let prepared = Arc::new(Mutex::new(Vec::new()));
        let seen = prepared.clone();
        let prepare = move |state: &ServerState| {
            seen.lock().push(state.rebuilds.is_building());
            |_: &VlieDatabase| 7
        };
        let (sender, receiver) = oneshot::channel();
        let started = SnapshotVersion::default();
        let wanted = wanted_run(
            sender,
            started,
            Reruns::TO_COMPLETION,
            StartKind::Initial,
            Arc::new(prepare),
            Lease::default(),
        );
        take_turn(&mut state, wanted);
        assert!(prepared.lock().is_empty(), "it waits for the index");
        assert_eq!(state.db.outstanding_snapshots(), 0);

        indexed(&mut state);
        assert_eq!(*prepared.lock(), [false]);
        let Ok(Rerun::Started { run, .. }) = receiver.await else {
            panic!("the run was refused after the index was built");
        };
        assert!(matches!(run.await, Run::Done(7)));
    }

    /// REQ-1300, REQ-9865: a run whose turn comes with a background permit
    /// while the index is built gives the permit back, unstarted, so
    /// indexing and other background work never wait on a run that itself
    /// waits for the index.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_run_gives_its_permit_back_while_the_index_is_built() {
        let mut state = ServerState::for_test();
        state.rebuilds.reloaded();
        let pool = Arc::new(Semaphore::new(1));
        let permit = Some(Arc::new(pool.clone().try_acquire_owned().unwrap()));
        let (sender, receiver) = oneshot::channel::<Rerun<u8>>();
        let prepare = Arc::new(|_: &ServerState| |_: &VlieDatabase| 7);
        let lease = Lease::new(None, permit);
        let started = SnapshotVersion::default();
        let wanted = wanted_run(
            sender,
            started,
            Reruns::TO_COMPLETION,
            StartKind::Initial,
            prepare,
            lease,
        );
        assert!(
            !wanted.waits_for_index,
            "a run holding a permit never parks"
        );
        take_turn(&mut state, wanted);
        assert!(matches!(receiver.await, Ok(Rerun::Unindexed)));
        assert_eq!(pool.available_permits(), 1, "the permit is back");
        assert_eq!(state.db.outstanding_snapshots(), 0);
    }

    /// REQ-8796, REQ-9830: a publish still queued when the usage counts'
    /// write finds more than 16 snapshots loses its snapshot, and runs again
    /// on the counts' revision once the write is in, with no other edit.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_publish_the_guard_sheds_runs_again_after_the_write() {
        let (runtime, release) = occupied();
        let file = FileId::new(0);
        let mut state = ServerState::for_test();
        state.db = holding(VlieDatabase::new(), file, "class A {}");
        let prepare =
            reused(move |db: &VlieDatabase| db.lookup_file(file).unwrap().content(db).to_string());
        let started = SnapshotVersion::current(&state);
        let held: Vec<_> = (0..MAX_OUTSTANDING_SNAPSHOTS)
            .map(|_| state.snapshot())
            .collect();
        let work = prepare(&state);
        let snapshot = state.snapshot();
        let queued = start_on(
            &runtime,
            snapshot,
            work,
            &mut state.snapshots,
            Lease::default(),
        );

        // The usage counts land: an internal change, written past the limit.
        state.internal_change();
        state.before_db_mutation(Update::UsageCounts);
        drop(held);
        let db = std::mem::replace(&mut state.db, VlieDatabase::new());
        state.db = write_within(db, file, "class B {}");
        let _ = release.send(());
        assert!(matches!(queued.await, Run::Cancelled));

        let Rerun::Started { run, .. } = rerun_on_state(
            &mut state,
            started,
            Reruns::AFTER_INTERNAL,
            StartKind::Rerun,
            &prepare,
            Lease::default(),
        ) else {
            panic!("the shed publish was refused");
        };
        assert!(matches!(run.await, Run::Done(ref text) if text == "class B {}"));
        runtime.shutdown_background();
    }

    /// Run work that reruns as `reruns` allows and whose first run waits
    /// for a change to `class B {}`, which the main loop reports with
    /// `internal_changes` internal changes and `reloads` reloads; returns
    /// the work's outcome and how many runs it took.
    async fn change_during_a_run(
        reruns: Reruns,
        internal_changes: u64,
        reloads: u64,
    ) -> (Result<String, Run<String>>, usize) {
        let file = FileId::new(0);
        let db = holding(VlieDatabase::new(), file, "class A {}");
        let runs = Arc::new(AtomicUsize::new(0));
        let (started, wait_started) = mpsc::channel();
        let started = Mutex::new(started);
        let counted = runs.clone();
        let work = Arc::new(move |db: &VlieDatabase| {
            if counted.fetch_add(1, Ordering::SeqCst) == 0 {
                let _ = started.lock().send(());
                // Spin until the edit cancels this snapshot.
                loop {
                    db.unwind_if_revision_cancelled();
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            db.lookup_file(file).unwrap().content(db).to_string()
        });
        let run_of = {
            let work = work.clone();
            move || {
                let work = work.clone();
                move |db: &VlieDatabase| work(db)
            }
        };
        let newer: Arc<Mutex<Option<(VlieDatabase, SnapshotVersion)>>> = Arc::default();
        let handed = newer.clone();
        let rerun_of = run_of.clone();
        let guard = Arc::new(Mutex::new(SnapshotGuard::default()));
        let rerun_guard = guard.clone();
        // As the main loop does, start the rerun once the edit is in.
        let fresh = move |started, kind, permit| {
            let handed = handed.clone();
            let work = rerun_of();
            let guard = rerun_guard.clone();
            async move {
                loop {
                    let taken = handed.lock().take();
                    if let Some((snapshot, version)) = taken {
                        if !version.permits(started, reruns, kind) {
                            return Some((Rerun::Refused, permit));
                        }
                        let mut guard = guard.lock();
                        return Some((
                            Rerun::Started {
                                run: start(snapshot, work, &mut guard, Lease::default()),
                                version,
                            },
                            permit,
                        ));
                    }
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            }
        };
        let first = {
            let mut guard = guard.lock();
            start(db.clone(), run_of(), &mut guard, Lease::default())
        };
        let request = tokio::spawn(with_reruns(
            Some(first),
            SnapshotVersion::default(),
            reruns,
            None,
            None,
            fresh,
        ));
        tokio::task::spawn_blocking(move || {
            wait_started.recv().unwrap();
            // The edit waits for the running snapshot to unwind and drop.
            let db = write_within(db, file, "class B {}");
            let version = SnapshotVersion {
                internal_changes,
                reloads,
                db_mutations: 0,
            };
            *newer.lock() = Some((db.clone(), version));
            db
        })
        .await
        .unwrap();
        let answered = request.await.unwrap();
        (answered, runs.load(Ordering::SeqCst))
    }
}
