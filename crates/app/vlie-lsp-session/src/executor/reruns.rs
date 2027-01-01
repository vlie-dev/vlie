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
use std::sync::Arc;

use async_lsp::{ErrorCode, ResponseError};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};

use vlie_lsp_execution::{Lease, Resume, Work};
use super::{CancelHandle, Run, Started, start_prepared};
use crate::bridge::Client;
use crate::router::Router;
use crate::server::ServerState;
use vlie_lsp_scheduling::revisions::{Reruns, SnapshotVersion, StartKind};
use vlie_lsp_scheduling::retry::{Rerun, with_reruns};

use vlie_lsp_execution::deferred::{IndexState, Parked};
use vlie_lsp_execution::deferred;

/// The concrete session's deferred work.
pub type SnapshotWanted = deferred::SnapshotWanted<ServerState>;
pub type PendingTurn = deferred::PendingTurn<ServerState>;

/// Give this run its turn now, or park it until its required scans settle.
pub fn deliver_snapshot(state: &mut ServerState, wanted: SnapshotWanted) {
    let identity = state.workspace.rebuilds.identity();
    if !wanted.current(&identity) {
        return;
    }
    if wanted.waits(state.workspace.rebuilds.index(), state.workspace.membership.discovery_pending()) {
        state.workspace.rebuilds.park(Parked {
            owner: state.connection_id,
            client: state.client.clone(),
            wanted: wanted.bind(identity),
        });
    } else {
        wanted.run(state);
    }
}

/// The indexing in flight installed a usable workspace index: each run that
/// waited for it takes its turn.
pub fn indexed(state: &mut ServerState) {
    // A cancelled scan can still load the platform for open documents.
    // Workspace requests must keep seeing the failure until a new scan starts.
    if state.workspace.rebuilds.indexed() {
        resume_waiting(state);
    }
}

/// Give waiting runs another turn after a workspace or membership scan.
pub fn resume_waiting(state: &mut ServerState) {
    let waiting = state.workspace.rebuilds.take_waiting();
    for parked in waiting {
        if !parked.wanted.is_pending() {
            continue;
        }
        if parked.wanted.waits(state.workspace.rebuilds.index(), state.workspace.membership.discovery_pending()) {
            state.workspace.rebuilds.park(parked);
        } else if parked.owner == state.connection_id {
            deliver_snapshot(state, parked.wanted);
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
    state.workspace.rebuilds.indexing_failed(code, message);
    resume_waiting(state);
}

impl ServerState {
    /// Borrow the inputs a resuming worker may claim at its writer turn.
    pub fn snapshot_access(&mut self) -> vlie_lsp_execution::SnapshotAccess<'_> {
        let version = self.snapshot_version();
        let gate = self.workspace.gates.mark();
        vlie_lsp_execution::SnapshotAccess {
            db: &self.workspace.db,
            guard: &mut self.workspace.snapshots,
            version,
            gate,
        }
    }

    /// Capture the current workspace revision for the scheduling policy.
    pub fn snapshot_version(&self) -> SnapshotVersion {
        self.workspace.rebuilds.version(self.workspace.internal_changes, self.workspace.db_mutations, self.workspace.gates.count())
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
            workspace: state.workspace.rebuilds.identity(),
        }
    }

    /// Bind a deferred turn to the workspace that originated it.
    pub fn bind(&self, wanted: SnapshotWanted) -> SnapshotWanted {
        wanted.bind(self.workspace.clone())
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
        match state.workspace.rebuilds.index() {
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
        && state.workspace.rebuilds.is_building())
        || (reruns.waits_for_membership() && state.workspace.membership.discovery_pending());
    let permit = background.as_ref().and_then(|pool| {
        if waits {
            None
        } else {
            pool.clone().try_acquire_owned().ok().map(Arc::new)
        }
    });
    let route = SnapshotRoute::new(state);
    let resume = Resume::new(state.client.clone(), state.workspace.rebuilds.identity(), reruns, version);
    let first = if reruns.waits_for_index()
        && let IndexState::Failed { code, message } = state.workspace.rebuilds.index()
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
        deliver_snapshot(state, wanted);
        ControlFlow::Continue(())
    });
}
