// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A workspace's serialized writer. Transport loops submit handler turns;
//! analysis workers use the snapshots prepared during those turns.

use std::collections::BTreeMap;
use std::io;
use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, resume_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::task::{Context, Poll};
use std::time::Duration;

use async_lsp::{AnyEvent, AnyNotification, AnyRequest, ErrorCode, LspService, ResponseError};
use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use tower::Service;
use vlie_runtime::scheduler::{Lane, Scheduler};
use vlie_workspace_writes::write::UnsavedBuffer;

use super::{SessionError, WorkspaceSharing};
use crate::router::Router;
use crate::server::{ServerState, WorkspaceData};

/// One handler turn, boxed to cross to the writer's thread: one allocation
/// for each protocol message or finite call, none within an analysis walk.
type Turn = Box<dyn FnOnce(&mut Option<WorkspaceData>, &mut Option<(u64, u64, u64)>) + Send>;

struct BufferSnapshot {
    reader: vlie_vfs::DiskReader,
    texts: Vec<(u64, PathBuf, Arc<str>, vlie_core::ContentHash)>,
    sessions: FxHashMap<u64, String>,
    open: Vec<vlie_lsp_editor_state::versioned_edits::OpenBuffer>,
    #[cfg(test)]
    disk_reads: std::sync::atomic::AtomicUsize,
}

impl BufferSnapshot {
    fn new(workspace: &WorkspaceData) -> Self {
        let sessions = workspace.session_names();
        let open = workspace.commit_buffers_named(&sessions);
        Self {
            reader: workspace.vfs.disk_reader(),
            texts: workspace.overlays.snapshot(),
            sessions,
            open,
            #[cfg(test)]
            disk_reads: Default::default(),
        }
    }

    /// Hash of the saved text, or `None` when it cannot be compared.
    fn saved_hash(&self, path: &Path) -> Option<vlie_core::ContentHash> {
        #[cfg(test)]
        self.disk_reads.fetch_add(1, Ordering::Relaxed);
        match self.reader.read(path) {
            Ok(vlie_vfs::DiskRead::Loaded {
                hash,
                undecodable: None,
                ..
            }) => Some(hash),
            _ => None,
        }
    }

    /// Each unsaved buffer across the connections, comparing a physical file
    /// with the saved text read once for this inspection.
    fn unsaved(&self) -> impl Iterator<Item = &(u64, PathBuf, Arc<str>, vlie_core::ContentHash)> {
        let mut saved = FxHashMap::default();
        self.texts.iter().filter(move |buffer| {
            let (_, path, _, content_hash) = *buffer;
            let hash = saved
                .entry(path.as_path())
                .or_insert_with(|| self.saved_hash(path));
            hash.is_none_or(|hash| hash != *content_hash)
        })
    }
}

/// Owns the sole writable workspace data and receives serialized turns.
pub struct WorkspaceActor {
    turns: mpsc::Sender<Turn>,
    host: Option<Arc<crate::HostLink>>,
    scheduler: Option<Scheduler>,
    sharing: Option<WorkspaceSharing>,
    buffers: Arc<Mutex<Option<Arc<BufferSnapshot>>>>,
    commits: Mutex<()>,
}

impl WorkspaceActor {
    /// Start a private workspace writer on an analysis-sized stack.
    ///
    /// # Errors
    /// Returns an error if its thread cannot start.
    pub fn new() -> io::Result<Arc<Self>> {
        Self::start(None, None)
    }

    /// Start a daemon-hosted writer wired to the daemon's content interner.
    ///
    /// # Errors
    /// Returns an error if its thread cannot start.
    pub fn hosted_with_sharing(
        link: Arc<crate::HostLink>,
        sharing: WorkspaceSharing,
    ) -> io::Result<Arc<Self>> {
        Self::start(Some(link), Some(sharing))
    }

    /// The memory link of this workspace, if daemon-hosted.
    pub fn host_link(&self) -> Option<Arc<crate::HostLink>> {
        self.host.clone()
    }

