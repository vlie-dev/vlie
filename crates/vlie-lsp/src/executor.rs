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
mod superseding;

use std::any::Any;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::Arc;

use async_lsp::ResponseError;
use tokio::sync::OwnedSemaphorePermit;
use vlie_salsa::VlieDatabase;

pub(crate) use self::jobs::Jobs;
pub(crate) use self::jobs::{
    on_disk, on_each_job, on_job, on_job_if, spawn_disk_job, spawn_external_job, spawn_job,
    spawn_prepared, spawn_resuming_job,
};
#[cfg(test)]
pub(crate) use self::requests::request_snapshot;
pub(crate) use self::requests::{
    available, on_document, on_document_superseding, on_document_to_completion, on_snapshot,
    on_snapshot_prepared, on_snapshot_resuming, on_snapshot_to_completion, run_on_snapshot,
};
/// Register the executor's deferred snapshot and disk delivery turns.
pub(crate) fn register(router: &mut crate::router::Router<ServerState>) {
    reruns::register(router);
    jobs::register(router);
}
pub(crate) use self::reruns::{
    PendingTurn, Rebuilds, Reruns, SnapshotVersion, indexed, indexing_failed, resume_waiting,
    workspace_turn,
};
use self::resuming::Resume;
pub(crate) use self::resuming::{Resuming, Snapshots};
pub(crate) use self::superseding::{CancelHandle, Superseding, Ticket};
use crate::cancellation::{is_cancellation, is_propagated, revision_cancelled};
use crate::guard::SnapshotGuard;
use crate::server::ServerState;
use crate::session::TurnCause;

/// What a run hands its analysis thread with its work and snapshot: the
/// cancellation a newer request for the same document trips (REQ-1355),
/// the background permit the thread holds until its work exits, even when
/// the request's future dropped first (REQ-1300), and how resuming work
/// asks for a newer snapshot.
#[derive(Default)]
pub(crate) struct Lease {
    cancel: Option<CancelHandle>,
    permit: Option<Arc<OwnedSemaphorePermit>>,
    resume: Option<Resume>,
}

