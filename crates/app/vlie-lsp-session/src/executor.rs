// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The request executor (ADR-0457, SPC-0260).
//!
//! Database-reading requests run through `on_snapshot` or `on_document`.
//! The work is a `Fn` over a database snapshot and runs on a blocking
//! thread, so the main loop keeps taking notifications (REQ-1305).
//! A change that arrives while database-reading work runs cancels its
//! snapshot, and the executor decides from the method and the change
//! what the request answers:
//!
//! - A request the protocol lets a server cancel, a diagnostic pull or a
//!   semantic tokens request from a client with `serverCancelSupport`,
//!   answers `ServerCancelled`, and the client asks again (REQ-9816).
//! - Any other request a document edit cancelled runs again on a snapshot
//!   of the new revision until it answers, so it answers about the text the
//!   user has now and never with an error (REQ-9818, REQ-9922).
//! - One an internal change cancelled, such as a project reload, answers
//!   `ContentModified` (REQ-9817).
//!
//! Disk-only work uses `on_disk`, with owned inputs and no snapshot.
//!
//! A semantic gate cancels snapshots and then leaves every input as it was,
//! so every request but one the client asks again runs again after it, and
//! that one's error names the gate.
//!
//! A run whose queued snapshot the snapshot guard dropped goes on as one
//! the write cancelled (REQ-8796). A reload renumbers every file, so no
//! run goes on with work prepared before it, except an irreversible edit
//! request, which prepares its work again from the rebuilt workspace once
//! it is indexed (REQ-9865). `reruns` holds these rules, and `jobs`
//! runs background work by them.
//!
//! Resuming work goes on inside its run instead: it takes the newer
//! snapshots a change makes it need from `vlie_lsp_execution::Snapshots`, which the
//! main loop grants under the same rules, so a diagnostics batch keeps the
//! units an edit left alone as memo hits rather than starting again
//! (REQ-9887).
//!
//! A run that meets a panic Salsa propagated while no write waits on its
//! revision answers `InternalError` naming the propagation, whatever the
//! method: a cycle head that panicked earlier in the revision fails every
//! run on it, so a rerun, or a cancellation the client retries, would fail
//! the same way until the next edit (REQ-8309).
//!
//! Client cancellation drops the request future and stops reruns. A newer
//! completion for the same document or closing it also stops the earlier
//! completion (REQ-1355). The request type determines the cancellation code.

pub mod jobs;
pub mod requests;
mod reruns;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use vlie_salsa::VlieDatabase;

pub use self::jobs::{
    on_disk, on_each_job, on_job, on_job_if, spawn_disk_job, spawn_external_job, spawn_job,
    spawn_prepared, spawn_resuming_job,
};
#[cfg(feature = "test-utils")]
pub use self::requests::request_snapshot;
pub use self::requests::{
    available, on_document, on_document_superseding, on_document_to_completion, on_snapshot,
    on_snapshot_prepared, on_snapshot_resuming, on_snapshot_to_completion, run_on_snapshot,
};
/// Register the executor's deferred snapshot and disk delivery turns.
pub fn register(router: &mut crate::router::Router<ServerState>) {
    reruns::register(router);
    jobs::register(router);
    router.event::<vlie_lsp_execution::SnapshotRequest>(|state, request| {
        let identity = state.workspace.rebuilds.identity();
        request.deliver(&identity, state.snapshot_access());
        std::ops::ControlFlow::Continue(())
    });
}
pub use self::reruns::{
    PendingTurn, SnapshotRoute, SnapshotWanted, deliver_snapshot, indexed, indexing_failed,
    rerun_on_state, resume_waiting, runs, wanted_run, workspace_turn,
};
use vlie_lsp_execution::{Lease, Resuming, Snapshots, Work, start};
use crate::cancellation::revision_cancelled;
use crate::server::ServerState;
use vlie_lsp_scheduling::execution::{Run, Started, unwound};
use vlie_lsp_scheduling::revisions::Reruns;
use vlie_lsp_scheduling::superseding::{CancelHandle, Ticket};

/// Prepare work from `state` and start it on a snapshot of its revision.
fn start_prepared<T, P, W>(state: &mut ServerState, prepare: &P, lease: Lease) -> Started<T>
where
    T: Send + 'static,
    P: Fn(&ServerState) -> W,
    W: Work<Output = T>,
{
    if lease.is_cancelled() {
        return Box::pin(std::future::ready(Run::Cancelled));
    }
    if let Some(resume) = lease.resume() {
        resume.started_at(state.snapshot_version(), state.workspace.gates.mark());
    }
    // Preparation can run synchronously or in a deferred workspace event.
    // Both paths must report its failure to this request or job.
    // AssertUnwindSafe: prepare only borrows &ServerState. started_at
    // changes this run's private Resume, and with_reruns stops on unwind.
    let work = match catch_unwind(AssertUnwindSafe(|| prepare(state))) {
        Ok(work) => work,
        Err(payload) => {
            let ended = unwound(&*payload, || revision_cancelled(&state.workspace.db));
            return Box::pin(std::future::ready(ended));
        }
    };
    let snapshot = state.snapshot();
    start(snapshot, work, &mut state.workspace.snapshots, lease)
}

/// The preparation of work that reads nothing but its snapshot, which
/// hands every run `work` itself.
pub fn reused<T, F>(
    work: F,
) -> impl Fn(&ServerState) -> Box<dyn FnOnce(&VlieDatabase) -> T + Send> + Send + Sync + 'static
where
    T: 'static,
    F: Fn(&VlieDatabase) -> T + Send + Sync + 'static,
{
    let work = Arc::new(work);
    move |_: &ServerState| {
        let work = work.clone();
        Box::new(move |db: &VlieDatabase| work(db))
    }
}

/// Resuming work an analysis thread runs once: it answers `None` when its
/// snapshots gave out, which ends the run as cancelled.
type ResumingOnce<T> = Resuming<Box<dyn FnOnce(&mut Snapshots) -> Option<T> + Send>>;

/// The preparation of resuming work that reads nothing but its snapshots,
/// which hands every run `work` itself.
fn resumed<T, F>(work: F) -> impl Fn(&ServerState) -> ResumingOnce<T> + Send + Sync + 'static
where
    T: 'static,
    F: Fn(&mut Snapshots) -> Option<T> + Send + Sync + 'static,
{
    let work = Arc::new(work);
    move |_: &ServerState| {
        let work = work.clone();
        Resuming(Box::new(move |snapshots: &mut Snapshots| work(snapshots)))
    }
}
