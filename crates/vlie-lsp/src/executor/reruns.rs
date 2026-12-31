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
//! index is built, and prepares it again once it is (REQ-9865). A shutdown
//! flush also waits for membership discovery before preparing its work.

use std::future::Future;
use std::ops::ControlFlow;
use std::sync::{Arc, Weak};

use async_lsp::{ErrorCode, ResponseError};
use parking_lot::Mutex;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};

use super::resuming::Resume;
use super::{CancelHandle, Lease, Run, Started, Work, start_prepared};
use crate::bridge::Client;
use crate::router::Router;
use crate::server::ServerState;

/// What the main loop does with the server state when a run's turn comes.
type Hand = Box<dyn FnOnce(&mut ServerState) + Send>;
type HandSlot = Mutex<Option<Hand>>;

/// Releases the captured work of a turn whose caller stops waiting.
/// The event owns the strong reference so a closed connection also drops
/// the work and closes the caller's reply channel.
pub(crate) struct PendingTurn(Weak<HandSlot>);

impl Drop for PendingTurn {
    fn drop(&mut self) {
        if let Some(slot) = self.0.upgrade() {
            let hand = slot.lock().take();
            drop(hand);
        }
    }
}

/// A deferred start or retry sent to the main loop. Only an admitted run
/// clones a snapshot and hands it straight to the analysis thread.
pub(super) struct SnapshotWanted {
    /// Whether the run prepares its work from the file table, and so waits
    /// while the workspace index is built.
    pub(super) waits_for_index: bool,
    /// Whether the run also needs the latest membership discovery applied.
    waits_for_membership: bool,
    hand: Arc<HandSlot>,
    /// The workspace that originated this event, if known. An editor may
    /// attach to another actor before a deferred event reaches it.
    workspace: Option<Arc<()>>,
}

impl SnapshotWanted {
    pub(super) fn new(
        waits_for_index: bool,
        waits_for_membership: bool,
        hand: impl FnOnce(&mut ServerState) + Send + 'static,
    ) -> Self {
        Self {
            waits_for_index,
            waits_for_membership,
            hand: Arc::new(Mutex::new(Some(Box::new(hand)))),
            workspace: None,
        }
    }

    /// Keep a drop guard until the caller has received the turn's reply.
    fn pending(&self) -> PendingTurn {
        PendingTurn(Arc::downgrade(&self.hand))
    }

    fn is_pending(&self) -> bool {
        self.hand.lock().is_some()
    }

    fn waits(&self, state: &ServerState) -> bool {
        (self.waits_for_index && matches!(state.workspace.rebuilds.index, IndexState::Building))
            || (self.waits_for_membership && state.workspace.membership.discovery_pending())
    }

    fn run(self, state: &mut ServerState) {
        let hand = self.hand.lock().take();
        if let Some(hand) = hand {
            hand(state);
        }
    }
}

/// A turn parked in shared workspace state, but belonging to its origin
/// connection's router, position encoding and other session-local state.
struct Parked {
    owner: u64,
    client: Client,
    wanted: SnapshotWanted,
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

/// Workspace reloads, storage-only rebuilds, whether the index is ready,
/// building or unavailable, and the runs waiting for required scans.
#[derive(Default)]
pub(crate) struct Rebuilds {
    reloads: u64,
    storage_rebuilds: u64,
    index: IndexState,
    identity: Arc<()>,
    waiting: Vec<Parked>,
    purge_at: usize,
}

impl Rebuilds {
    /// Identity of the workspace actor, independent of database revisions.
    pub(crate) fn identity(&self) -> Arc<()> {
        self.identity.clone()
    }

    /// Keep a pending turn while its required scans run, occasionally
    /// purging canceled entries in amortized constant work per insertion.
    fn park(&mut self, parked: Parked) {
        if self.waiting.len() >= self.purge_at {
            self.waiting.retain(|entry| entry.wanted.is_pending());
            if self.waiting.len().saturating_mul(4) < self.waiting.capacity() {
                self.waiting.shrink_to_fit();
            }
            self.purge_at = self.waiting.len().saturating_mul(2).max(64);
        }
        self.waiting.push(parked);
    }

