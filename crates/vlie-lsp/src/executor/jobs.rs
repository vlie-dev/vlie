// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Background jobs: work the main loop starts off the main loop, whose
//! result it handles when the job ends (ADR-0457, SPC-0260).

use std::ops::ControlFlow;

use vlie_salsa::VlieDatabase;

use super::reruns::{Reruns, runs};
use super::{PROPAGATED, Run, Snapshots, Work, analysis_scheduler, resumed, reused};
use crate::cancellation::is_cancellation;
use crate::router::Router;
use crate::server::ServerState;

/// Each kind of background job's latest generation, so the main loop drops
/// a result a later job of the same kind superseded (REQ-9923).
#[derive(Default)]
pub(crate) struct Jobs {
    generations: rustc_hash::FxHashMap<&'static str, u64>,
}

impl Jobs {
    fn start(&mut self, kind: &'static str) -> u64 {
        let generation = self.generations.entry(kind).or_default();
        *generation += 1;
        *generation
    }

    fn is_latest(&self, kind: &'static str, generation: u64) -> bool {
        self.generations.get(kind) == Some(&generation)
    }

    /// How many jobs of `kind` have started.
    #[cfg(test)]
    pub(crate) fn started(&self, kind: &'static str) -> u64 {
        self.generations.get(kind).copied().unwrap_or_default()
    }
}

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
pub(crate) fn spawn_job<E, W>(state: &mut ServerState, kind: &'static str, reruns: Reruns, work: W)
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
pub(crate) fn spawn_resuming_job<E, W>(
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
pub(crate) fn spawn_prepared<E, P, W>(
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
    let background = state.background.as_ref().map(crate::priority::Budget::pool);
    let ended = runs(state, prepare, reruns, background, None);
    let client = state.client.clone();
    vlie_common::context::spawn(async move {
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
pub(crate) fn spawn_disk_job<E, W, F>(
    state: &mut ServerState,
    kind: &'static str,
    work: W,
    failed: F,
) where
    E: Send + 'static,
    W: FnOnce() -> E + Send + 'static,
    F: FnOnce(String) -> E + Send + 'static,
{
    dispatch_disk_job(state, kind, work, failed, false);
}

/// External build tools can wait for minutes without doing analysis.
pub(crate) fn spawn_external_job<E, W, F>(
    state: &mut ServerState,
    kind: &'static str,
    work: W,
    failed: F,
) where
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
    let work = vlie_common::context::carry(move || {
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
        vlie_common::context::spawn(async move {
            drop(admit_disk(scheduler, pool, work).await);
        });
    } else {
        tokio::task::spawn_blocking(work);
    }
}

/// Admit disk work on the shared background lane. The permit belongs to
/// the worker through completion, including after its caller stops waiting.
async fn admit_disk<E: Send + 'static>(
    scheduler: vlie_common::scheduler::Scheduler,
    pool: std::sync::Arc<tokio::sync::Semaphore>,
    work: impl FnOnce() -> E + Send + 'static,
) -> Result<E, String> {
    let permit = pool.acquire_owned().await.map_err(|error| error.to_string())?;
    scheduler
        .submit(vlie_common::scheduler::Lane::Background, move || {
            let _permit = permit;
            work()
        })
        .await
        .map_err(|error| error.to_string())?
        .map_err(|payload| crate::panic_message(&*payload))
}

/// A disk result is delivered by the origin connection's event handler.
/// Only this turn may access the server state or perform editor effects.
struct DiskFinished(Box<dyn FnOnce(&mut ServerState) + Send>);

/// Register the common delivery turn for request and notification disk jobs.
pub(crate) fn register(router: &mut Router<ServerState>) {
    router.event::<DiskFinished>(|state, finished| {
        (finished.0)(state);
        ControlFlow::Continue(())
    });
}

/// The state whose continued validity authorizes delivery.
struct DiskOrigin {
    connection: u64,
    workspace: std::sync::Arc<()>,
    folders: u64,
    workspace_folders: u64,
    roots: Vec<(std::path::PathBuf, bool)>,
    watch: Option<u64>,
}

impl DiskOrigin {
    fn new(state: &ServerState, roots: &[std::path::PathBuf], request: bool) -> Self {
        Self {
            connection: state.connection_id,
            workspace: state.workspace.rebuilds.identity(),
            folders: state.folder_generation,
            workspace_folders: state.workspace.root_generation,
            roots: roots.iter().map(|root| (root.clone(), state.is_folder_trusted(root))).collect(),
            watch: (!request).then(|| state.workspace.watch.generation()),
        }
    }

    fn is_current(&self, state: &ServerState) -> bool {
        !state.shutting_down
            && self.connection == state.connection_id
            && std::sync::Arc::ptr_eq(&self.workspace, &state.workspace.rebuilds.identity())
            && self.folders == state.folder_generation
            && self.workspace_folders == state.workspace.root_generation
            && self.watch.is_none_or(|generation| generation == state.workspace.watch.generation())
            && self.roots.iter().all(|(root, trusted)| {
                state.roots.contains(root) && state.is_folder_trusted(root) == *trusted
            })
    }
}

/// Run finite disk-only work with the shared background admission budget.
/// Requests await this future; notifications can spawn it under their watch
/// generation. Work owns its inputs and never holds a database or writer.
/// Delivery runs on the originating router only if its authorization still
/// holds. A request cancelled by the transport or by dropping its future
/// cannot deliver a result or effect, even if its worker is still running.
pub(crate) fn on_disk<T, E, W, D>(
    state: &ServerState,
    roots: &[std::path::PathBuf],
    work: W,
    deliver: D,
) -> impl std::future::Future<Output = Result<T, async_lsp::ResponseError>> + Send + 'static + use<T, E, W, D>
where
    T: Send + 'static,
    E: Send + 'static,
    W: FnOnce() -> E + Send + 'static,
    D: FnOnce(&mut ServerState, E) -> Result<T, async_lsp::ResponseError> + Send + 'static,
{
    use async_lsp::{ErrorCode, ResponseError};

    let request = crate::concurrency::request_cancellation();
    let origin = DiskOrigin::new(state, roots, request.is_some());
    let scheduler = analysis_scheduler();
    let pool = crate::priority::claim_background_pool();
    let client = state.client.clone();
    let cancel = super::CancelHandle::untracked();
    let caller = super::reruns::CancelOnDrop(Some(cancel.clone()));
    let cancelled = move || {
        cancel.is_cancelled() || request.as_ref().is_some_and(|handle| handle.is_aborted())
    };
    async move {
        let _caller = caller;
        let cancelled_error = || ResponseError::new(ErrorCode::CONTENT_MODIFIED, "disk job no longer current");
        let internal_error = |message: String| ResponseError::new(ErrorCode::INTERNAL_ERROR, message);
        let scheduler = scheduler.map_err(internal_error)?;
        let pool = pool.unwrap_or_else(|| scheduler.background().0);
        let worker_cancelled = cancelled.clone();
        let ended = admit_disk(scheduler, pool, move || {
            if worker_cancelled() {
                Run::Cancelled
            } else {
                run_job(work)
            }
        }).await.map_err(internal_error)?;
        let (reply, result) = tokio::sync::oneshot::channel();
        client.emit(DiskFinished(Box::new(move |state| {
            if cancelled() || reply.is_closed() || !origin.is_current(state) {
                return;
            }
            let value = match ended {
                Run::Done(value) => deliver(state, value),
                Run::Panicked(message) => {
                    crate::logging::record_panic(Some("disk job"), None);
                    Err(internal_error(message))
                }
                _ => Err(cancelled_error()),
            };
            let _ = reply.send(value);
        }))).map_err(|error| internal_error(error.to_string()))?;
        result.await.map_err(|_| cancelled_error())?
    }
}

/// Run a disk job's `work`, catching its cancellation and its panic.
fn run_job<E>(work: impl FnOnce() -> E) -> Run<E> {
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
pub(crate) fn on_job<E: Send + 'static>(
    router: &mut Router<ServerState>,
    handler: impl Fn(&mut ServerState, E) + Send + 'static,
) {
    on_job_if(router, move |state, value| {
        handler(state, value);
        true
    });
}

/// Handle the latest result and trace its completion only if it was delivered.
pub(crate) fn on_job_if<E: Send + 'static>(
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
pub(crate) fn on_each_job<E: Send + 'static>(
    router: &mut Router<ServerState>,
    handler: impl Fn(&mut ServerState, E) + Send + 'static,
) {
    router.event::<Finished<E>>(move |state, finished| {
        handler(state, finished.value);
        ControlFlow::Continue(())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// REQ-1305: a live disk worker pins no database revision, even
    /// while blocked inside its work.
    #[tokio::test(flavor = "multi_thread")]
    async fn delayed_disk_request_does_not_hold_a_snapshot_or_delay_an_edit() {
        let file = vlie_common::FileId::new(0);
        let mut state = ServerState::for_test();
        state.workspace.db = super::super::tests::holding(VlieDatabase::new(), file, "class A {}");
        let (entered, wait) = tokio::sync::oneshot::channel();
        let (release, blocked) = std::sync::mpsc::channel::<()>();
        let ran = on_disk(&state, &[], move || {
            entered.send(()).unwrap();
            blocked.recv().unwrap();
        }, |_, ()| Ok(()));
        let running = tokio::spawn(ran);
        tokio::time::timeout(std::time::Duration::from_secs(10), wait).await.unwrap().unwrap();
        assert_eq!(state.workspace.db.outstanding_snapshots(), 0);
        let db = std::mem::replace(&mut state.workspace.db, VlieDatabase::new());
        let db = super::super::tests::write_within(db, file, "class B {}");
        assert_eq!(db.lookup_file(file).unwrap().content(&db).as_ref(), "class B {}");
        release.send(()).unwrap();
        let _ = running.await;
    }

    /// The request's effect must pass the origin's folder and trust
    /// checks. Notification jobs additionally carry the watch generation.
    #[test]
    fn disk_delivery_rejects_an_obsolete_origin() {
        let mut state = ServerState::for_test();
        let root = std::path::PathBuf::from("/workspace");
        state.roots.push(root.clone());
        state.client_trust = vlie_project::TrustPolicy::ClientTrusted;
        let request = DiskOrigin::new(&state, std::slice::from_ref(&root), true);
        let notification = DiskOrigin::new(&state, std::slice::from_ref(&root), false);
        assert!(request.is_current(&state));
        assert!(notification.is_current(&state));
        state.workspace.watch.invalidate();
        assert!(!notification.is_current(&state));
        assert!(request.is_current(&state));
        state.client_trust = vlie_project::TrustPolicy::ClientUntrusted;
        assert!(!request.is_current(&state));
        state.client_trust = vlie_project::TrustPolicy::ClientTrusted;
        state.roots.clear();
        assert!(!request.is_current(&state));
        state.roots.push(root);
        state.folder_generation += 1;
        assert!(!request.is_current(&state));
        let request = DiskOrigin::new(&state, &state.roots, true);
        state.workspace.root_generation += 1;
        assert!(!request.is_current(&state));
    }

    /// A delayed request's effect must be suppressed by client cancellation,
    /// folder removal, or trust revocation on the writer before delivery.
    #[tokio::test]
    async fn disk_request_cancellation_suppresses_delivery() {
        use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
        use serde_json::{Value, json};
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        enum Disk {}
        impl Request for Disk {
            type Params = Value;
            type Result = Value;
            const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/disk");
            const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
        }
        enum Revoke {}
        impl Request for Revoke {
            type Params = Value;
            type Result = Value;
            const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/revoke");
            const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
        }
        enum Fence {}
        impl Request for Fence {
            type Params = Value;
            type Result = Value;
            const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/fence");
            const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
        }

        for invalidation in ["cancel", "remove", "untrust"] {
            let folder = tempfile::tempdir().unwrap();
            let root = crate::uri::from_path(folder.path());
            let (entered, wait) = tokio::sync::oneshot::channel();
            let (release, blocked) = std::sync::mpsc::channel::<()>();
            let pending = parking_lot::Mutex::new(Some((entered, blocked)));
            let delivered = Arc::new(AtomicUsize::new(0));
            let effects = delivered.clone();
            let scheduler = vlie_common::scheduler::Scheduler::new(1, 1).unwrap();
            let mut wire = crate::guard::tests::Wire::serve_with_scheduler(scheduler, move |router| {
                router.request::<Disk, _>(move |state, _| {
                    let (entered, blocked) = pending.lock().take().unwrap();
                    let effects = effects.clone();
                    on_disk(state, &state.roots, move || {
                        entered.send(()).unwrap();
                        blocked.recv().unwrap();
                    }, move |_, ()| {
                        effects.fetch_add(1, Ordering::SeqCst);
                        Ok(Value::Null)
                    })
                }).request::<Revoke, _>(|state, revoke| {
                    if revoke == Value::Bool(true) {
                        state.client_trust = vlie_project::TrustPolicy::ClientUntrusted;
                    }
                    std::future::ready(Ok(Value::Null))
                }).request::<Fence, _>(|state, _| {
                    on_disk(state, &[], || (), |_, ()| Ok(Value::Null))
                });
            });
            wire.initialize_ready(json!({
                "rootUri": root.0,
                "capabilities": {},
                "initializationOptions": {"trusted": true},
                "trace": "messages"
            })).await;
            wire.send_request(1, "test/disk", json!(null)).await;
            tokio::time::timeout(std::time::Duration::from_secs(10), wait).await.unwrap().unwrap();
            match invalidation {
                "cancel" => {
                    wire.notify("$/cancelRequest", json!({"id": 1})).await;
                    assert_eq!(wire.response(1).await["error"]["code"], -32800);
                }
                "remove" => {
                    wire.notify("workspace/didChangeWorkspaceFolders", json!({
                        "event": {"added": [], "removed": [{"uri": root.0, "name": "root"}]}
                    })).await;
                    // Fence the notification without waiting for disk admission.
                    wire.send_request(2, "test/revoke", json!(null)).await;
                    assert_eq!(wire.response(2).await["result"], Value::Null);
                }
                _ => {
                    wire.send_request(2, "test/revoke", json!(true)).await;
                    assert_eq!(wire.response(2).await["result"], Value::Null);
                }
            }
            release.send(()).unwrap();
            if invalidation != "cancel" {
                assert_eq!(wire.response(1).await["error"]["code"], -32801, "{invalidation}");
            }
            // The one-permit scheduler cannot run this fence until the
            // delayed worker has exited.
            wire.send_request(3, "test/fence", json!(null)).await;
            assert_eq!(wire.response(3).await["result"], Value::Null);
            assert_eq!(delivered.load(Ordering::SeqCst), 0, "{invalidation}");
        }
    }

    /// REQ-9923: a job's panic is caught with its message, for the log, and
    /// a cancellation is told apart from it.
    #[test]
    fn a_panicking_job_is_caught_with_its_message() {
        assert!(matches!(run_job(|| 7), Run::Done(7)));
        let panicked = run_job(|| -> u8 { panic!("a broken job") });
        assert!(matches!(panicked, Run::Panicked(ref m) if m.contains("a broken job")));
        let cancelled = run_job(|| -> u8 {
            std::panic::resume_unwind(Box::new(salsa::Cancelled::PendingWrite))
        });
        assert!(matches!(cancelled, Run::Cancelled));
    }

    /// REQ-9923: a job's result counts only while no later job of its kind
    /// started, and kinds don't supersede each other.
    #[test]
    fn a_later_job_supersedes_an_earlier_one_of_its_kind() {
        let mut jobs = Jobs::default();
        let first = jobs.start("usage collection");
        let other = jobs.start("indexing");
        assert!(jobs.is_latest("usage collection", first));
        let second = jobs.start("usage collection");
        assert!(!jobs.is_latest("usage collection", first));
        assert!(jobs.is_latest("indexing", other));
        assert!(jobs.is_latest("usage collection", second));
    }

    /// REQ-9865, REQ-9923: a panicking disk job still delivers a terminal
    /// failure outcome to its handler rather than leaving callers waiting.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_panicking_disk_job_delivers_its_failure_outcome() {
        use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

        let (delivered, wait_delivered) = tokio::sync::oneshot::channel::<String>();
        let delivered = parking_lot::Mutex::new(Some(delivered));
        let (client_io, server_io) = tokio::io::duplex(1 << 16);
        let (server_read, server_write) = tokio::io::split(server_io);
        let (main_loop, socket) = async_lsp::MainLoop::new_server(|socket| {
            let filter = std::sync::Arc::new(crate::capabilities::CapabilityFilter::new());
            let client = crate::bridge::Client::new(socket, filter.clone());
            let mut router = Router::new(ServerState::new(client), filter);
            on_job::<Result<(), String>>(&mut router, move |_, outcome| {
                if let Err(message) = outcome
                    && let Some(tx) = delivered.lock().take()
                {
                    let _ = tx.send(message);
                }
            });
            router.event::<()>(|state, ()| {
                spawn_disk_job(
                    state,
                    "indexing",
                    || -> Result<(), String> { panic!("scan exploded") },
                    Err,
                );
                ControlFlow::Continue(())
            });
            router
        });
        let loop_task = tokio::spawn(async move {
            let _ = main_loop
                .run(
                    futures::io::BufReader::new(server_read.compat()),
                    server_write.compat_write(),
                )
                .await;
        });
        socket.emit(()).unwrap();
        let message = tokio::time::timeout(std::time::Duration::from_secs(10), wait_delivered)
            .await
            .expect("the panicking disk job delivered no terminal outcome")
            .unwrap();
        assert!(message.contains("scan exploded"), "{message}");
        drop(client_io);
        let _ = loop_task.await;
    }
}
