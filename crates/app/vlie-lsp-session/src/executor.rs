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
//! snapshots a change makes it need from `resuming::Snapshots`, which the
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

mod jobs;
mod requests;
mod reruns;
mod resuming;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use tokio::sync::OwnedSemaphorePermit;
use vlie_salsa::VlieDatabase;

pub use self::jobs::{
    on_disk, on_each_job, on_job, on_job_if, spawn_disk_job, spawn_external_job, spawn_job,
    spawn_prepared, spawn_resuming_job,
};
#[cfg(any(test, feature = "test-utils"))]
pub use self::requests::request_snapshot;
pub use self::requests::{
    available, on_document, on_document_superseding, on_document_to_completion, on_snapshot,
    on_snapshot_prepared, on_snapshot_resuming, on_snapshot_to_completion, run_on_snapshot,
};
/// Register the executor's deferred snapshot and disk delivery turns.
pub fn register(router: &mut crate::router::Router<ServerState>) {
    reruns::register(router);
    jobs::register(router);
}
pub use self::reruns::{
    PendingTurn, Rebuilds, SnapshotRoute, SnapshotWanted, indexed, indexing_failed,
    rerun_on_state, resume_waiting, runs, wanted_run, workspace_turn,
};
use self::resuming::Resume;
pub use self::resuming::{Resuming, Snapshots};
use crate::cancellation::revision_cancelled;
use crate::server::ServerState;
use vlie_lsp_scheduling::execution::{Run, Started, analysis_scheduler, submit, unwound};
use vlie_lsp_scheduling::revisions::Reruns;
use vlie_lsp_scheduling::snapshots::SnapshotGuard;
use vlie_lsp_scheduling::superseding::{CancelHandle, Ticket};

/// What a run hands its analysis thread with its work and snapshot: the
/// cancellation a newer request for the same document trips (REQ-1355),
/// the background permit the thread holds until its work exits, even when
/// the request's future dropped first (REQ-1300), and how resuming work
/// asks for a newer snapshot.
#[derive(Default)]
pub struct Lease {
    cancel: Option<CancelHandle>,
    permit: Option<Arc<OwnedSemaphorePermit>>,
    resume: Option<Resume>,
}

impl Lease {
    /// A lease for a run cancelled through `cancel`, if any, that holds
    /// `permit`, if any.
    pub fn new(cancel: Option<CancelHandle>, permit: Option<Arc<OwnedSemaphorePermit>>) -> Self {
        Self {
            cancel,
            permit,
            resume: None,
        }
    }

    /// This lease, for a run whose resuming work asks for newer snapshots
    /// through `resume`.
    fn resuming(self, resume: Resume) -> Self {
        Self {
            resume: Some(resume),
            ..self
        }
    }

    /// Whether a newer request superseded the run.
    fn is_cancelled(&self) -> bool {
        self.cancel.as_ref().is_some_and(CancelHandle::is_cancelled)
    }

    /// Whether the run holds a background permit.
    fn holds_permit(&self) -> bool {
        self.permit.is_some()
    }
}

/// Work an analysis thread runs once it has taken the snapshot its run
/// started on.
pub trait Work: Send + 'static {
    /// What the work answers.
    type Output: Send + 'static;

    /// Run on `snapshot` under `lease`, and say how the run ended. Every
    /// snapshot the work held has dropped, on this thread, when it returns,
    /// so an edit waiting for one isn't held up by the reply.
    fn run(self, snapshot: VlieDatabase, lease: &Lease) -> Run<Self::Output>;
}

/// Work that reads the one snapshot its run started on.
impl<T, F> Work for F
where
    T: Send + 'static,
    F: FnOnce(&VlieDatabase) -> T + Send + 'static,
{
    type Output = T;

    fn run(self, snapshot: VlieDatabase, _: &Lease) -> Run<T> {
        // AssertUnwindSafe: the work is consumed by this call (or dropped on
        // unwind), so no partially updated closure state is observed afterwards.
        let run = match catch_unwind(AssertUnwindSafe(|| self(&snapshot))) {
            Ok(value) => Run::Done(value),
            Err(payload) => unwound(&*payload, || revision_cancelled(&snapshot)),
        };
        drop(snapshot);
        run
    }
}

