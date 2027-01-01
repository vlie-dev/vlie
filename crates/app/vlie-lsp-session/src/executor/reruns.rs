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
use vlie_lsp_scheduling::revisions::{Reruns, SnapshotVersion, StartKind};
use vlie_lsp_scheduling::retry::{Rerun, with_reruns};

/// What the main loop does with the server state when a run's turn comes.
type Hand = Box<dyn FnOnce(&mut ServerState) + Send>;
type HandSlot = Mutex<Option<Hand>>;

/// Releases the captured work of a turn whose caller stops waiting.
/// The event owns the strong reference so a closed connection also drops
/// the work and closes the caller's reply channel.
pub struct PendingTurn(Weak<HandSlot>);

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
pub struct SnapshotWanted {
    /// Whether the run prepares its work from the file table, and so waits
    /// while the workspace index is built.
    waits_for_index: bool,
    /// Whether the run also needs the latest membership discovery applied.
    waits_for_membership: bool,
    hand: Arc<HandSlot>,
    /// The workspace that originated this event, if known. An editor may
    /// attach to another actor before a deferred event reaches it.
    workspace: Option<Arc<()>>,
}

impl SnapshotWanted {
    /// Create a deferred turn with explicit scan prerequisites.
    pub fn new(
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
    pub fn pending(&self) -> PendingTurn {
        PendingTurn(Arc::downgrade(&self.hand))
    }

    fn is_pending(&self) -> bool {
        self.hand.lock().is_some()
    }

    /// Whether this turn requires the current workspace index to be ready.
    pub fn waits_for_index(&self) -> bool {
        self.waits_for_index
    }

    fn waits(&self, state: &ServerState) -> bool {
        (self.waits_for_index() && matches!(state.workspace.rebuilds.index, IndexState::Building))
            || (self.waits_for_membership && state.workspace.membership.discovery_pending())
    }

    fn run(self, state: &mut ServerState) {
        let hand = self.hand.lock().take();
        if let Some(hand) = hand {
            hand(state);
        }
    }

    /// Give this run its turn now, or park it until required workspace or
    /// membership scans settle.
    pub fn deliver(mut self, state: &mut ServerState) {
        if !self.is_pending()
            || self
                .workspace
                .as_ref()
                .is_some_and(|identity| !Arc::ptr_eq(identity, &state.workspace.rebuilds.identity))
        {
            return;
        }
        if self.waits(state) {
            self.workspace = Some(state.workspace.rebuilds.identity.clone());
            state.workspace.rebuilds.park(Parked {
                owner: state.connection_id,
                client: state.client.clone(),
                wanted: self,
            });
        } else {
            self.run(state);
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
pub struct Rebuilds {
    reloads: u64,
    storage_rebuilds: u64,
    index: IndexState,
    identity: Arc<()>,
    waiting: Vec<Parked>,
    purge_at: usize,
}

impl Rebuilds {
    /// Identity of the workspace actor, independent of database revisions.
    pub fn identity(&self) -> Arc<()> {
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

    /// Number of parked turns and those whose callers still wait.
    #[cfg(feature = "test-utils")]
    pub fn parked_counts(&self) -> (usize, usize) {
        (
            self.waiting.len(),
            self.waiting.iter().filter(|entry| entry.wanted.is_pending()).count(),
        )
    }

    /// Idle reclamation replaced the Salsa storage, keeping the file table.
    pub fn storage_rebuilt(&mut self) {
        self.storage_rebuilds += 1;
    }

    /// A reload replaced the file table, which gives every file a new id,
    /// and indexes the workspace again.
    pub fn reloaded(&mut self) {
        self.reloads += 1;
        self.index = IndexState::Building;
    }

    pub fn reloads(&self) -> u64 {
        self.reloads
    }

    /// An indexing of the workspace starts.
    pub fn indexing(&mut self) {
        self.index = IndexState::Building;
    }

    pub fn is_ready(&self) -> bool {
        matches!(self.index, IndexState::Ready)
    }

    #[cfg(any(test, feature = "test-utils"))]
    pub fn is_building(&self) -> bool {
        matches!(self.index, IndexState::Building)
    }
}

/// The indexing in flight installed a usable workspace index: each run that
/// waited for it takes its turn.
pub fn indexed(state: &mut ServerState) {
    // A cancelled scan can still load the platform for open documents.
    // Workspace requests must keep seeing the failure until a new scan starts.
    if matches!(state.workspace.rebuilds.index, IndexState::Failed { .. }) {
        return;
    }
    state.workspace.rebuilds.index = IndexState::Ready;
    resume_waiting(state);
}

/// Give waiting runs another turn after a workspace or membership scan.
pub fn resume_waiting(state: &mut ServerState) {
    let waiting = std::mem::take(&mut state.workspace.rebuilds.waiting);
    state.workspace.rebuilds.purge_at = 0;
    for parked in waiting {
        if !parked.wanted.is_pending() {
            continue;
        }
        if parked.wanted.waits(state) {
            state.workspace.rebuilds.park(parked);
        } else if parked.owner == state.connection_id {
            parked.wanted.deliver(state);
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
pub fn indexing_failed(state: &mut ServerState, code: ErrorCode, message: String) {
    state.workspace.rebuilds.index = IndexState::Failed { code, message };
    resume_waiting(state);
}

impl ServerState {
    /// Capture the current workspace revision for the scheduling policy.
    pub fn snapshot_version(&self) -> SnapshotVersion {
        SnapshotVersion::new(
            self.workspace.internal_changes,
            self.workspace.rebuilds.reloads,
            self.workspace.rebuilds.storage_rebuilds,
            self.workspace.db_mutations,
            self.workspace.gates.count(),
        )
    }
}

/// Routes a run's snapshot asks to its connection and original workspace.
/// Revision counters alone cannot distinguish two workspace actors.
#[derive(Clone)]
pub struct SnapshotRoute {
    client: Client,
    workspace: Arc<()>,
}

impl SnapshotRoute {
    /// Capture the connection and workspace identity of a deferred run.
    pub fn new(state: &ServerState) -> Self {
        Self {
            client: state.client.clone(),
            workspace: state.workspace.rebuilds.identity.clone(),
        }
    }

    /// Bind a deferred turn to the workspace that originated it.
    pub fn bind(&self, mut wanted: SnapshotWanted) -> SnapshotWanted {
        wanted.workspace = Some(self.workspace.clone());
        wanted
    }

    /// Queue the turn on the connection that owns its request context.
    ///
    /// # Errors
    /// Returns an error when that connection has stopped.
    pub fn emit(&self, wanted: SnapshotWanted) -> async_lsp::Result<()> {
        self.client.emit(self.bind(wanted))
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
pub fn wanted_run<T, P, W>(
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
        reruns.waits_for_index() && !lease.holds_permit(),
        reruns.waits_for_membership() && !lease.holds_permit(),
        move |state| {
            // A dropped request takes no snapshot and prepares no work.
            if !sender.is_closed() {
                let run = rerun_on_state(state, started, reruns, kind, &*prepare, lease);
                let _ = sender.send(run);
            }
        },
    )
}

/// Start the work `prepare` gives on `state`'s current revision when
/// `reruns` lets a run of revision `started` go on at it, and clone
/// nothing otherwise.
pub fn rerun_on_state<T, P, W>(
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
    if reruns.waits_for_index() {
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
    if reruns.waits_for_membership() && state.workspace.membership.discovery_pending() {
        return Rerun::Unindexed;
    }
    let version = state.snapshot_version();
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
pub fn runs<T, P, W>(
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
    let version = state.snapshot_version();
    let waits = (reruns.waits_for_index()
        && matches!(state.workspace.rebuilds.index, IndexState::Building))
        || (reruns.waits_for_membership() && state.workspace.membership.discovery_pending());
    let permit = background.as_ref().and_then(|pool| {
        if waits {
            None
        } else {
            pool.clone().try_acquire_owned().ok().map(Arc::new)
        }
    });
    let route = SnapshotRoute::new(state);
    let resume = Resume::new(route.clone(), reruns, version);
    let first = if reruns.waits_for_index()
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
                        snapshots.ready(reruns.waits_for_membership()).await?;
                    }
                    ended => return Some((ended, permit)),
                }
            }
        };
        let ended = with_reruns(first, version, reruns, permit, || Some(resume.latest()), fresh).await;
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

/// Queue finite work after the workspace's required scans have settled.
pub fn workspace_turn(
    client: &Client,
    work: impl FnOnce(&mut ServerState) + Send + 'static,
) -> async_lsp::Result<PendingTurn> {
    let wanted = SnapshotWanted::new(true, true, work);
    let pending = wanted.pending();
    client.emit(wanted)?;
    Ok(pending)
}

/// Register the loopback event that hands a rerun its fresh snapshot.
pub fn register(router: &mut Router<ServerState>) {
    router.event::<SnapshotWanted>(|state, wanted| {
        wanted.deliver(state);
        ControlFlow::Continue(())
    });
}

#[cfg(test)]
mod tests;