    fn start(
        host: Option<Arc<crate::HostLink>>,
        sharing: Option<WorkspaceSharing>,
    ) -> io::Result<Arc<Self>> {
        let (turns, receiver) = mpsc::channel::<Turn>();
        let sharing_for_thread = sharing.clone();
        std::thread::Builder::new()
            .name("vlie-workspace".into())
            .stack_size(vlie_runtime::depth::stack_size())
            .spawn(move || {
                let mut workspace = None;
                let mut last_snapshot = None;
                while let Ok(turn) = receiver.recv() {
                    turn(&mut workspace, &mut last_snapshot);
                }
                if let Some(mut workspace) = workspace {
                    use salsa::Database as _;
                    // Drop queued snapshots before cancelling claimed ones.
                    drop(std::mem::take(&mut workspace.snapshots));
                    workspace.db.trigger_cancellation();
                    let partitions: Vec<_> = workspace
                        .retentions
                        .drain(..)
                        .map(|retention| retention.partition())
                        .collect();
                    let roots = std::mem::take(&mut workspace.published_roots);
                    drop(workspace);
                    if let Some(sharing) = &sharing_for_thread {
                        for entry in roots {
                            (sharing.publish_sibling)(&entry.root, None);
                        }
                        for partition in partitions {
                            sharing.interner.prune(partition);
                        }
                    }
                }
            })?;
        Ok(Arc::new(Self {
            turns,
            host,
            scheduler: Scheduler::current().map(|(scheduler, _)| scheduler),
            sharing,
            buffers: Arc::default(),
            commits: Mutex::default(),
        }))
    }

    /// The chosen editor buffer of each file whose text on disk differs from
    /// it, in path order: of several, the one changed last.
    pub fn unsaved_buffers(&self) -> Vec<(PathBuf, Arc<str>)> {
        let Some(snapshot) = self.buffers.lock().clone() else {
            return Vec::new();
        };
        // The snapshot holds the latest change last, so it replaces the
        // others. Borrow its paths and texts until the choice is complete.
        let mut chosen = BTreeMap::new();
        for (_, path, text, _) in snapshot.unsaved() {
            chosen.insert(path, text);
        }
        chosen
            .into_iter()
            .map(|(path, text)| (path.clone(), text.clone()))
            .collect()
    }

    /// Every connection's buffer that differs from disk, each with the
    /// session that holds it: what a writer on disk must not write under
    /// (`REQ-0650`).
    pub fn unsaved_overlays(&self) -> Vec<UnsavedBuffer> {
        let Some(snapshot) = self.buffers.lock().clone() else {
            return Vec::new();
        };
        snapshot
            .unsaved()
            .map(|(owner, path, _, _)| UnsavedBuffer {
                path: path.clone(),
                session: snapshot
                    .sessions
                    .get(owner)
                    .cloned()
                    .unwrap_or_else(|| "a language server session".to_owned()),
            })
            .collect()
    }

    /// The latest published connection-owned buffer versions and text.
    pub fn open_buffers(&self) -> Vec<vlie_lsp_editor_state::versioned_edits::OpenBuffer> {
        let snapshot = self.buffers.lock().clone();
        snapshot.map_or_else(Vec::new, |snapshot| snapshot.open.clone())
    }

