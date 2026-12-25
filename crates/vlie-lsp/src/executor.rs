// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The request executor (ADR-0457, SPC-0260).
//!
//! Every request runs through `on_snapshot` or `on_document`. The work
//! is a `Fn` over a database snapshot and runs on a blocking thread, so the
//! main loop keeps taking notifications (REQ-1305). A change that arrives
//! while the work runs cancels its snapshot, and the executor decides from
//! the method and the change what the request answers:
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
mod reruns;
mod resuming;
mod superseding;

use std::any::Any;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::Arc;

use async_lsp::{ErrorCode, ResponseError};
use gen_lsp_types::{Request, Uri};
use tokio::sync::OwnedSemaphorePermit;
use vlie_common::context;
use vlie_salsa::VlieDatabase;

pub use self::jobs::Jobs;
pub(crate) use self::jobs::{
    on_each_job, on_job, on_job_if, spawn_disk_job, spawn_job, spawn_prepared, spawn_resuming_job,
};
pub use self::reruns::register;
pub(crate) use self::reruns::{
    Rebuilds, Reruns, SnapshotVersion, indexed, indexing_failed, resume_waiting, workspace_turn,
};
use self::resuming::Resume;
pub(crate) use self::resuming::{Resuming, Snapshots};
pub(crate) use self::superseding::{CancelHandle, Superseding, Ticket};
use crate::cancellation::{
    SERVER_CANCELLED, cancellation_error, is_cancellation, is_propagated, revision_cancelled,
    superseded,
};
use crate::document::{Document, Located};
use crate::guard::SnapshotGuard;
use crate::server::ServerState;
use crate::structure::Text;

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

/// How long an idle analysis thread lives before it exits.
///
/// Shorter than the 2 seconds before the soft flush (ADR-0871), because the
/// allocator's purge runs on the main loop and frees what that thread's heap
/// and the heaps of threads that exited hold, never the free pages another
/// live thread's heap keeps: an analysis thread that has exited by then gave
/// its heap up, so the purge reaches it. Tokio's default of 10 seconds kept
/// every analysis thread's heap out of the purge's reach.
const ANALYSIS_KEEP_ALIVE: std::time::Duration = std::time::Duration::from_secs(1);

/// Analysis threads per job: one for the background request or job a job
/// slot runs, and one for an interactive request beside it, because the
/// priority layer keeps interactive requests out of the background pool.
const THREADS_PER_JOB: usize = 2;

/// The fewest analysis threads the runtime keeps, so a one-job machine
/// still answers a hover while a background job and a diagnostic pull run.
const MIN_ANALYSIS_THREADS: usize = 4;

/// How many blocking analysis threads the runtime may hold at once for
/// `jobs`: [`THREADS_PER_JOB`] per job and at least
/// [`MIN_ANALYSIS_THREADS`]. Work past the cap queues for a free thread,
/// so a burst of requests never grows the process by one enlarged analysis
/// stack each, as tokio's default of 512 threads let it.
pub(crate) fn analysis_thread_cap(jobs: vlie_analysis::Jobs) -> usize {
    jobs.threads()
        .saturating_mul(THREADS_PER_JOB)
        .max(MIN_ANALYSIS_THREADS)
}

/// The server's analysis runtime and its thread cap, once
/// [`start_analysis_runtime`] built it, or why it couldn't be built.
static ANALYSIS: std::sync::OnceLock<Result<AnalysisRuntime, String>> = std::sync::OnceLock::new();

/// The analysis runtime with the thread cap it was built with.
struct AnalysisRuntime {
    runtime: tokio::runtime::Runtime,
    threads: usize,
}

/// The server's analysis runtime, built at the default cap when no session
/// started it first, or why it couldn't be built.
fn analysis_runtime() -> Result<&'static tokio::runtime::Runtime, String> {
    ANALYSIS
        .get_or_init(|| build_analysis_runtime(analysis_thread_cap(vlie_analysis::Jobs::auto())))
        .as_ref()
        .map(|analysis| &analysis.runtime)
        .map_err(Clone::clone)
}

/// Build an analysis runtime holding at most `threads` blocking threads.
fn build_analysis_runtime(threads: usize) -> Result<AnalysisRuntime, String> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .max_blocking_threads(threads)
        .thread_name("vlie-analysis")
        .thread_stack_size(vlie_common::depth::stack_size())
        .thread_keep_alive(ANALYSIS_KEEP_ALIVE)
        .build()
        .map(|runtime| AnalysisRuntime { runtime, threads })
        .map_err(|e| format!("the analysis runtime didn't start: {e}"))
}

