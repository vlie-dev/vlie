// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Background jobs: work the main loop starts off the main loop, whose
//! result it handles when the job ends (ADR-0457, SPC-0260).

use std::ops::ControlFlow;

use vlie_salsa::VlieDatabase;

use super::reruns::runs;
use super::{PROPAGATED, Run, Snapshots, Work, analysis_scheduler, resumed, reused};
use crate::cancellation::is_cancellation;
use crate::router::Router;
use crate::server::ServerState;
use vlie_lsp_scheduling::revisions::Reruns;

/// A background job's result, tagged with the job's kind and generation.
struct Finished<E> {
    kind: &'static str,
    generation: u64,
    value: E,
}

/// Run `work` on a snapshot of `state`'s revision off the main loop, as
/// background job `kind`, and hand its result back to the handler
/// [`on_job`] or [`on_each_job`] registered for `E` (ADR-0457). A newer
/// revision cancels the work, which runs again on a snapshot of the newest
/// revision when `reruns` allows it for the change that cancelled it, and
/// is dropped otherwise, because that change starts its own job of the
/// kind. A panic is logged and the server keeps running.
pub fn spawn_job<E, W>(state: &mut ServerState, kind: &'static str, reruns: Reruns, work: W)
where
    E: Send + 'static,
    W: Fn(&VlieDatabase) -> E + Send + Sync + 'static,
{
    spawn_prepared(state, kind, reruns, reused(work));
}

/// [`spawn_job`] for resuming work, which takes the newer snapshots a change
/// makes it need from its [`Snapshots`] while `reruns` allow going on after
/// that change, and answers `None` once they give out, which drops the job
/// unless `reruns` run it again.
pub fn spawn_resuming_job<E, W>(
    state: &mut ServerState,
    kind: &'static str,
    reruns: Reruns,
    work: W,
) where
    E: Send + 'static,
    W: Fn(&mut Snapshots) -> Option<E> + Send + Sync + 'static,
{
    spawn_prepared(state, kind, reruns, resumed(work));
}

/// Run the work `prepare` gives as background job `kind`, as [`spawn_job`]
/// describes.
pub fn spawn_prepared<E, P, W>(
    state: &mut ServerState,
    kind: &'static str,
    reruns: Reruns,
    prepare: P,
) where
    E: Send + 'static,
    P: Fn(&ServerState) -> W + Send + Sync + 'static,
    W: Work<Output = E>,
{
    let generation = state.workspace.jobs.start(kind);
    // A job shares the background budget with background requests, so the
    // interactive capacity it leaves free covers jobs too (REQ-1300).
    let background = state
        .background
        .as_ref()
        .map(vlie_lsp_scheduling::priority::Budget::pool);
    let ended = runs(state, prepare, reruns, background, None);
    let client = state.client.clone();
    vlie_runtime::context::spawn(async move {
        match ended.await {
            Ok(value) => {
                let _ = client.emit(Finished {
                    kind,
                    generation,
                    value,
                });
            }
            Err(Run::Panicked(message)) => {
                crate::logging::record_panic(Some(kind), None);
                crate::window::log_error(&client, format!("the {kind} job panicked: {message}"));
            }
            Err(Run::Propagated) => {
                crate::window::log_error(&client, format!("the {kind} job {PROPAGATED}"));
            }
            Err(Run::Failed(error)) => {
                crate::window::log_error(
                    &client,
                    format!("the {kind} job failed: {}", error.message),
                );
            }
            // A change that starts its own job of the kind cancelled it.
            Err(Run::Cancelled | Run::Gated(_) | Run::Done(_)) => {}
        }
    });
}

/// Run `work`, which reads no database, as background job `kind`, as
/// [`spawn_job`] does: a build sync or a disk scan that takes seconds holds
/// no snapshot, which would hold up every edit until it ended, and so no
/// change cancels it.
///
/// Always delivers a terminal outcome to the job's handler: if the analysis
/// runtime can't start or `work` unwinds, logs the failure and emits
/// `failed(message)` so callers waiting on the job's completion never hang.
pub fn spawn_disk_job<E, W, F>(state: &mut ServerState, kind: &'static str, work: W, failed: F)
where
    E: Send + 'static,
    W: FnOnce() -> E + Send + 'static,
    F: FnOnce(String) -> E + Send + 'static,
{
    dispatch_disk_job(state, kind, work, failed, false);
}

/// External build tools can wait for minutes without doing analysis.
pub fn spawn_external_job<E, W, F>(state: &mut ServerState, kind: &'static str, work: W, failed: F)
where
    E: Send + 'static,
    W: FnOnce() -> E + Send + 'static,
    F: FnOnce(String) -> E + Send + 'static,
{
    dispatch_disk_job(state, kind, work, failed, true);
}

fn dispatch_disk_job<E, W, F>(
    state: &mut ServerState,
    kind: &'static str,
    work: W,
    failed: F,
    external: bool,
) where
    E: Send + 'static,
    W: FnOnce() -> E + Send + 'static,
    F: FnOnce(String) -> E + Send + 'static,
{
    let generation = state.workspace.jobs.start(kind);
    let scheduler = if external {
        None
    } else {
        match analysis_scheduler() {
            Ok(scheduler) => Some(scheduler),
            Err(message) => {
                crate::window::log_error(
                    &state.client,
                    format!("the {kind} job didn't run: {message}"),
                );
                let _ = state.client.emit(Finished {
                    kind,
                    generation,
                    value: failed(message),
                });
                return;
            }
        }
    };
    let client = state.client.clone();
    let work = vlie_runtime::context::carry(move || {
        let value = match run_job(work) {
            Run::Done(value) => value,
            Run::Panicked(message) => {
                crate::logging::record_panic(Some(kind), None);
                crate::window::log_error(&client, format!("the {kind} job panicked: {message}"));
                failed(message)
            }
            // Work that reads no database has no revision to be cancelled by,
            // and no query to propagate a panic from; convert any unexpected
            // unwind into a terminal failure so waiting callers never hang.
            Run::Cancelled | Run::Gated(_) | Run::Propagated | Run::Failed(_) => {
                let message = format!("the {kind} job ended unexpectedly");
                crate::window::log_error(&client, message.clone());
                failed(message)
            }
        };
        let _ = client.emit(Finished {
            kind,
            generation,
            value,
        });
    });
    if let Some(scheduler) = scheduler {
        let (pool, _) = scheduler.background();
        vlie_runtime::context::spawn(async move {
            drop(admit_disk(scheduler, pool, work).await);
        });
    } else {
        tokio::task::spawn_blocking(work);
    }
}

/// Failure to admit or finish a disk worker.
#[derive(Debug, thiserror::Error)]
enum DiskAdmissionError {
    #[error("disk admission closed")]
    AdmissionClosed(#[from] tokio::sync::AcquireError),
    #[error("disk worker closed")]
    WorkerClosed(#[from] tokio::sync::oneshot::error::RecvError),
    #[error("disk worker panicked: {0}")]
    WorkerPanicked(String),
}

/// Admit disk work on the shared background lane. The permit belongs to
/// the worker through completion, including after its caller stops waiting.
async fn admit_disk<E: Send + 'static>(
    scheduler: vlie_runtime::scheduler::Scheduler,
    pool: std::sync::Arc<tokio::sync::Semaphore>,
    work: impl FnOnce() -> E + Send + 'static,
) -> Result<E, DiskAdmissionError> {
    let permit = pool.acquire_owned().await?;
    scheduler
        .submit(vlie_runtime::scheduler::Lane::Background, move || {
            let _permit = permit;
            work()
        })
        .await?
        .map_err(|payload| DiskAdmissionError::WorkerPanicked(crate::panic_message(&*payload)))
}

/// A disk result is delivered by the origin connection's event handler.
/// Only this turn may access the server state or perform editor effects.
struct DiskFinished(Box<dyn FnOnce(&mut ServerState) + Send>);

/// Register the common delivery turn for request and notification disk jobs.
pub fn register(router: &mut Router<ServerState>) {
    router.event::<DiskFinished>(|state, finished| {
        (finished.0)(state);
        ControlFlow::Continue(())
    });
}

/// Requests use their own cancellation; notifications also belong to a
/// generation of the active watcher.
#[derive(Clone, Copy)]
pub enum DiskKind {
    Request,
    Notification,
}

/// The state whose continued validity authorizes delivery.
pub struct DiskOrigin {
    connection: u64,
    workspace: std::sync::Arc<()>,
    folders: u64,
    workspace_folders: u64,
    roots: Vec<std::path::PathBuf>,
    trust: crate::server::FolderTrustProbe,
    watch: Option<u64>,
}

impl DiskOrigin {
    /// Capture the origin whose validity authorizes later delivery.
    pub fn new(state: &ServerState, roots: &[std::path::PathBuf], kind: DiskKind) -> Self {
        Self {
            connection: state.connection_id,
            workspace: state.workspace.rebuilds.identity(),
            folders: state.folder_generation,
            workspace_folders: state.workspace.root_generation,
            roots: roots.to_vec(),
            trust: state.folder_trust_probe(),
            watch: match kind {
                DiskKind::Request => None,
                DiskKind::Notification => Some(state.workspace.watch.generation()),
            },
        }
    }

    /// Whether this result may still be delivered.
    pub fn is_current(&self, state: &ServerState) -> bool {
        !state.shutting_down
            && self.connection == state.connection_id
            && std::sync::Arc::ptr_eq(&self.workspace, &state.workspace.rebuilds.identity())
            && self.folders == state.folder_generation
            && self.workspace_folders == state.workspace.root_generation
            && self
                .watch
                .is_none_or(|generation| generation == state.workspace.watch.generation())
            && self.trust == state.folder_trust_probe()
            && self.roots.iter().all(|root| state.roots.contains(root))
    }
}

/// A worker's outcome and whether its trust decisions survived its work.
struct DiskOutcome<E> {
    ended: Run<E>,
    trust_unchanged: bool,
}

/// Run finite disk-only work with the shared background admission budget.
/// Requests await this future; notifications can spawn it under their watch
/// generation. Work owns its inputs and never holds a database or writer.
/// Delivery runs on the originating router only if its authorization still
/// holds. A request cancelled by the transport or by dropping its future
/// cannot deliver a result or effect, even if its worker is still running.
pub fn on_disk<T, E, W, D>(
    state: &ServerState,
    roots: &[std::path::PathBuf],
    work: W,
    deliver: D,
) -> impl std::future::Future<Output = Result<T, async_lsp::ResponseError>>
+ Send
+ 'static
+ use<T, E, W, D>
where
    T: Send + 'static,
    E: Send + 'static,
    W: FnOnce() -> E + Send + 'static,
    D: FnOnce(&mut ServerState, E) -> Result<T, async_lsp::ResponseError> + Send + 'static,
{
    use async_lsp::{ErrorCode, ResponseError};

    let request = crate::concurrency::request_cancellation();
    let kind = if request.is_some() {
        DiskKind::Request
    } else {
        DiskKind::Notification
    };
    let origin = DiskOrigin::new(state, roots, kind);
    let worker_trust = origin.trust.clone();
    let worker_roots = origin.roots.clone();
    let scheduler = analysis_scheduler();
    let pool = vlie_lsp_scheduling::priority::claim_background_pool();
    let client = state.client.clone();
    let cancel = super::CancelHandle::untracked();
    let caller = super::reruns::CancelOnDrop(Some(cancel.clone()));
    let cancelled =
        move || cancel.is_cancelled() || request.as_ref().is_some_and(|handle| handle.is_aborted());
    async move {
        let _caller = caller;
        let cancelled_error =
            || ResponseError::new(ErrorCode::CONTENT_MODIFIED, "disk job no longer current");
        let internal_error =
            |message: String| ResponseError::new(ErrorCode::INTERNAL_ERROR, message);
        let scheduler = scheduler.map_err(internal_error)?;
        let pool = pool.unwrap_or_else(|| scheduler.background().0);
        let worker_cancelled = cancelled.clone();
        let outcome = admit_disk(scheduler, pool, move || {
            if worker_cancelled() {
                return None;
            }
            let before: Vec<_> = worker_roots
                .iter()
                .map(|root| worker_trust.is_trusted(root))
                .collect();
            if worker_cancelled() {
                return None;
            }
            let ended = run_job(work);
            let after = worker_roots
                .iter()
                .map(|root| worker_trust.is_trusted(root));
            Some(DiskOutcome {
                ended,
                trust_unchanged: before.into_iter().eq(after),
            })
        })
        .await
        .map_err(|error| internal_error(error.to_string()))?
        .ok_or_else(cancelled_error)?;
        let (reply, result) = tokio::sync::oneshot::channel();
        client
            .emit(DiskFinished(Box::new(move |state| {
                if cancelled()
                    || reply.is_closed()
                    || !outcome.trust_unchanged
                    || !origin.is_current(state)
                {
                    return;
                }
                let value = match outcome.ended {
                    Run::Done(value) => deliver(state, value),
                    Run::Panicked(message) => {
                        crate::logging::record_panic(Some("disk job"), None);
                        Err(internal_error(message))
                    }
                    _ => Err(cancelled_error()),
                };
                let _ = reply.send(value);
            })))
            .map_err(|error| internal_error(error.to_string()))?;
        result.await.map_err(|_| cancelled_error())?
    }
}

/// Run a disk job's `work`, catching its cancellation and its panic.
/// Run a disk job, distinguishing cancellation from a panic.
pub fn run_job<E>(work: impl FnOnce() -> E) -> Run<E> {
    // Asserting unwind safety is sound here: `work` is moved in and dropped
    // by the unwind, so nothing it owns can be seen half-updated afterwards.
    // What it shares with the main loop is a progress token's `AtomicBool`
    // and the client's message channel, which a panic leaves consistent.
    // It works on disk through values it owns, such as a `DiskReader` or a
    // root path, never through the database, and the
    // caller hands the failure on as the job's terminal outcome instead of
    // reusing anything the work touched.
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
        Ok(value) => Run::Done(value),
        Err(payload) if is_cancellation(&*payload) => Run::Cancelled,
        Err(payload) => Run::Panicked(crate::panic_message(&*payload)),
    }
}

/// Handle the result `E` of the latest job of its kind, dropping one a
/// later job superseded.
pub fn on_job<E: Send + 'static>(
    router: &mut Router<ServerState>,
    handler: impl Fn(&mut ServerState, E) + Send + 'static,
) {
    on_job_if(router, move |state, value| {
        handler(state, value);
        true
    });
}

/// Handle the latest result and trace its completion only if it was delivered.
pub fn on_job_if<E: Send + 'static>(
    router: &mut Router<ServerState>,
    handler: impl Fn(&mut ServerState, E) -> bool + Send + 'static,
) {
    router.event::<Finished<E>>(move |state, finished| {
        if state
            .workspace
            .jobs
            .is_latest(finished.kind, finished.generation)
            && handler(state, finished.value)
        {
            crate::window::trace(state, format!("{} finished", finished.kind), String::new);
        }
        ControlFlow::Continue(())
    });
}

/// Handle every result `E` of its kind's jobs, for jobs whose scopes
/// differ, such as publishing different documents' diagnostics.
pub fn on_each_job<E: Send + 'static>(
    router: &mut Router<ServerState>,
    handler: impl Fn(&mut ServerState, E) + Send + 'static,
) {
    router.event::<Finished<E>>(move |state, finished| {
        handler(state, finished.value);
        ControlFlow::Continue(())
    });
}