/// What a request that met [`Run::Propagated`] answers, after its method.
const PROPAGATED: &str = "failed on a panic Salsa propagated from a query that panicked \
     earlier in this revision; the server log holds the first panic";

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
    if let Some(resume) = &lease.resume {
        resume.started_at(state);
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

/// Hand `work` and `snapshot` to an analysis thread now, and return the run
/// to await.
///
/// The snapshot never waits in a task for a runtime to poll it: an edit
/// waits until every snapshot drops, and a task the main loop spawned
/// waits in the queue of the thread the edit then holds, which no other
/// thread takes it from, so the two would wait on each other.
pub fn start<T, W>(
    snapshot: VlieDatabase,
    work: W,
    guard: &mut SnapshotGuard,
    lease: Lease,
) -> Started<T>
where
    T: Send + 'static,
    W: Work<Output = T>,
{
    if lease.is_cancelled() {
        return Box::pin(std::future::ready(Run::Cancelled));
    }
    match analysis_scheduler() {
        Ok(scheduler) => start_on(&scheduler, snapshot, work, guard, lease),
        Err(message) => Box::pin(std::future::ready(Run::Panicked(message))),
    }
}

/// Hand the claim to the shared scheduler; cancellation may drop its
/// snapshot before a worker takes it (REQ-8796, REQ-1355).
pub fn start_on<T, W>(
    scheduler: &vlie_runtime::scheduler::Scheduler,
    snapshot: VlieDatabase,
    work: W,
    guard: &mut SnapshotGuard,
    lease: Lease,
) -> Started<T>
where
    T: Send + 'static,
    W: Work<Output = T>,
{
    if lease.is_cancelled() {
        return Box::pin(std::future::ready(Run::Cancelled));
    }
    let lane = if lease.holds_permit() {
        vlie_runtime::scheduler::Lane::Background
    } else {
        vlie_runtime::scheduler::Lane::Interactive
    };
    submit(scheduler, lane, claimed_work(snapshot, work, guard, lease))
}

fn claimed_work<T, W>(
    snapshot: VlieDatabase,
    work: W,
    guard: &mut SnapshotGuard,
    lease: Lease,
) -> impl FnOnce() -> Run<T> + Send + 'static
where
    T: Send + 'static,
    W: Work<Output = T>,
{
    let claim = guard.hand_off(snapshot);
    if let Some(cancel) = &lease.cancel {
        cancel.track_claim(claim.slot());
    }
    // The analysis threads serve every session of the process.
    move || {
        // The whole lease, its permit included, moves to this thread and
        // drops only once the work exits, so a request whose future the
        // client dropped still counts against the background budget.
        let lease = lease;
        // The guard or a superseding request dropped the snapshot before a
        // thread took the run, which ends as cancelled.
        let Some(snapshot) = claim.take() else {
            return Run::Cancelled;
        };
        if lease.is_cancelled() {
            drop(snapshot);
            return Run::Cancelled;
        }
        work.run(snapshot, &lease)
    }
}

#[cfg(test)]
pub mod tests {
    use gen_lsp_types::Uri;
    use std::sync::atomic::{AtomicBool, Ordering};
    use vlie_core::FileId;
    use vlie_lsp_scheduling::superseding::Superseding;
    use vlie_lsp_tests::scheduling::{holding, occupied};

    use super::*;

    /// REQ-1355: superseding a run still queued for a busy analysis thread
    /// releases its unclaimed database snapshot immediately and skips running
    /// the worker closure once a thread becomes free.
    #[tokio::test(flavor = "multi_thread")]
    async fn superseding_releases_unclaimed_snapshot_and_skips_worker() {
        let (runtime, release) = occupied();
        let file = FileId::new(0);
        let mut state = ServerState::for_test();
        state.workspace.db = holding(VlieDatabase::new(), file, "class A {}");
        let tracker = Superseding::default();
        let uri = Uri::from("file:///queued/A.java");
        let mut first = tracker.begin(&uri);
        let cancel = first.cancel.clone();
        let ran = Arc::new(AtomicBool::new(false));
        let ran_flag = ran.clone();

        let snapshot = state.snapshot();
        let run = start_on(
            &runtime,
            snapshot,
            move |_: &VlieDatabase| ran_flag.store(true, Ordering::SeqCst),
            &mut state.workspace.snapshots,
            Lease::new(Some(cancel.clone()), None),
        );
        assert_eq!(state.workspace.db.outstanding_snapshots(), 1);

        let _newer = tracker.begin(&uri);
        assert_eq!(
            state.workspace.db.outstanding_snapshots(),
            0,
            "superseding must drop the unclaimed snapshot immediately"
        );
        assert!(first.superseded.try_recv().is_ok());

        let _ = release.send(());
        assert!(matches!(run.await, Run::Cancelled));
        assert!(
            !ran.load(Ordering::SeqCst),
            "superseded queued run must not execute its worker"
        );
        drop(runtime);
    }
}
