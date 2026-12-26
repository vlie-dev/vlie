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
use vlie_common::scheduler::{Lane, Scheduler};
use vlie_workspace::write::UnsavedBuffer;

use super::{SessionError, WorkspaceSharing};
use crate::router::Router;
use crate::server::{ServerState, WorkspaceData};

/// One handler turn, boxed to cross to the writer's thread: one allocation
/// for each protocol message or finite call, none within an analysis walk.
type Turn = Box<dyn FnOnce(&mut Option<WorkspaceData>) + Send>;

#[derive(Clone)]
struct BufferSnapshot {
    reader: vlie_vfs::DiskReader,
    texts: Vec<(u64, PathBuf, Arc<str>)>,
    /// How to name each attached connection to a user.
    sessions: FxHashMap<u64, String>,
    open: Vec<super::OpenBuffer>,
}

impl BufferSnapshot {
    /// Whether `text` differs from the file on disk, or can't be compared.
    fn differs(&self, path: &Path, text: &str) -> bool {
        match self.reader.read(path) {
            Ok(vlie_vfs::DiskRead::Loaded {
                hash, undecodable, ..
            }) => hash != vlie_common::ContentHash::of(text) || undecodable.is_some(),
            _ => true,
        }
    }
}

/// Owns the sole writable workspace data and receives serialized turns.
pub struct WorkspaceActor {
    turns: mpsc::Sender<Turn>,
    host: Option<Arc<crate::HostLink>>,
    scheduler: Option<Scheduler>,
    sharing: Option<WorkspaceSharing>,
    buffers: Arc<Mutex<Option<BufferSnapshot>>>,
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

    /// Start a daemon-hosted writer with one memory link for its database.
    ///
    /// # Errors
    /// Returns an error if its thread cannot start.
    pub fn hosted(link: Arc<crate::HostLink>) -> io::Result<Arc<Self>> {
        Self::start(Some(link), None)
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
            .stack_size(vlie_common::depth::stack_size())
            .spawn(move || {
                let mut workspace = None;
                while let Ok(turn) = receiver.recv() {
                    turn(&mut workspace);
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
        // The snapshot holds the latest change last, so it replaces the others.
        let mut chosen = BTreeMap::new();
        for (_, path, text) in &snapshot.texts {
            if snapshot.differs(path, text) {
                chosen.insert(path.clone(), text.clone());
            }
        }
        chosen.into_iter().collect()
    }

    /// Every connection's buffer that differs from disk, each with the
    /// session that holds it: what a writer on disk must not write under
    /// (`REQ-0650`).
    pub fn unsaved_overlays(&self) -> Vec<UnsavedBuffer> {
        let Some(snapshot) = self.buffers.lock().clone() else {
            return Vec::new();
        };
        snapshot
            .texts
            .iter()
            .filter(|(_, path, text)| snapshot.differs(path, text))
            .map(|(owner, path, _)| UnsavedBuffer {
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
    pub fn open_buffers(&self) -> Vec<super::OpenBuffer> {
        self.buffers
            .lock()
            .as_ref()
            .map_or_else(Vec::new, |snapshot| snapshot.open.clone())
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
        let context = vlie_common::context::current();
        let background = crate::priority::carry_background();
        // Connection teardown can arrive outside the transport's polling
        // scope. Its writer still uses the same process analysis pool.
        let scheduler = Scheduler::current().or_else(|| {
            self.scheduler
                .clone()
                .map(|scheduler| (scheduler, Lane::Interactive))
        });
        let tasks = vlie_common::context::carry_tasks();
        self.turns
            .send(Box::new(move |workspace| {
                let _background = background();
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
                let result = vlie_common::isolation::catch(AssertUnwindSafe(|| work(&mut router)));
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
                if let Some(workspace) = workspace.as_mut() {
                    *buffers.lock() = Some(BufferSnapshot {
                        reader: workspace.vfs.disk_reader(),
                        texts: workspace.overlays.snapshot(),
                        sessions: workspace.session_names(),
                        open: workspace.commit_buffers(),
                    });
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
pub(crate) struct SessionRouter {
    router: Arc<Mutex<Router<ServerState>>>,
    private: Option<Arc<WorkspaceActor>>,
}

impl SessionRouter {
    pub(crate) fn new(router: Router<ServerState>, private: Arc<WorkspaceActor>) -> Self {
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
        actor
            .turn(self.router.clone(), move |router| router.call(request))
            .unwrap_or_else(|error| {
                Box::pin(std::future::ready(Err(ResponseError::new(
                    ErrorCode::INTERNAL_ERROR,
                    error.to_string(),
                ))))
            })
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