    /// Serialize split commits without occupying the workspace writer turn.
    /// A caller cancelled before admission receives no guard.
    pub fn admit_commit(&self, cancelled: &AtomicBool) -> Option<parking_lot::MutexGuard<'_, ()>> {
        while !cancelled.load(Ordering::Acquire) {
            if let Some(guard) = self.commits.try_lock_for(Duration::from_millis(10)) {
                return (!cancelled.load(Ordering::Acquire)).then_some(guard);
            }
        }
        None
    }

    fn turn<R: Send + 'static>(
        &self,
        router: Arc<Mutex<Router<ServerState>>>,
        work: impl FnOnce(&mut Router<ServerState>) -> R + Send + 'static,
    ) -> Result<R, SessionError> {
        let (sender, receiver) = mpsc::sync_channel(1);
        let buffers = self.buffers.clone();
        let host = self.host.clone();
        let sharing = self.sharing.clone();
        let runtime = tokio::runtime::Handle::try_current().ok();
        let context = vlie_runtime::context::current();
        let background = vlie_lsp_scheduling::priority::carry_background();
        let cancellation = crate::concurrency::request_cancellation();
        // Connection teardown can arrive outside the transport's polling
        // scope. Its writer still uses the same process analysis pool.
        let scheduler = Scheduler::current().or_else(|| {
            self.scheduler
                .clone()
                .map(|scheduler| (scheduler, Lane::Interactive))
        });
        let tasks = vlie_runtime::context::carry_tasks();
        self.turns
            .send(Box::new(move |workspace, last_snapshot| {
                let _background = background();
                let _request = crate::concurrency::enter_request(cancellation);
                let _scheduler = scheduler.map(|(scheduler, lane)| scheduler.enter(lane));
                let _tasks = tasks();
                let _runtime = runtime.as_ref().map(tokio::runtime::Handle::enter);
                let _context = context.map(|context| context.enter());
                let mut router = router.lock();
                let mut parked = workspace.take();
                if let Some(data) = parked.as_mut() {
                    std::mem::swap(data, &mut router.state_mut().workspace);
                }
                if router.state().workspace.host.is_none()
                    && let Some(host) = host
                {
                    router.state_mut().join_host(host);
                }
                if router.state().workspace.sharing.is_none()
                    && let Some(sharing) = sharing
                {
                    router.state_mut().workspace.sharing = Some(sharing);
                }
                router.state_mut().register_connection();
                router.state_mut().remap_open_documents();
                let before = router.state().workspace.db.availability();
                let mutations = router.state().workspace.db_mutations;
                // The data is returned to the writer before forwarding the
                // unwind to the transport's isolation boundary.
                let result = vlie_runtime::isolation::catch(AssertUnwindSafe(|| work(&mut router)));
                if result.is_ok() {
                    router.state_mut().notify_peers(before, mutations);
                }
                *workspace = Some(match parked {
                    Some(mut data) => {
                        std::mem::swap(&mut data, &mut router.state_mut().workspace);
                        data
                    }
                    None => std::mem::take(&mut router.state_mut().workspace),
                });
                if let Some(workspace) = workspace.as_ref() {
                    let version = (
                        workspace.overlays.sequence(),
                        workspace.clients_generation,
                        workspace.rebuilds.reloads(),
                    );
                    if *last_snapshot != Some(version) {
                        let snapshot = Arc::new(BufferSnapshot::new(workspace));
                        *buffers.lock() = Some(snapshot);
                        *last_snapshot = Some(version);
                    }
                }
                drop(sender.send(result));
            }))
            .map_err(|_| SessionError::Closed)?;
        receiver
            .recv()
            .map_err(|_| SessionError::Closed)
            .map(|result| result.unwrap_or_else(|panic| resume_unwind(panic)))
    }
}

/// Transport-facing service. The middleware and request futures stay with
/// the connection; the handler turns run on the workspace writer.
pub struct SessionRouter {
    router: Arc<Mutex<Router<ServerState>>>,
    private: Option<Arc<WorkspaceActor>>,
}

impl SessionRouter {
    pub fn new(router: Router<ServerState>, private: Arc<WorkspaceActor>) -> Self {
        let private = if router.state().session_endpoint.is_none() {
            Some(private)
        } else {
            None
        };
        Self {
            router: Arc::new(Mutex::new(router)),
            private,
        }
    }

    fn actor(&self) -> Option<Arc<WorkspaceActor>> {
        self.private.clone().or_else(|| {
            self.router
                .lock()
                .state()
                .session_endpoint
                .as_ref()
                .and_then(|endpoint| endpoint.attached_actor())
        })
    }
}

type ResponseFuture = <Router<ServerState> as Service<AnyRequest>>::Future;

/// The writer admits the whole handler only once the file-operation
/// notification preceding it has settled. A handler can read file ids and
/// URIs synchronously, before it asks the executor for a snapshot.
enum Dispatch {
    Ready(ResponseFuture),
    Waiting(crate::disk_sync::OperationWait, AnyRequest),
}