/// Build the analysis runtime with [`analysis_thread_cap`]'s cap for
/// `jobs`, so a server that can't start one fails at `initialize`, not at
/// its first request, and return the cap in force.
///
/// The runtime belongs to the process, so the first session's `jobs` sets
/// the cap and a later session in the same process shares it.
///
/// # Errors
///
/// Returns the error that building the runtime gave.
pub(crate) fn start_analysis_runtime(jobs: vlie_analysis::Jobs) -> std::io::Result<usize> {
    ANALYSIS
        .get_or_init(|| build_analysis_runtime(analysis_thread_cap(jobs)))
        .as_ref()
        .map(|analysis| analysis.threads)
        .map_err(|e| std::io::Error::other(e.clone()))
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
    let work = prepare(state);
    if let Some(resume) = &lease.resume {
        resume.started_at(state);
    }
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
    match analysis_runtime() {
        Ok(runtime) => start_on(runtime, snapshot, work, guard, lease),
        Err(message) => Box::pin(std::future::ready(Run::Panicked(message))),
    }
}

/// [`start`] on `runtime`'s blocking threads. The snapshot waits for a
/// thread in a claim `guard` or the lease's cancellation can drop it from
/// (REQ-8796, REQ-1355), and the thread holds the lease's permit until the
/// work exits (REQ-1300).
pub(crate) fn start_on<T, W>(
    runtime: &tokio::runtime::Runtime,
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
        drop(snapshot);
        return Box::pin(std::future::ready(Run::Cancelled));
    }
    let claim = guard.hand_off(snapshot);
    if let Some(cancel) = &lease.cancel {
        cancel.track_claim(claim.slot());
    }
    // The analysis threads serve every session of the process.
    let task = runtime.spawn_blocking(context::carry(move || {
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
    }));
    Box::pin(async move { task.await.unwrap_or_else(|e| Run::Panicked(e.to_string())) })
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

/// Run request `R`'s `work` on a snapshot of `state`'s revision, again on a
/// newer one when an edit cancels it, and answer the last run.
pub(crate) fn on_snapshot<R, T, F>(
    state: &mut ServerState,
    empty: T,
    work: F,
) -> impl Future<Output = Result<T, ResponseError>> + Send + 'static + use<R, T, F>
where
    R: Request,
    T: Send + 'static,
    F: Fn(&VlieDatabase) -> T + Send + Sync + 'static,
{
    if !available::<R>(state) {
        return futures::future::Either::Left(std::future::ready(Ok(empty)));
    }
    futures::future::Either::Right(request_snapshot::<R, T, F>(state, work))
}

/// Whether request `R` can run on the current revision.
pub(crate) fn available<R: Request>(state: &ServerState) -> bool {
    state.workspace.db.availability()
        >= crate::registration::minimum_execution_level(R::METHOD.as_str())
}

pub(crate) fn request_snapshot<R, T, F>(
    state: &mut ServerState,
    work: F,
) -> impl Future<Output = Result<T, ResponseError>> + Send + 'static + use<R, T, F>
where
    R: Request,
    T: Send + 'static,
    F: Fn(&VlieDatabase) -> T + Send + Sync + 'static,
{
    let reruns = reruns_of::<R>(state);
    run_on_snapshot::<R, T, _, _>(state, reused(work), reruns, None)
}

/// The reruns request `R` takes. A request the server may cancel answers
/// `ServerCancelled` rather than rerun; the client asks again. Any other
/// reruns after document edits alone, and one an internal change cancelled
/// answers `ContentModified`.
fn reruns_of<R: Request>(state: &ServerState) -> Reruns {
    if cancellation_error(R::METHOD.as_str(), state.client.filter()).code == SERVER_CANCELLED {
        Reruns::NEVER
    } else {
        Reruns::AFTER_EDITS
    }
}

/// Run request `R`'s work until a run ends, whatever change cancels the
/// runs before it. It's for a request the client can't send again, such as
/// `workspace/willRenameFiles`, whose edit the client applies once as the
/// file moves: a cancelled run would lose the edit and leave the moved
/// file's package and references behind.
///
/// `prepare` gives each run its work from the server state when the run
/// starts, so a run after a reload names the files by their new ids, and a
/// run waits while the workspace is indexed, so it reads the workspace
/// rather than the empty file table indexing fills (REQ-9865).
pub(crate) fn on_snapshot_to_completion<R, T, P, W>(
    state: &mut ServerState,
    prepare: P,
) -> impl Future<Output = Result<T, ResponseError>> + Send + 'static + use<R, T, P, W>
where
    R: Request,
    T: Send + 'static,
    P: Fn(&ServerState) -> W + Send + Sync + 'static,
    W: FnOnce(&VlieDatabase) -> T + Send + 'static,
{
    run_on_snapshot::<R, T, P, W>(state, prepare, Reruns::TO_COMPLETION, None)
}