    /// Idle reclamation replaced the Salsa storage, keeping the file table.
    pub(crate) fn storage_rebuilt(&mut self) {
        self.storage_rebuilds += 1;
    }

    /// A reload replaced the file table, which gives every file a new id,
    /// and indexes the workspace again.
    pub(crate) fn reloaded(&mut self) {
        self.reloads += 1;
        self.index = IndexState::Building;
    }

    pub(crate) fn reloads(&self) -> u64 {
        self.reloads
    }

    /// An indexing of the workspace starts.
    pub(crate) fn indexing(&mut self) {
        self.index = IndexState::Building;
    }

    pub(crate) fn is_ready(&self) -> bool {
        matches!(self.index, IndexState::Ready)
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
    if matches!(state.workspace.rebuilds.index, IndexState::Failed { .. }) {
        return;
    }
    state.workspace.rebuilds.index = IndexState::Ready;
    resume_waiting(state);
}

/// Give waiting runs another turn after a workspace or membership scan.
pub(crate) fn resume_waiting(state: &mut ServerState) {
    let waiting = std::mem::take(&mut state.workspace.rebuilds.waiting);
    state.workspace.rebuilds.purge_at = 0;
    for parked in waiting {
        if !parked.wanted.is_pending() {
            continue;
        }
        if parked.wanted.waits(state) {
            state.workspace.rebuilds.park(parked);
        } else if parked.owner == state.connection_id {
            take_turn(state, parked.wanted);
        } else {
            // Execute through the original router, not the peer that
            // happened to install the index or finish discovery.
            let _ = parked.client.emit(parked.wanted);
        }
    }
}

/// The indexing in flight ended without producing a usable index (cancelled
/// or failed): fail each run that waited for it explicitly instead of
/// running against an empty file table.
pub(crate) fn indexing_failed(state: &mut ServerState, code: ErrorCode, message: String) {
    state.workspace.rebuilds.index = IndexState::Failed { code, message };
    resume_waiting(state);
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
pub(crate) struct SnapshotVersion {
    internal_changes: u64,
    reloads: u64,
    storage_rebuilds: u64,
    pub(crate) db_mutations: u64,
    /// The semantic gates before it, which changed no input.
    pub(crate) gates: u64,
}

impl SnapshotVersion {
    pub(crate) fn current(state: &ServerState) -> Self {
        Self {
            internal_changes: state.workspace.internal_changes,
            reloads: state.workspace.rebuilds.reloads,
            storage_rebuilds: state.workspace.rebuilds.storage_rebuilds,
            db_mutations: state.workspace.db_mutations,
            gates: state.workspace.gates.count(),
        }
    }

    /// Whether input handles from `other` still belong to this storage.
    pub(super) fn same_storage(self, other: Self) -> bool {
        self.reloads == other.reloads && self.storage_rebuilds == other.storage_rebuilds
    }

    /// Whether what was read at `self` still holds at `other`: only semantic
    /// gates, which leave every input as it was in the same storage, came
    /// between them.
    pub(crate) fn has_inputs_of(self, other: Self) -> bool {
        Self {
            gates: other.gates,
            ..self
        } == other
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
        } else if self.db_mutations == started.db_mutations
            && (self.gates != started.gates || self.storage_rebuilds != started.storage_rebuilds)
        {
            // These changes schedule no work again. A new run can prepare
            // its work from the current database, where FileIds still hold.
            reruns != Reruns::NEVER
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
/// document edits alone. After a semantic gate or storage-only rebuild,
/// which leave the input data unchanged, every run but a [`Reruns::NEVER`]
/// one can start again when no other changes intervened.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Reruns {
    /// Run again after document edits alone.
    edits: bool,
    /// Run again after an internal change, with or without edits.
    internal: bool,
    /// Run again after a reload, with work prepared again from the server
    /// state.
    reload: bool,
    /// Wait for membership discovery before taking a snapshot.
    membership: bool,
}

impl Reruns {
    /// Never run again.
    pub(crate) const NEVER: Reruns = Reruns {
        edits: false,
        internal: false,
        reload: false,
        membership: false,
    };

    /// Run again after document edits, as a request does (REQ-9922).
    pub(super) const AFTER_EDITS: Reruns = Reruns {
        edits: true,
        internal: false,
        reload: false,
        membership: false,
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
        membership: false,
    };

    /// Run again after any change but a reload, as a job whose work no edit
    /// does again does, such as a library refresh, which a reload's
    /// indexing starts again when it ends.
    pub(crate) const ALWAYS: Reruns = Reruns {
        edits: true,
        internal: true,
        reload: false,
        membership: false,
    };

    /// Run again after any change, a reload included, as a request the
    /// client can't send again does.
    pub(super) const TO_COMPLETION: Reruns = Reruns {
        edits: true,
        internal: true,
        reload: true,
        membership: false,
    };

    /// A shutdown flush waits for saved workspace membership to settle.
    pub(crate) const AFTER_MEMBERSHIP: Reruns = Reruns {
        membership: true,
        ..Self::TO_COMPLETION
    };
}

/// Routes a run's snapshot asks to its connection and original workspace.
/// Revision counters alone cannot distinguish two workspace actors.
#[derive(Clone)]
pub(super) struct SnapshotRoute {
    client: Client,
    workspace: Arc<()>,
}

impl SnapshotRoute {
    fn new(state: &ServerState) -> Self {
        Self {
            client: state.client.clone(),
            workspace: state.workspace.rebuilds.identity.clone(),
        }
    }

    pub(super) fn emit(&self, mut wanted: SnapshotWanted) -> async_lsp::Result<()> {
        wanted.workspace = Some(self.workspace.clone());
        self.client.emit(wanted)
    }
}

/// How a cancelled run gets a run on a newer revision.
struct Snapshots {
    route: SnapshotRoute,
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
        let _pending = wanted.pending();
        self.route.emit(wanted).ok()?;
        receiver.await.ok()
    }

    /// Wait without a snapshot or permit until the required scans settle.
    async fn ready(&self, membership: bool) -> Option<()> {
        let (sender, receiver) = oneshot::channel();
        let wanted = SnapshotWanted::new(true, membership, move |_| {
            let _ = sender.send(());
        });
        let _pending = wanted.pending();
        self.route.emit(wanted).ok()?;
        receiver.await.ok()
    }
}

/// The ask for a run's turn, which parks while a required scan is pending,
/// unless the run holds a background permit: that one gives the permit
/// back at its turn instead (`Rerun::Unindexed`).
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
    SnapshotWanted::new(
        reruns.reload && !lease.holds_permit(),
        reruns.membership && !lease.holds_permit(),
        move |state| {
            // A dropped request takes no snapshot and prepares no work.
            if !sender.is_closed() {
                let run = rerun_on_state(state, started, reruns, kind, &*prepare, lease);
                let _ = sender.send(run);
            }
        },
    )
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
    /// The run held a background permit while a required scan was pending,
    /// so it gave the permit back to wait without one.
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
        match &state.workspace.rebuilds.index {
            IndexState::Failed { code, message } => {
                return Rerun::Failed(ResponseError::new(*code, message.clone()));
            }
            // Only a run holding a permit gets here while the index is
            // built, since every other one parked until it was.
            IndexState::Building => return Rerun::Unindexed,
            IndexState::Ready => {}
        }
    }
    if reruns.membership && state.workspace.membership.discovery_pending() {
        return Rerun::Unindexed;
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

/// Releases a dropped request or job's queued snapshot and prevents its
/// worker from obtaining another one. Captured before the future is polled.
pub(super) struct CancelOnDrop(pub(super) Option<CancelHandle>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if let Some(cancel) = &self.0 {
            cancel.cancel_work();
        }
    }
}

/// Start the work `prepare` gives on a snapshot of `state`'s revision, or
/// defer it until the required scans settle and, for background work, a
/// permit of the `background` budget is free (REQ-1300), then await it and
/// each rerun.
///
/// The request and its worker share a permit across reruns. Cancellation
/// cannot free the slot before the worker exits. Waiting for required scans
/// gives it back so that other jobs can make progress.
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
    let cancel = Some(cancel.unwrap_or_else(CancelHandle::untracked));
    let cancelled = CancelOnDrop(cancel.clone());
    let prepare = Arc::new(prepare);
    let version = SnapshotVersion::current(state);
    let waits = (reruns.reload && matches!(state.workspace.rebuilds.index, IndexState::Building))
        || (reruns.membership && state.workspace.membership.discovery_pending());
    let permit = background.as_ref().and_then(|pool| {
        if waits {
            None
        } else {
            pool.clone().try_acquire_owned().ok().map(Arc::new)
        }
    });
    let route = SnapshotRoute::new(state);
    let resume = Resume::new(route.clone(), reruns, version);
    let first = if reruns.reload
        && let IndexState::Failed { code, message } = &state.workspace.rebuilds.index
    {
        let error = ResponseError::new(*code, message.clone());
        Some(Box::pin(std::future::ready(Run::Failed(error))) as Started<T>)
    } else if waits || (background.is_some() && permit.is_none()) {
        None
    } else {
        let lease = Lease::new(cancel.clone(), permit.clone()).resuming(resume.clone());
        Some(start_prepared(state, &*prepare, lease))
    };
    let snapshots = Snapshots { route };
    async move {
        let mut cancelled = cancelled;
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
                        snapshots.ready(reruns.membership).await?;
                    }
                    ended => return Some((ended, permit)),
                }
            }
        };
        let ended = with_reruns(first, version, reruns, permit, Some(resume), fresh).await;
        // Every run has exited; there is no queued or active work to cancel.
        cancelled.0 = None;
        match ended {
            // Any other run goes on after a gate, so a later change ended it.
            Err(Run::Cancelled) if reruns == Reruns::NEVER => {
                Err(resume.turn_cause().map_or(Run::Cancelled, Run::Gated))
            }
            ended => ended,
        }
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
/// required workspace or membership scans settle.
fn take_turn(state: &mut ServerState, mut wanted: SnapshotWanted) {
    if !wanted.is_pending()
        || wanted
            .workspace
            .as_ref()
            .is_some_and(|identity| !Arc::ptr_eq(identity, &state.workspace.rebuilds.identity))
    {
        return;
    }
    if wanted.waits(state) {
        wanted.workspace = Some(state.workspace.rebuilds.identity.clone());
        state.workspace.rebuilds.park(Parked {
            owner: state.connection_id,
            client: state.client.clone(),
            wanted,
        });
    } else {
        wanted.run(state);
    }
}

/// Queue finite work after the workspace's required scans have settled.
pub(crate) fn workspace_turn(
    client: &Client,
    work: impl FnOnce(&mut ServerState) + Send + 'static,
) -> async_lsp::Result<PendingTurn> {
    let wanted = SnapshotWanted::new(true, true, work);
    let pending = wanted.pending();
    client.emit(wanted)?;
    Ok(pending)
}

/// Register the loopback event that hands a rerun its fresh snapshot.
pub(crate) fn register(router: &mut Router<ServerState>) {
    router.event::<SnapshotWanted>(|state, wanted| {
        take_turn(state, wanted);
        ControlFlow::Continue(())
    });
}

#[cfg(test)]
mod tests;