impl Lease {
    /// A lease for a run cancelled through `cancel`, if any, that holds
    /// `permit`, if any.
    fn new(cancel: Option<CancelHandle>, permit: Option<Arc<OwnedSemaphorePermit>>) -> Self {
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

/// A run of some work already handed to an analysis thread with its
/// snapshot, to await.
type Started<T> = Pin<Box<dyn Future<Output = Run<T>> + Send>>;

/// Work an analysis thread runs once it has taken the snapshot its run
/// started on.
pub(crate) trait Work: Send + 'static {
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

/// How one run of a request's work ended.
pub(crate) enum Run<T> {
    Done(T),
    Cancelled,
    /// A script's write turn cancelled the run of a [`Reruns::NEVER`]
    /// request.
    Gated(TurnCause),
    /// Salsa's `PropagatedPanic` while no write waited on the revision: a
    /// query the run needs panicked, on another thread or in an earlier
    /// execution of its cycle head in this revision, and every run on the
    /// revision meets it again (BUG-0854).
    Propagated,
    Panicked(String),
    /// The workspace index this run needed couldn't be built (cancelled or
    /// failed).
    Failed(ResponseError),
}

/// What a request that met [`Run::Propagated`] answers, after its method.
const PROPAGATED: &str = "failed on a panic Salsa propagated from a query that panicked \
     earlier in this revision; the server log holds the first panic";

/// Direct routers also use fixed analysis workers. Served sessions always
/// have their process scheduler bound by the main loop.
pub(crate) fn analysis_scheduler() -> Result<vlie_common::scheduler::Scheduler, String> {
    use vlie_common::scheduler::Scheduler;
    if let Some((scheduler, _)) = Scheduler::current() {
        return Ok(scheduler);
    }
    static DIRECT: std::sync::OnceLock<Result<Scheduler, String>> = std::sync::OnceLock::new();
    DIRECT
        .get_or_init(|| {
            crate::priority::scheduler(vlie_analysis::Jobs::auto())
                .map_err(|error| error.to_string())
        })
        .clone()
}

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
fn reused<T, F>(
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
fn start<T, W>(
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
pub(crate) fn start_on<T, W>(
    scheduler: &vlie_common::scheduler::Scheduler,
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
        vlie_common::scheduler::Lane::Background
    } else {
        vlie_common::scheduler::Lane::Interactive
    };
    let task = scheduler.submit(lane, claimed_work(snapshot, work, guard, lease));
    Box::pin(async move {
        match task.await {
            Ok(Ok(run)) => run,
            Ok(Err(payload)) => Run::Panicked(crate::panic_message(&*payload)),
            Err(error) => Run::Panicked(error.to_string()),
        }
    })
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

/// What a run that unwound with `payload` ended as. Salsa's
/// `PropagatedPanic` is a cancellation when a write cancelled the revision
/// the run was on, which `revision_cancelled` tells, because the query the
/// run waited on unwound for that write, and the panic it names otherwise.
fn unwound<T>(payload: &(dyn Any + Send), revision_cancelled: impl FnOnce() -> bool) -> Run<T> {
    if is_propagated(payload) {
        if revision_cancelled() {
            Run::Cancelled
        } else {
            Run::Propagated
        }
    } else if is_cancellation(payload) {
        Run::Cancelled
    } else {
        Run::Panicked(crate::panic_message(payload))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use gen_lsp_types::Uri;
    use parking_lot::Mutex;
    use salsa::{Database, Durability};
    use tokio::sync::oneshot;
    use vlie_common::{FileId, Language};
    use vlie_salsa::{VfsChange, apply_vfs_changes};

    use super::*;

    use crate::guard::{MAX_OUTSTANDING_SNAPSHOTS, Update};

    /// The shared pool holds two threads per job and at least four.
    #[test]
    fn the_analysis_thread_cap_follows_the_jobs() {
        for (jobs, threads) in [(1, 4), (2, 4), (6, 12)] {
            let scheduler = crate::priority::scheduler(vlie_analysis::Jobs::pool(jobs)).unwrap();
            assert_eq!(scheduler.threads(), threads);
        }
    }

    /// Occupy every analysis worker so a submitted claim stays queued.
    pub(crate) fn occupied() -> (vlie_common::scheduler::Scheduler, mpsc::Sender<()>) {
        use vlie_common::scheduler::{Lane, Scheduler};
        let scheduler = Scheduler::new(1, 1).unwrap();
        let barrier = Arc::new(std::sync::Barrier::new(scheduler.threads()));
        let (entered, wait_entered) = mpsc::channel();
        let (release, wait_release) = mpsc::channel::<()>();
        let first = entered.clone();
        let first_barrier = barrier.clone();
        drop(scheduler.submit(Lane::Interactive, move || {
            let _ = first.send(());
            let _ = wait_release.recv();
            first_barrier.wait();
        }));
        for _ in 1..scheduler.threads() {
            let entered = entered.clone();
            let barrier = barrier.clone();
            drop(scheduler.submit(Lane::Interactive, move || {
                let _ = entered.send(());
                barrier.wait();
            }));
        }
        for _ in 0..scheduler.threads() {
            wait_entered.recv().unwrap();
        }
        (scheduler, release)
    }

    /// `db` holding `file` with `text`.
    pub(super) fn holding(mut db: VlieDatabase, file: FileId, text: &str) -> VlieDatabase {
        let create = VfsChange::create(
            file,
            text.into(),
            Language::Java,
            "/w/A.java".into(),
            Durability::LOW,
        );
        apply_vfs_changes(&mut db, &[create]);
        db
    }

    /// Give `file` `text` in `db` on another thread, failing the test when
    /// the write waits on a snapshot for 10 seconds.
    pub(super) fn write_within(mut db: VlieDatabase, file: FileId, text: &str) -> VlieDatabase {
        let modify = VfsChange::modify(file, text.into(), Durability::LOW);
        let (written, wait_written) = mpsc::channel();
        std::thread::spawn(move || {
            apply_vfs_changes(&mut db, &[modify]);
            let _ = written.send(db);
        });
        wait_written
            .recv_timeout(Duration::from_secs(10))
            .expect("the write waited on a snapshot")
    }

    /// REQ-8796: a write past 16 live snapshots drops the snapshot of a run
    /// still queued for a busy thread, so the write completes while the
    /// thread stays busy, and the run, once a thread takes it, ends
    /// cancelled without running.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_queued_run_the_guard_sheds_never_holds_up_a_write() {
        let (runtime, release) = occupied();
        let file = FileId::new(0);
        let mut state = ServerState::for_test();
        state.workspace.db = holding(VlieDatabase::new(), file, "class A {}");
        let ran = Arc::new(AtomicBool::new(false));
        let ran_flag = ran.clone();
        let held: Vec<_> = (0..MAX_OUTSTANDING_SNAPSHOTS)
            .map(|_| state.snapshot())
            .collect();
        let snapshot = state.snapshot();
        let run = start_on(
            &runtime,
            snapshot,
            move |_: &VlieDatabase| ran_flag.store(true, Ordering::SeqCst),
            &mut state.workspace.snapshots,
            Lease::default(),
        );
        assert_eq!(state.workspace.db.outstanding_snapshots(), 17);

        state.before_db_mutation(Update::Document);
        drop(held);
        let db = std::mem::replace(&mut state.workspace.db, VlieDatabase::new());
        let db = write_within(db, file, "class B {}");
        assert_eq!(
            db.lookup_file(file).unwrap().content(&db).as_ref(),
            "class B {}"
        );

        let _ = release.send(());
        assert!(matches!(run.await, Run::Cancelled));
        assert!(!ran.load(Ordering::SeqCst), "the shed run ran");
        drop(runtime);
    }

    /// A reload cancels work on the old database before it reassigns file
    /// ids.
    #[tokio::test]
    async fn reload_cancels_the_old_revision() {
        let mut state = ServerState::for_test();
        let (entered, wait) = oneshot::channel();
        let entered = Mutex::new(Some(entered));
        let work = move |snapshot: &VlieDatabase| {
            if let Some(entered) = entered.lock().take() {
                let _ = entered.send(());
            }
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                snapshot.unwind_if_revision_cancelled();
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let snapshot = state.snapshot();
        let run = start(
            snapshot,
            work,
            &mut state.workspace.snapshots,
            Lease::default(),
        );
        tokio::time::timeout(Duration::from_secs(5), wait)
            .await
            .unwrap()
            .unwrap();
        state.reload();
        assert!(matches!(run.await, Run::Cancelled));
    }

    /// Unwind as a query does that waited on another thread's query, which
    /// unwound.
    pub(super) fn propagate() -> ! {
        std::panic::resume_unwind(Box::new(salsa::Cancelled::PropagatedPanic))
    }

    /// REQ-8309: Salsa's `PropagatedPanic` while no write waits on the
    /// revision is a propagated panic, which no rerun on the revision
    /// clears.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_propagated_panic_with_no_write_waiting_is_a_panic() {
        let mut guard = SnapshotGuard::default();
        let run = start::<(), _>(
            VlieDatabase::new(),
            |_: &VlieDatabase| propagate(),
            &mut guard,
            Lease::default(),
        );
        assert!(matches!(run.await, Run::Propagated));
    }

    /// Salsa's `PropagatedPanic` while a write waits on the revision is a
    /// cancellation: the query the run waited on unwound for that write.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_propagated_panic_while_a_write_waits_is_a_cancellation() {
        let file = FileId::new(0);
        let db = holding(VlieDatabase::new(), file, "class A {}");
        // The other thread's query unwinds once the write is pending, and
        // this run's query unwinds with it.
        let work = |snapshot: &VlieDatabase| loop {
            if revision_cancelled(snapshot) {
                propagate();
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        let mut guard = SnapshotGuard::default();
        let run = start::<(), _>(db.clone(), work, &mut guard, Lease::default());
        let write = tokio::task::spawn_blocking(move || write_within(db, file, "class B {}"));
        assert!(matches!(run.await, Run::Cancelled));
        write.await.unwrap();
    }

    /// Salsa's `PropagatedPanic` during a stale lazy load is a cancellation,
    /// not a propagated internal-error panic.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_propagated_panic_during_a_stale_lazy_load_is_a_cancellation() {
        let db = VlieDatabase::new();
        vlie_salsa::Db::mark_stale_load(&db);
        let mut guard = SnapshotGuard::default();
        let run = start::<(), _>(
            db,
            |_: &VlieDatabase| propagate(),
            &mut guard,
            Lease::default(),
        );
        assert!(matches!(run.await, Run::Cancelled));
    }

    /// An edit the main loop applies right after starting work never waits
    /// for the runtime to poll that work: a task spawned from the main loop
    /// waits in its own thread's queue, so a snapshot it held would hold up
    /// the edit that holds up the thread.
    #[test]
    fn an_edit_never_waits_on_work_nobody_polled() {
        let file = FileId::new(0);
        let db = holding(VlieDatabase::new(), file, "class A {}");
        let work = move |db: &VlieDatabase| loop {
            db.unwind_if_revision_cancelled();
            std::thread::sleep(Duration::from_millis(1));
        };
        // Started and never polled, as on a main loop that doesn't yield.
        let mut guard = SnapshotGuard::default();
        let pending = start::<(), _>(db.clone(), work, &mut guard, Lease::default());
        let db = write_within(db, file, "class B {}");
        drop(pending);
        drop(db);
    }

    /// REQ-1299: dropping an ordinary request must release its queued
    /// snapshot even when no analysis worker is free.
    #[test]
    fn cancelling_an_ordinary_request_releases_its_queued_snapshot() {
        use gen_lsp_types::HoverRequest;
        use vlie_common::scheduler::Lane;

        let (runtime, release) = occupied();
        let _entered = runtime.enter(Lane::Interactive);
        let mut state = ServerState::for_test();
        let run = request_snapshot::<HoverRequest, _, _>(&mut state, |_| 42);
        assert_eq!(state.workspace.db.outstanding_snapshots(), 1);
        drop(run);
        let remaining = state.workspace.db.outstanding_snapshots();
        // Release the workers before asserting, including on failure.
        release.send(()).unwrap();
        assert_eq!(remaining, 0);
    }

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