fn dispatch(
    router: &mut Router<ServerState>,
    request: AnyRequest,
    background: Option<Arc<tokio::sync::Semaphore>>,
) -> Dispatch {
    if let Some(wait) = router
        .state()
        .workspace
        .membership
        .wait_for_file_operations()
    {
        return Dispatch::Waiting(wait, request);
    }
    let response = if let Some(pool) = background {
        vlie_lsp_scheduling::priority::background_call(pool, || router.call(request))
    } else {
        router.call(request)
    };
    Dispatch::Ready(response)
}

fn closed(error: &SessionError) -> ResponseError {
    ResponseError::new(ErrorCode::INTERNAL_ERROR, error.to_string())
}

impl Service<AnyRequest> for SessionRouter {
    type Response = serde_json::Value;
    type Error = ResponseError;
    type Future = <Router<ServerState> as Service<AnyRequest>>::Future;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: AnyRequest) -> Self::Future {
        // Initialize establishes the root identity before the daemon can
        // select the shared writer. It performs no workspace analysis.
        let Some(actor) = self.actor() else {
            return self.router.lock().call(request);
        };
        match actor.turn(self.router.clone(), move |router| {
            dispatch(router, request, None)
        }) {
            Ok(Dispatch::Ready(response)) => response,
            Ok(Dispatch::Waiting(wait, request)) => {
                // Claim the pool from the original middleware before it can
                // acquire a permit for this waiting request. Dispatch it
                // through the normal permit scope after the disk stage.
                let background = vlie_lsp_scheduling::priority::claim_background_pool();
                let cancellation = crate::concurrency::request_cancellation();
                let router = self.router.clone();
                Box::pin(async move {
                    let mut next = Dispatch::Waiting(wait, request);
                    loop {
                        match next {
                            Dispatch::Ready(response) => return response.await,
                            Dispatch::Waiting(wait, request) => {
                                wait.ready().await?;
                                // A folder change may have attached this
                                // connection to another workspace writer.
                                if router.lock().state().session_endpoint.as_ref().is_some_and(
                                    |endpoint| {
                                        endpoint
                                            .attached_actor()
                                            .is_none_or(|current| !Arc::ptr_eq(&current, &actor))
                                    },
                                ) {
                                    return Err(ResponseError::new(
                                        ErrorCode::CONTENT_MODIFIED,
                                        "workspace changed during file operations; retry the request",
                                    ));
                                }
                                let pool = background.clone();
                                let _request =
                                    crate::concurrency::enter_request(cancellation.clone());
                                next = actor
                                    .turn(router.clone(), move |router| {
                                        dispatch(router, request, pool)
                                    })
                                    .map_err(|error| closed(&error))?;
                            }
                        }
                    }
                })
            }
            Err(error) => Box::pin(std::future::ready(Err(closed(&error)))),
        }
    }
}

impl LspService for SessionRouter {
    fn notify(&mut self, notification: AnyNotification) -> ControlFlow<async_lsp::Result<()>> {
        let Some(actor) = self.actor() else {
            return self.router.lock().notify(notification);
        };
        actor
            .turn(self.router.clone(), move |router| {
                router.notify(notification)
            })
            .unwrap_or(ControlFlow::Break(Ok(())))
    }

    fn emit(&mut self, event: AnyEvent) -> ControlFlow<async_lsp::Result<()>> {
        let Some(actor) = self.actor() else {
            return self.router.lock().emit(event);
        };
        actor
            .turn(self.router.clone(), move |router| router.emit(event))
            .unwrap_or(ControlFlow::Break(Ok(())))
    }
}