/// [`on_snapshot`] for resuming work: request `R`'s `work` takes newer
/// snapshots from its [`Snapshots`] while the change that cancelled it is
/// one the request reruns after, and answers `None` once they give out.
pub(crate) fn on_snapshot_resuming<R, T, F>(
    state: &mut ServerState,
    empty: T,
    work: F,
) -> impl Future<Output = Result<T, ResponseError>> + Send + 'static + use<R, T, F>
where
    R: Request,
    T: Send + 'static,
    F: Fn(&mut Snapshots) -> Option<T> + Send + Sync + 'static,
{
    if !available::<R>(state) {
        return futures::future::Either::Left(std::future::ready(Ok(empty)));
    }
    let reruns = reruns_of::<R>(state);
    futures::future::Either::Right(run_on_snapshot::<R, T, _, _>(
        state,
        resumed(work),
        reruns,
        None,
    ))
}

/// Run request `R`'s work on a snapshot, again on a newer one while a
/// change cancels it and `reruns` allows it.
pub(crate) fn run_on_snapshot<R, T, P, W>(
    state: &mut ServerState,
    prepare: P,
    reruns: Reruns,
    cancel: Option<CancelHandle>,
) -> impl Future<Output = Result<T, ResponseError>> + Send + 'static + use<R, T, P, W>
where
    R: Request,
    T: Send + 'static,
    P: Fn(&ServerState) -> W + Send + Sync + 'static,
    W: Work<Output = T>,
{
    let method = R::METHOD.as_str();
    let cancelled = cancellation_error(method, state.client.filter());
    let background = crate::priority::claim_background_pool();
    let ended = reruns::runs(state, prepare, reruns, background, cancel);
    async move { answer(method, ended.await, cancelled) }
}

/// What request `method` answers for how its last run ended, with
/// `cancelled` the error a cancellation gets.
fn answer<T>(
    method: &str,
    ended: Result<T, Run<T>>,
    cancelled: ResponseError,
) -> Result<T, ResponseError> {
    match ended {
        Ok(value) => Ok(value),
        Err(Run::Panicked(message)) => {
            crate::logging::record_panic(Some(method), None);
            Err(ResponseError::new(
                ErrorCode::INTERNAL_ERROR,
                format_args!("{method} panicked: {message}"),
            ))
        }
        Err(Run::Propagated) => Err(ResponseError::new(
            ErrorCode::INTERNAL_ERROR,
            format_args!("{method} {PROPAGATED}"),
        )),
        Err(Run::Failed(error)) => Err(error),
        Err(Run::Cancelled | Run::Done(_)) => Err(cancelled),
    }
}

/// Run request `R`'s `work` on the document `uri` names, a workspace file
/// or a library document alike, with its text. Answer `empty` when the
/// request is unavailable or the server holds no such document. It reruns as
/// [`on_snapshot`] does, resolving the document again on each snapshot.
pub(crate) fn on_document<R, T, F>(
    state: &mut ServerState,
    uri: &Uri,
    empty: T,
    work: F,
) -> impl Future<Output = Result<T, ResponseError>> + Send + 'static + use<R, T, F>
where
    R: Request,
    T: Clone + Send + Sync + 'static,
    F: Fn(&VlieDatabase, &Document, &Text) -> T + Send + Sync + 'static,
{
    if !available::<R>(state) {
        return futures::future::Either::Left(std::future::ready(Ok(empty)));
    }
    let located: Located = crate::document::locate(state, uri);
    let encoding = state.encoding;
    futures::future::Either::Right(request_snapshot::<R, T, _>(state, move |db| {
        match Document::resolve(db, &located) {
            Some(document) => {
                let text = document.text(db, encoding);
                work(db, &document, &text)
            }
            None => empty.clone(),
        }
    }))
}