impl Drop for SessionRouter {
    fn drop(&mut self) {
        if let Some(actor) = self.actor() {
            let _ = actor.turn(self.router.clone(), |router| {
                router.state_mut().disconnect_connection();
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One disk read suffices for all owners of a physical file. Its most
    /// recent unsaved editor wins over an even later saved buffer.
    #[test]
    fn inspecting_unsaved_buffers_reads_each_physical_file_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("A.java");
        std::fs::write(&path, "saved").unwrap();
        let mut state = ServerState::for_test();
        for text in ["older", "newer", "saved"] {
            let mut connection = ServerState::for_test();
            std::mem::swap(&mut state.workspace, &mut connection.workspace);
            connection.register_connection();
            connection.workspace.overlays.set(
                connection.connection_id,
                path.clone(),
                text.into(),
                vlie_lsp_editor_state::overlays::Document {
                    uri: crate::uri::from_path(&path),
                    version: 1,
                    encoding: connection.encoding,
                },
            );
            std::mem::swap(&mut state.workspace, &mut connection.workspace);
        }
        let snapshot = Arc::new(BufferSnapshot::new(&state.workspace));
        let actor = WorkspaceActor::new().unwrap();
        *actor.buffers.lock() = Some(snapshot.clone());
        assert_eq!(
            actor.unsaved_buffers(),
            [(path.clone(), Arc::from("newer"))]
        );
        assert_eq!(snapshot.disk_reads.load(Ordering::Relaxed), 1);
        let overlays = actor.unsaved_overlays();
        assert_eq!(overlays.len(), 2);
        assert!(overlays.iter().all(|buffer| buffer.path == path));
        assert_eq!(snapshot.disk_reads.load(Ordering::Relaxed), 2);
    }

    #[tokio::test]
    async fn a_closed_writer_answers_the_request_with_an_error() {
        let mut actor = WorkspaceActor::new().unwrap();
        let (turns, receiver) = mpsc::channel();
        drop(receiver);
        Arc::get_mut(&mut actor).unwrap().turns = turns;

        let state = ServerState::for_test();
        let filter = state.client().filter().clone();
        let mut router = SessionRouter::new(Router::new(state, filter), actor);
        let request = serde_json::from_value(serde_json::json!({
            "id": 1, "method": "shutdown", "params": null
        }))
        .unwrap();
        let error = router.call(request).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::INTERNAL_ERROR);
        assert_eq!(error.message, "the editor workspace closed");
    }

    #[tokio::test]
    async fn a_file_operation_barrier_defers_the_whole_handler() {
        let state = ServerState::for_test();
        let filter = state.client().filter().clone();
        let mut router = Router::new(state, filter);
        let called = Arc::new(AtomicBool::new(false));
        let ran = called.clone();
        router.request::<gen_lsp_types::ShutdownRequest, _>(move |_, ()| {
            ran.store(true, Ordering::Release);
            std::future::ready(Ok(()))
        });
        let request = || {
            serde_json::from_value(serde_json::json!({
                "id": 1, "method": "shutdown", "params": null
            }))
            .unwrap()
        };

        router
            .state_mut()
            .workspace
            .membership
            .begin_file_operations();
        let Dispatch::Waiting(wait, request) = dispatch(&mut router, request(), None) else {
            panic!("the handler must wait for the file operation");
        };
        assert!(!called.load(Ordering::Acquire));
        crate::disk_sync::sync_paths(router.state_mut(), std::iter::empty());
        wait.ready().await.unwrap();
        let Dispatch::Ready(response) = dispatch(&mut router, request, None) else {
            panic!("the completed operation must release the request");
        };
        response.await.unwrap();
        assert!(called.load(Ordering::Acquire));

        router
            .state_mut()
            .workspace
            .membership
            .begin_file_operations();
        let wait = router
            .state()
            .workspace
            .membership
            .wait_for_file_operations()
            .unwrap();
        router.state_mut().workspace.membership.forget();
        assert!(
            wait.ready().await.is_err(),
            "reload must release waiting requests"
        );
    }

    #[test]
    fn commit_admission_serializes_and_honors_cancellation() {
        let actor = WorkspaceActor::new().unwrap();
        let cancelled = AtomicBool::new(false);
        let admitted = actor.admit_commit(&cancelled).unwrap();
        assert!(actor.commits.try_lock().is_none());
        cancelled.store(true, Ordering::Release);
        assert!(actor.admit_commit(&cancelled).is_none());
        drop(admitted);
        cancelled.store(false, Ordering::Release);
        assert!(actor.admit_commit(&cancelled).is_some());
    }
}