/// [`on_document`] for a request a newer one of its method for the same
/// document supersedes (REQ-1355), holding `ticket` from that method's
/// [`Superseding`] tracker. A superseded request drops its unclaimed
/// snapshot, takes no rerun, and answers `-32800 RequestCancelled` at once;
/// `work` gets the request's [`CancelHandle`] to stop early on its own.
pub(crate) fn on_document_superseding<R, T, F>(
    state: &mut ServerState,
    uri: &Uri,
    empty: T,
    ticket: Ticket,
    work: F,
) -> impl Future<Output = Result<T, ResponseError>> + Send + 'static + use<R, T, F>
where
    R: Request,
    T: Clone + Send + Sync + 'static,
    F: Fn(&VlieDatabase, &Document, &Text, &CancelHandle) -> T + Send + Sync + 'static,
{
    let Ticket {
        cancel,
        superseded: newer,
        done,
    } = ticket;
    if !available::<R>(state) {
        done.finish();
        return futures::future::Either::Left(std::future::ready(Ok(empty)));
    }
    let located: Located = crate::document::locate(state, uri);
    let encoding = state.encoding;
    let reruns = reruns_of::<R>(state);
    let worker_cancel = cancel.clone();
    let ran = run_on_snapshot::<R, T, _, _>(
        state,
        reused(move |db| {
            if worker_cancel.is_cancelled() {
                return empty.clone();
            }
            match Document::resolve(db, &located) {
                Some(document) => {
                    let text = document.text(db, encoding);
                    work(db, &document, &text, &worker_cancel)
                }
                None => empty.clone(),
            }
        }),
        reruns,
        Some(cancel),
    );
    futures::future::Either::Right(async move {
        // Prefer cancellation even when the worker just posted its result.
        let answer = tokio::select! {
            biased;
            Ok(()) = newer => Err(superseded()),
            answer = ran => answer,
        };
        done.finish();
        answer
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use parking_lot::Mutex;
    use salsa::{Database, Durability};
    use tokio::sync::oneshot;
    use vlie_common::{FileId, Language};
    use vlie_salsa::{VfsChange, apply_vfs_changes};

    use super::*;

    #[test]
    fn unavailable_requests_finish_without_dispatching_work() {
        use futures::FutureExt as _;
        use gen_lsp_types::{ReferencesRequest, WorkspaceSymbolRequest};
        let mut state = ServerState::for_test();
        let uri = Uri("file:///Untitled.java".to_owned());
        let refs =
            on_document::<ReferencesRequest, _, _>(&mut state, &uri, None, |_, _, _| Some(1));
        assert!(matches!(refs.now_or_never(), Some(Ok(None))));
        let symbols =
            on_snapshot::<WorkspaceSymbolRequest, _, _>(&mut state, Vec::new(), |_| vec![1]);
        assert!(matches!(symbols.now_or_never(), Some(Ok(found)) if found.is_empty()));
    }

    /// REQ-9816: a diagnostic pull is server-cancellable, so it takes no
    /// second round: a change ends it with `-32802` and the client pulls
    /// again. A request the client can't cancel goes on across edits.
    #[test]
    fn a_diagnostic_pull_never_reruns() {
        use gen_lsp_types::{DocumentDiagnosticRequest, HoverRequest, WorkspaceDiagnosticRequest};
        let state = ServerState::for_test();
        assert_eq!(
            reruns_of::<WorkspaceDiagnosticRequest>(&state),
            Reruns::NEVER
        );
        assert_eq!(
            reruns_of::<DocumentDiagnosticRequest>(&state),
            Reruns::NEVER
        );
        assert_eq!(reruns_of::<HoverRequest>(&state), Reruns::AFTER_EDITS);
    }

    use crate::guard::{MAX_OUTSTANDING_SNAPSHOTS, Update};

    /// The analysis runtime holds two threads per job and at least four,
    /// never tokio's default of 512 (SPC-0130).
    #[test]
    fn the_analysis_thread_cap_follows_the_jobs() {
        assert_eq!(analysis_thread_cap(vlie_analysis::Jobs::Serial), 4);
        assert_eq!(analysis_thread_cap(vlie_analysis::Jobs::pool(2)), 4);
        assert_eq!(analysis_thread_cap(vlie_analysis::Jobs::pool(6)), 12);
        let auto = analysis_thread_cap(vlie_analysis::Jobs::auto());
        assert!(auto < 512, "{auto}");
    }

    /// A runtime whose one blocking thread is busy until the returned
    /// sender sends, so a run started on it waits in the queue until then.
    pub(crate) fn occupied() -> (tokio::runtime::Runtime, mpsc::Sender<()>) {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .max_blocking_threads(1)
            .thread_stack_size(vlie_common::depth::stack_size())
            .build()
            .unwrap();
        let (entered, wait_entered) = mpsc::channel();
        let (release, wait_release) = mpsc::channel::<()>();
        runtime.spawn_blocking(move || {
            let _ = entered.send(());
            let _ = wait_release.recv();
        });
        wait_entered.recv().unwrap();
        (runtime, release)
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
        runtime.shutdown_background();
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

    /// REQ-8309: a diagnostics pull that met a propagated panic answers an
    /// internal error naming the propagation, never the cancellation the
    /// client retries; a cancelled one still answers the cancellation.
    #[test]
    fn a_propagated_panic_answers_an_internal_error() {
        let method = "textDocument/diagnostic";
        let cancelled =
            || cancellation_error(method, &crate::capabilities::CapabilityFilter::new());
        let Err(error) = answer::<u8>(method, Err(Run::Propagated), cancelled()) else {
            panic!("a propagated panic answered a result");
        };
        assert_eq!(error.code, ErrorCode::INTERNAL_ERROR);
        assert!(error.message.contains("propagated"), "{}", error.message);
        let Err(error) = answer::<u8>(method, Err(Run::Cancelled), cancelled()) else {
            panic!("a cancellation answered a result");
        };
        assert_eq!(error.code, SERVER_CANCELLED);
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
        runtime.shutdown_background();
    }
}
