// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the daemon's own process is, and so which calls it can answer itself:
//! those that would run the same in a process of their own (`REQ-0768`).

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Instant, SystemTime};

use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use vlie::daemon::{Call, Control, ControlReply, Outcome, SessionInfo, SessionKind, Status};
use vlie_common::scheduler::Lane;
use vlie_lsp::HostLink;
use vlie_lsp::session::FoldersRefused;
use vlied::WorkspaceSession;

use super::call::outcome_status;
use super::trace::RequestTrace;

/// The most bytes of unsaved buffers one reply carries: below the transport's
/// frame limit of 8 MiB, with room for the lengths around each.
const MAX_BUFFER_BYTES: usize = 7 * 1024 * 1024;

/// The variables a session takes a path from as it stands, so a relative one
/// means a place under the client's working directory. `PATH` holds several.
/// The others that name directories count as unset when they are relative.
const PATH_VARIABLES: &[&str] = &[
    "GRADLE_USER_HOME",
    "HOME",
    "JAVA_HOME",
    "KOTLIN_HOME",
    "KOTLIN_STDLIB",
    "PATH",
    "TEMP",
    "TMP",
    "TMPDIR",
    "USERPROFILE",
    "XDG_CONFIG_HOME",
];

/// The filesystem identity that keys a daemon workspace session.
#[derive(PartialEq, Eq, Hash)]
pub(super) struct CanonicalRoot(PathBuf);

impl CanonicalRoot {
    /// Resolve a root, including symlink aliases, before indexing it.
    pub(super) fn new(path: &Path) -> std::io::Result<Self> {
        path.canonicalize().map(Self)
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

/// A language server's root snapshot, owned by its server state.
pub(super) type LspRoots = Arc<vlie_lsp::session::SessionEndpoint>;

/// A trusted automatic sync that can invoke build tools needs a process
/// group of its own for cancellation.
pub(super) fn needs_worker_for_sync(root: &Path) -> bool {
    if !vlie_project::is_workspace_trusted(root) {
        return false;
    }
    let model = vlie_project::sync::inspect_model(root);
    matches!(
        model.freshness,
        Some(vlie_project::sync::Freshness::Stale { .. })
    ) || (matches!(model.model, Ok(None)) && vlie_project::detect_project(root).is_some())
}

/// The one writer that `editor` and the editors of `slots` have, or `None`
/// when none of them has one yet. Fails when they have more than one.
fn writer_of(
    editor: &LspRoots,
    slots: &[Arc<WorkspaceSlot>],
) -> Result<Option<Arc<vlie_lsp::session::WorkspaceActor>>, ()> {
    let mut writers = editor.attached_actor().into_iter().chain(
        slots
            .iter()
            .filter_map(|slot| slot.editor()?.attached_actor()),
    );
    let first = writers.next();
    match &first {
        Some(one) if writers.any(|other| !Arc::ptr_eq(one, &other)) => Err(()),
        _ => Ok(first),
    }
}

/// What the daemon's process was started as.
pub(super) struct DaemonHost {
    /// The `--listen` address, as it prints.
    pub(super) listens_at: Option<String>,
    pub(super) scheduler: vlie_common::scheduler::Scheduler,
    pub(super) stopping: tokio::sync::watch::Sender<bool>,
    /// Set once the system has warned of memory pressure.
    pub(super) pressed: tokio::sync::watch::Sender<bool>,
    clients: AtomicUsize,
    /// Number of editor reconnect calls admitted during this daemon lifetime.
    reconnects: AtomicUsize,
    started: Instant,
    workspaces: Arc<Mutex<FxHashMap<CanonicalRoot, Arc<WorkspaceSlot>>>>,
    lsp: Arc<Mutex<Vec<Weak<HostLink>>>>,
    launch: Launch,
    /// What the log had to say about the environment's filter. A session here
    /// has the same environment, and its client is to hear of it too.
    log_notice: Option<String>,
    /// The log file, or `None` for a daemon that logs to its terminal.
    pub(super) log: Option<PathBuf>,
}

impl DaemonHost {
    /// Reads this process's own state. Call it before another thread starts,
    /// as [`vlie::daemon::umask`] asks.
    pub(super) fn of_this_process(log_notice: Option<String>) -> std::io::Result<Self> {
        let launch = Launch {
            engine: std::env::current_exe()
                .ok()
                .and_then(|path| EngineFile::read(&path)),
            // A call never carries the token, so the daemon's own mustn't
            // keep it from matching.
            environment: std::env::vars_os()
                .filter(|(name, _)| name != vlie::daemon::TOKEN_VAR)
                .collect(),
            umask: vlie::daemon::umask(),
        };
        let scheduler = vlie_lsp::priority::scheduler(vlie_analysis::Jobs::auto())?;
        Ok(Self {
            scheduler,
            stopping: tokio::sync::watch::channel(false).0,
            pressed: tokio::sync::watch::channel(false).0,
            clients: AtomicUsize::new(0),
            reconnects: AtomicUsize::new(0),
            started: Instant::now(),
            workspaces: Arc::default(),
            lsp: Arc::default(),
            launch,
            log_notice,
            log: None,
            listens_at: None,
        })
    }

    /// `call` as this daemon runs one that came to its `--listen` address. The
    /// client's engine, environment and umask mean nothing here, so it gets
    /// the daemon's, in the client's working directory.
    pub(super) fn localize(&self, call: Call) -> Result<Call, String> {
        let directory = Path::new(&call.directory);
        if !directory.is_absolute() || !directory.is_dir() {
            return Err(format!(
                "the working directory {} doesn't exist where the daemon runs",
                directory.display()
            ));
        }
        let engine = self.launch.engine.as_ref();
        let engine = engine.ok_or("the daemon can't find its own engine")?;
        let environment = self.launch.environment.iter();
        Ok(Call {
            engine: engine.path.clone().into_os_string(),
            environment: environment
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect(),
            umask: self.launch.umask,
            ..call
        })
    }

    /// Whether this process does for `call` what the engine beside its client
    /// would.
    pub(super) fn matches(&self, call: &Call) -> bool {
        self.launch.serves(&Launch {
            engine: EngineFile::read(Path::new(&call.engine)),
            environment: call.environment.iter().cloned().collect(),
            umask: call.umask,
        })
    }

    /// One session per canonical root, with a lock held only for work on that root.
    pub(super) fn workspace(&self, root: CanonicalRoot) -> Arc<WorkspaceSlot> {
        // The map contains only session handles; no workspace code runs under its lock.
        self.workspaces.lock().entry(root).or_default().clone()
    }

    /// Record the admission of a reconnecting editor.
    pub(super) fn record_reconnect(&self) {
        self.reconnects.fetch_add(1, Ordering::Relaxed);
    }

    /// Count a connection until its handler exits.
    pub(super) fn connected(&self) -> Connected<'_> {
        self.clients.fetch_add(1, Ordering::Relaxed);
        Connected(self)
    }

    #[cfg(test)]
    pub(super) fn lsp_link(&self) -> Arc<HostLink> {
        Self::track_link(&self.lsp)
    }

    fn track_link(registry: &Mutex<Vec<Weak<HostLink>>>) -> Arc<HostLink> {
        let link = Arc::<HostLink>::default();
        let mut sessions = registry.lock();
        sessions.retain(|session| session.strong_count() > 0);
        sessions.push(Arc::downgrade(&link));
        link
    }

    /// The live editor sessions.
    pub(super) fn editors(&self) -> Vec<Arc<HostLink>> {
        self.lsp.lock().iter().filter_map(Weak::upgrade).collect()
    }

    /// Every retained command session.
    pub(super) fn slots(&self) -> Vec<Arc<WorkspaceSlot>> {
        self.workspaces.lock().values().cloned().collect()
    }

    /// Register an editor endpoint in the same canonical root slots used
    /// for finite calls, as its workspace folders come and go.
    pub(super) fn lsp_roots(&self) -> (LspRoots, Arc<Mutex<Vec<PathBuf>>>) {
        let workspaces = self.workspaces.clone();
        let lsp = self.lsp.clone();
        let tracked = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
        let tracked_cb = Arc::clone(&tracked);
        let endpoint = vlie_lsp::session::SessionEndpoint::new(move |editor, added, removed| {
            let (slots, actor) = {
                // Held until every slot lists the editor and the editor has
                // its writer, so no other attachment sees half of one.
                let mut workspaces = workspaces.lock();
                let slots: Vec<_> = added
                    .iter()
                    .map(|root| {
                        workspaces
                            .entry(CanonicalRoot(root.clone()))
                            .or_default()
                            .clone()
                    })
                    .collect();
                let actor = writer_of(editor, &slots).map_err(|()| FoldersRefused {
                    folders: added.to_vec(),
                })?;
                for root in removed {
                    if let Some(slot) = workspaces.get(&CanonicalRoot(root.clone())) {
                        slot.editors
                            .lock()
                            .retain(|endpoint| !endpoint.ptr_eq(&Arc::downgrade(editor)));
                    }
                }
                let actor = actor.or_else(|| {
                    vlie_lsp::session::WorkspaceActor::hosted(Self::track_link(&lsp))
                        .inspect_err(|error| {
                            tracing::warn!(%error, "could not start workspace writer");
                        })
                        .ok()
                });
                if let Some(actor) = &actor {
                    editor.set_actor(actor.clone());
                    for slot in &slots {
                        slot.editors.lock().push(Arc::downgrade(editor));
                    }
                }
                (slots, actor)
            };
            if actor.is_some() {
                for slot in slots {
                    // Attachment must never wait on a command that is itself
                    // waiting for an editor turn.
                    if let Some(mut session) = slot.session.try_lock() {
                        *session = WorkspaceSession::retained();
                        *slot.metrics.lock() = SessionMetrics::default();
                    }
                }
            }
            {
                let mut current = tracked_cb.lock();
                current.retain(|root| !removed.contains(root));
                for root in added {
                    if !current.contains(root) {
                        current.push(root.clone());
                    }
                }
            }
            Ok(())
        });
        (endpoint, tracked)
    }

    fn sessions(&self) -> Vec<SessionInfo> {
        let slots: Vec<_> = self
            .workspaces
            .lock()
            .iter()
            .map(|(root, slot)| (root.path().to_path_buf(), Arc::clone(slot)))
            .collect();
        let mut sessions: Vec<_> = slots
            .into_iter()
            .filter_map(|(root, slot)| {
                if let Some(editor) = slot.editor() {
                    let memory_bytes = editor
                        .attached_actor()
                        .and_then(|actor| actor.host_link())
                        .and_then(|link| link.memo_bytes());
                    return Some(SessionInfo {
                        root: root.to_string_lossy().into_owned(),
                        kind: SessionKind::Lsp,
                        busy: true,
                        hibernated: false,
                        files: None,
                        memory_bytes,
                    });
                }
                let busy = slot.try_with(|session| slot.record(session)).is_none();
                let metrics = *slot.metrics.lock();
                (busy || metrics.loaded || metrics.hibernated).then(|| SessionInfo {
                    root: root.to_string_lossy().into_owned(),
                    kind: SessionKind::Check,
                    busy,
                    hibernated: !busy && metrics.hibernated,
                    files: metrics.files,
                    memory_bytes: metrics.memory_bytes,
                })
            })
            .collect();
        sessions.sort_by(|a, b| a.root.cmp(&b.root));
        sessions
    }

    /// The workspaces this daemon holds, as a record lists them.
    pub(super) fn held_workspaces(&self) -> String {
        let mut roots: Vec<_> = self.sessions().into_iter().map(|s| s.root).collect();
        roots.dedup();
        if roots.is_empty() {
            "none".to_owned()
        } else {
            roots.join(", ")
        }
    }

    /// Execute an authenticated local administration request.
    pub(super) async fn control(self: &Arc<Self>, request: Control) -> ControlReply {
        match request {
            Control::Status => tokio::task::block_in_place(|| {
                ControlReply::Status(Status {
                    pid: std::process::id(),
                    uptime_secs: self.started.elapsed().as_secs(),
                    rss_bytes: vlie_common::memory::current_rss(),
                    stub_memo_size: vlie_stubs::stub_memo_size(),
                    sessions: self.sessions(),
                    connected_clients: self.clients.load(Ordering::Relaxed),
                    log: self.log.as_ref().map(|log| log.clone().into_os_string()),
                    reconnects: self.reconnects.load(Ordering::Relaxed),
                })
            }),
            Control::List => tokio::task::block_in_place(|| ControlReply::List(self.sessions())),
            Control::BufferPaths { process, root } => tokio::task::block_in_place(|| {
                if process != std::process::id() {
                    return ControlReply::Error("worker belongs to another daemon".into());
                }
                let Ok(root) = CanonicalRoot::new(Path::new(&root)) else {
                    return ControlReply::BufferPaths(Vec::new());
                };
                let slot = self.workspaces.lock().get(&root).cloned();
                let paths = slot
                    .and_then(|slot| slot.editor())
                    .map_or_else(Vec::new, |editor| {
                        editor
                            .unsaved_paths()
                            .into_iter()
                            .filter(|path| path.starts_with(root.path()))
                            .map(PathBuf::into_os_string)
                            .collect()
                    });
                ControlReply::BufferPaths(paths)
            }),
            Control::EditorBuffers { process, root } => tokio::task::block_in_place(|| {
                if process != std::process::id() {
                    return ControlReply::Error("worker belongs to another daemon".into());
                }
                let Ok(root) = CanonicalRoot::new(Path::new(&root)) else {
                    return ControlReply::EditorBuffers(Vec::new());
                };
                let slot = self.workspaces.lock().get(&root).cloned();
                let buffers: Vec<_> = slot
                    .and_then(|slot| slot.editor())
                    .map_or_else(Vec::new, |editor| editor.unsaved_buffers())
                    .into_iter()
                    .filter(|(path, _)| path.starts_with(root.path()))
                    .map(|(path, text)| (path.into_os_string(), text.to_string()))
                    .collect();
                // One frame holds the reply.
                let bytes: usize = buffers
                    .iter()
                    .map(|(path, text)| path.len() + text.len())
                    .sum();
                if bytes > MAX_BUFFER_BYTES {
                    return ControlReply::Error(format!(
                        "the unsaved buffers are over {MAX_BUFFER_BYTES} bytes"
                    ));
                }
                ControlReply::EditorBuffers(buffers)
            }),
            Control::Evict(path) => {
                let path = PathBuf::from(path);
                if !path.is_absolute() {
                    return ControlReply::Error("workspace root must be absolute".into());
                }
                let root = match CanonicalRoot::new(&path) {
                    Ok(root) => root,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        CanonicalRoot(path)
                    }
                    Err(error) => return ControlReply::Error(error.to_string()),
                };
                let slot = self.workspaces.lock().get(&root).cloned();
                if let Some(slot) = slot {
                    let root_guard = slot.admission.clone().lock_owned().await;
                    let host = self.clone();
                    if self
                        .maintenance(move || {
                            let _root = root_guard;
                            *slot.session.lock() = WorkspaceSession::retained();
                            *slot.metrics.lock() = SessionMetrics::default();
                            let mut workspaces = host.workspaces.lock();
                            if slot.editor().is_none()
                                && Arc::strong_count(&slot) == 2
                                && workspaces
                                    .get(&root)
                                    .is_some_and(|current| Arc::ptr_eq(current, &slot))
                            {
                                workspaces.remove(&root);
                            }
                        })
                        .await
                        .is_err()
                    {
                        return ControlReply::Error("maintenance failed".into());
                    }
                }
                self.scheduler.purge_workers();
                vlie_common::memory::purge();
                ControlReply::Done
            }
            Control::Serves(address) => {
                ControlReply::Serves(self.listens_at.as_ref() == Some(&address))
            }
            Control::Stop => {
                self.stopping.send_replace(true);
                ControlReply::Done
            }
            Control::Gc => {
                let slots: Vec<_> = self.workspaces.lock().values().cloned().collect();
                for slot in slots {
                    // Waiting for a root consumes neither permit nor worker.
                    let root_guard = slot.admission.clone().lock_owned().await;
                    if self
                        .maintenance(move || {
                            let _root = root_guard;
                            let mut session = slot.session.lock();
                            session.compact();
                            slot.record(&mut session);
                        })
                        .await
                        .is_err()
                    {
                        return ControlReply::Error("maintenance failed".into());
                    }
                }
                let Ok(errors) = self
                    .maintenance(|| {
                        vlie_stubs::drain_stub_cache();
                        vlie_stubs::clear_stub_memo();
                        vlie_store::Store::compact_open_stores()
                    })
                    .await
                else {
                    return ControlReply::Error("maintenance failed".into());
                };
                self.scheduler.purge_workers();
                vlie_common::memory::purge();
                if errors.is_empty() {
                    ControlReply::Done
                } else {
                    ControlReply::Error(
                        errors
                            .into_iter()
                            .map(|error| error.to_string())
                            .collect::<Vec<_>>()
                            .join("\n"),
                    )
                }
            }
            Control::Trace { .. } => {
                ControlReply::Error("trace control must be handled on an active connection".into())
            }
        }
    }

    async fn maintenance<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, ()> {
        let (pool, _) = self.scheduler.background();
        let permit = pool.acquire_owned().await.map_err(|_| ())?;
        self.scheduler
            .submit(Lane::Background, move || {
                let _permit = permit;
                work()
            })
            .await
            .map_err(|_| ())?
            .map_err(|_| ())
    }

    pub(super) fn log_notice(&self) -> Option<&str> {
        self.log_notice.as_deref()
    }
}

/// Counts one connection while it is alive.
pub(super) struct Connected<'a>(&'a DaemonHost);

impl Drop for Connected<'_> {
    fn drop(&mut self) {
        self.0.clients.fetch_sub(1, Ordering::Relaxed);
    }
}

/// A serialized workspace, including the recovery boundary for every call.
pub(super) struct WorkspaceSlot {
    // Hold session before metrics. The host map and editor registry are
    // never held while waiting for a session lock or writer turn.
    session: Mutex<WorkspaceSession>,
    metrics: Mutex<SessionMetrics>,
    /// The editors that serve this root, all with one writer.
    editors: Mutex<Vec<Weak<vlie_lsp::session::SessionEndpoint>>>,
    /// Wait for the previous call on this root before taking a lane permit.
    pub(super) admission: Arc<tokio::sync::Mutex<()>>,
}

#[derive(Copy, Clone)]
struct SessionMetrics {
    files: Option<usize>,
    /// The estimate of the session's memory: the lower bound of its retained
    /// memo bytes.
    memory_bytes: Option<usize>,
    loaded: bool,
    hibernated: bool,
    /// Whether the memos were swept since the last call.
    swept: bool,
    /// Whether a call has ended since the estimate was taken.
    unmeasured: bool,
    last_used: Instant,
}

impl Default for SessionMetrics {
    fn default() -> Self {
        Self {
            files: None,
            memory_bytes: None,
            loaded: false,
            hibernated: false,
            swept: false,
            unmeasured: false,
            last_used: Instant::now(),
        }
    }
}

impl Default for WorkspaceSlot {
    fn default() -> Self {
        Self {
            session: Mutex::new(WorkspaceSession::retained()),
            metrics: Mutex::default(),
            editors: Mutex::default(),
            admission: Arc::default(),
        }
    }
}

impl WorkspaceSlot {
    fn editor(&self) -> Option<LspRoots> {
        self.editors.lock().iter().find_map(Weak::upgrade)
    }

    #[cfg(test)]
    pub(super) fn run<T>(
        &self,
        cancellation: &vlied::CallCancellation,
        work: impl FnOnce(&mut WorkspaceSession) -> T,
    ) -> std::thread::Result<Option<T>> {
        let mut workspace = loop {
            if cancellation.is_cancelled() {
                return Ok(None);
            }
            if let Some(workspace) = self
                .session
                .try_lock_for(std::time::Duration::from_millis(10))
            {
                break workspace;
            }
        };
        // Any panicked session is replaced before its lock is released, so
        // no caller can observe the partially modified captured state.
        let editor = self.editor();
        let was_attached = editor.is_some();
        workspace.set_editor(editor);
        let answer = vlie_common::isolation::catch(AssertUnwindSafe(|| work(&mut workspace)));
        workspace.set_editor(None);
        if answer.is_err() || (!was_attached && self.editor().is_some()) {
            // An editor may have attached while a command held the lock.
            // Release that command revision once its admitted call ends.
            *workspace = WorkspaceSession::retained();
        }
        let mut metrics = self.metrics.lock();
        metrics.loaded = workspace.is_loaded();
        metrics.hibernated = workspace.is_hibernated();
        metrics.files = workspace.is_loaded().then(|| workspace.file_count());
        if !workspace.is_loaded() {
            metrics.memory_bytes = None;
        }
        metrics.swept = false;
        metrics.unmeasured = workspace.is_loaded();
        metrics.last_used = Instant::now();
        answer.map(Some)
    }

    pub(super) fn run_traced(
        &self,
        cancellation: &vlied::CallCancellation,
        trace: Option<&RequestTrace>,
        is_check: bool,
        work: impl FnOnce(&mut WorkspaceSession) -> Outcome,
    ) -> std::thread::Result<Option<Outcome>> {
        let mut workspace = loop {
            if cancellation.is_cancelled() {
                return Ok(None);
            }
            if let Some(workspace) = self
                .session
                .try_lock_for(std::time::Duration::from_millis(10))
            {
                break workspace;
            }
        };
        // Any panicked session is replaced before its lock is released, so
        // no caller can observe the partially modified captured state.
        if let Some(trace) = trace {
            trace.begin_phase("work", Some("check"), None);
        }
        let editor = self.editor();
        let was_attached = editor.is_some();
        workspace.set_editor(editor);
        let answer = vlie_common::isolation::catch(AssertUnwindSafe(|| work(&mut workspace)));
        workspace.set_editor(None);
        let work_status = match &answer {
            Ok(outcome) => outcome_status(outcome, cancellation.is_cancelled(), is_check),
            Err(_) => {
                if cancellation.is_cancelled() {
                    "cancelled"
                } else {
                    "failed"
                }
            }
        };
        if answer.is_err() || (!was_attached && self.editor().is_some()) {
            *workspace = WorkspaceSession::retained();
        }
        if let Some(trace) = trace {
            trace.end_phase(work_status);
        }
        let mut metrics = self.metrics.lock();
        metrics.loaded = workspace.is_loaded();
        metrics.hibernated = workspace.is_hibernated();
        metrics.files = workspace.is_loaded().then(|| workspace.file_count());
        if !workspace.is_loaded() {
            metrics.memory_bytes = None;
        }
        metrics.swept = false;
        metrics.unmeasured = workspace.is_loaded();
        metrics.last_used = Instant::now();
        answer.map(Some)
    }

    /// Do `work` on the session unless a call holds it.
    pub(super) fn try_with<T>(&self, work: impl FnOnce(&mut WorkspaceSession) -> T) -> Option<T> {
        let _admitted = self.admission.try_lock().ok()?;
        self.session
            .try_lock()
            .map(|mut session| work(&mut session))
    }

    /// Take the session's state and memory estimate for what is told of it.
    fn record(&self, session: &mut WorkspaceSession) {
        let loaded = session.is_loaded();
        let memory_bytes = loaded.then(|| session.memo_bytes());
        let mut metrics = self.metrics.lock();
        metrics.loaded = loaded;
        metrics.hibernated = session.is_hibernated();
        metrics.files = loaded.then(|| session.file_count());
        metrics.memory_bytes = memory_bytes;
        metrics.unmeasured = false;
    }

    /// Estimate the session's memory, if a call has changed it.
    pub(super) fn measure(&self) {
        if self.metrics.lock().unmeasured {
            self.try_with(|session| self.record(session));
        }
    }

    /// When the last call on the session ended.
    pub(super) fn last_used(&self) -> Instant {
        self.metrics.lock().last_used
    }

    #[cfg(test)]
    pub(super) fn is_hibernated(&self) -> bool {
        self.metrics.lock().hibernated
    }

    #[cfg(test)]
    pub(super) fn is_swept(&self) -> bool {
        self.metrics.lock().swept
    }

    /// Sweep the session's memos, unless they were since its last call, a
    /// call holds it, or one used it after `unused_since`, and say whether it
    /// did.
    pub(super) fn sweep(&self, unused_since: Instant) -> bool {
        self.try_with(|session| {
            let metrics = *self.metrics.lock();
            if !session.is_loaded() || metrics.swept || metrics.last_used != unused_since {
                return false;
            }
            session.sweep_memos();
            self.record(session);
            self.metrics.lock().swept = true;
            true
        })
        .unwrap_or(false)
    }

    /// Hibernate the session, unless it holds no database, a call holds it,
    /// or one used it after `unused_since`, and say whether it did.
    pub(super) fn hibernate(&self, unused_since: Instant) -> bool {
        self.try_with(|session| {
            // A call records its end before it lets go of the session.
            if !session.is_loaded() || self.metrics.lock().last_used != unused_since {
                return false;
            }
            session.hibernate();
            self.record(session);
            true
        })
        .unwrap_or(false)
    }
}

/// What a process has from its start that can change an answer. Its working
/// directory is left out: see [`Launch::serves`].
#[derive(Clone, Debug)]
struct Launch {
    engine: Option<EngineFile>,
    environment: BTreeMap<OsString, OsString>,
    umask: Option<u32>,
}

impl Launch {
    /// Whether a session started as `call` runs the same in this process.
    ///
    /// Every variable counts, because an extension's imports can name any. A
    /// client from another copy of the build, or from a rebuild of uncommitted
    /// changes, has another engine under the same build ID. The daemon doesn't
    /// stay in a client's working directory, which a session reaches through
    /// relative paths in the environment alone, so a call that has one needs a
    /// process of its own.
    fn serves(&self, call: &Launch) -> bool {
        call.engine.is_some()
            && call.engine == self.engine
            && call.umask == self.umask
            && call.environment == self.environment
            && !call.has_relative_paths()
    }

    fn has_relative_paths(&self) -> bool {
        PATH_VARIABLES.iter().any(|name| {
            let Some(value) = self.environment.get(OsStr::new(name)) else {
                return false;
            };
            if *name == "PATH" {
                // An empty entry stands for the working directory.
                return std::env::split_paths(value).any(|path| !path.is_absolute());
            }
            !value.is_empty() && !Path::new(value).is_absolute()
        })
    }
}

/// One version of an engine file.
#[derive(Clone, Debug, PartialEq, Eq)]
struct EngineFile {
    path: PathBuf,
    length: u64,
    modified: SystemTime,
}

impl EngineFile {
    fn read(path: &Path) -> Option<Self> {
        let path = path.canonicalize().ok()?;
        let metadata = path.metadata().ok()?;
        Some(Self {
            length: metadata.len(),
            modified: metadata.modified().ok()?,
            path,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn maintenance_waiting_for_a_root_leaves_background_admission_free() {
        use std::time::Duration;
        let mut host = DaemonHost::of_this_process(None).unwrap();
        host.scheduler = vlie_common::scheduler::Scheduler::new(2, 1).unwrap();
        let host = Arc::new(host);
        let busy = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        std::fs::write(other.path().join("A.java"), "class A {}").unwrap();
        for request in [
            Control::Gc,
            Control::Evict(busy.path().as_os_str().to_owned()),
        ] {
            let slot = host.workspace(CanonicalRoot::new(busy.path()).unwrap());
            let held = slot.admission.lock().await;
            let (entered, wait_entered) = std::sync::mpsc::channel();
            let (release, wait_release) = std::sync::mpsc::channel::<()>();
            let busy_slot = slot.clone();
            let running = std::thread::spawn(move || {
                let _workspace = busy_slot.session.lock();
                entered.send(()).unwrap();
                let _ = wait_release.recv();
            });
            wait_entered.recv_timeout(Duration::from_secs(5)).unwrap();
            let maintenance = host.control(request);
            tokio::pin!(maintenance);
            // Poll the maintenance into its root wait before admitting an
            // unrelated indexing job.
            assert!(
                std::future::poll_fn(|cx| std::task::Poll::Ready(maintenance.as_mut().poll(cx)))
                    .await
                    .is_pending()
            );
            let (background, _) = host.scheduler.background();
            let permit = background
                .try_acquire_owned()
                .expect("waiting maintenance took the background permit");
            let path = other.path().to_path_buf();
            let indexed = host.scheduler.submit(Lane::Background, move || {
                let _permit = permit;
                let mut session = WorkspaceSession::retained();
                session
                    .check(
                        vlied::CheckRequest {
                            project_dir: &path,
                            config_path: None,
                            jobs_flag: Some(1),
                            only: None,
                            min_severity: None,
                            reporting: vlied::CheckReporting {
                                measure: vlied::Measure::default(),
                                format: vlie::cli::OutputFormat::Text,
                            },
                        },
                        |_| {},
                    )
                    .unwrap();
                session.file_count()
            });
            assert_eq!(
                tokio::time::timeout(Duration::from_secs(10), indexed)
                    .await
                    .unwrap()
                    .unwrap()
                    .unwrap(),
                1
            );
            release.send(()).unwrap();
            running.join().unwrap();
            drop(held);
            assert!(matches!(maintenance.await, ControlReply::Done));
        }
    }

    #[test]
    fn a_panicked_workspace_is_rebuilt_and_others_stay_warm() {
        let host = DaemonHost::of_this_process(None).unwrap();
        let dirs: Vec<_> = (0..3).map(|_| tempfile::tempdir().unwrap()).collect();
        let slots: Vec<_> = dirs
            .iter()
            .map(|dir| {
                std::fs::write(dir.path().join("A.java"), "class A {}").unwrap();
                host.workspace(CanonicalRoot::new(dir.path()).unwrap())
            })
            .collect();
        let alias = host.workspace(CanonicalRoot::new(&dirs[0].path().join(".")).unwrap());
        assert!(Arc::ptr_eq(&alias, &slots[0]));
        let check = |slot: &WorkspaceSlot, dir: &Path| {
            slot.run(&vlied::CallCancellation::default(), |workspace| {
                workspace
                    .check(
                        vlied::CheckRequest {
                            project_dir: dir,
                            config_path: None,
                            jobs_flag: Some(1),
                            only: None,
                            min_severity: None,
                            reporting: vlied::CheckReporting {
                                measure: vlied::Measure::default(),
                                format: vlie::cli::OutputFormat::Text,
                            },
                        },
                        |_| {},
                    )
                    .unwrap()
                    .timings
                    .warm
            })
            .unwrap()
            .unwrap()
        };
        for (slot, dir) in slots.iter().zip(&dirs) {
            assert!(!check(slot, dir.path()));
        }
        std::thread::scope(|scope| {
            let panicked = scope.spawn(|| {
                slots[0].run(&vlied::CallCancellation::default(), |_| {
                    panic!("injected workspace panic")
                })
            });
            let second = scope.spawn(|| check(&slots[1], dirs[1].path()));
            let third = scope.spawn(|| check(&slots[2], dirs[2].path()));
            assert!(panicked.join().unwrap().is_err());
            assert!(second.join().unwrap());
            assert!(third.join().unwrap());
        });
        assert!(!check(&slots[0], dirs[0].path()));
        assert!(check(&slots[0], dirs[0].path()));
    }

    /// REQ-6222: a call from an address runs as the daemon's own, where its
    /// directory exists.
    #[test]
    fn a_call_from_an_address_takes_the_daemons_launch() {
        let host = DaemonHost::of_this_process(None).unwrap();
        let directory = tempfile::tempdir().unwrap();
        let call = |directory: &Path| Call {
            request_id: vlie::daemon::RequestId::generate(),
            client_pid: std::process::id(),
            engine: OsString::new(),
            args: vec!["check".into()],
            directory: directory.into(),
            environment: Vec::new(),
            umask: None,
            stdout_terminal: false,
            one_stream: false,
        };
        let local = host.localize(call(directory.path())).unwrap();
        assert!(!local.engine.is_empty());
        assert_eq!(local.umask, vlie::daemon::umask());
        assert!(!local.environment.is_empty());
        assert_eq!(local.args, ["check"]);
        let absent = host.localize(call(&directory.path().join("absent")));
        assert!(absent.unwrap_err().contains("doesn't exist"));
    }

    /// REQ-0768: a call whose engine, environment or umask differs isn't
    /// answered by this process, and neither is one whose environment leads to
    /// its working directory.
    #[test]
    fn only_a_call_like_this_process_is_served() {
        let root = if cfg!(windows) { r"C:\" } else { "/" };
        let absolute = |name: &str| format!("{root}{name}");
        let engine = |path: &str, length| {
            Some(EngineFile {
                path: path.into(),
                length,
                modified: SystemTime::UNIX_EPOCH,
            })
        };
        let environment = |set: &[(&str, &str)]| -> BTreeMap<OsString, OsString> {
            let base = [("SHLVL", "1"), ("JAVA_HOME", &*absolute("jdk"))];
            let all = base.iter().chain(set);
            all.map(|(name, value)| (name.into(), value.into()))
                .collect()
        };
        let host = Launch {
            engine: engine("vlied", 1),
            environment: environment(&[]),
            umask: Some(0o022),
        };
        let with = |set: &[(&str, &str)]| Launch {
            environment: environment(set),
            ..host.clone()
        };
        assert!(host.serves(&host), "the same");
        for (case, call) in [
            ("another shell level", with(&[("SHLVL", "2")])),
            ("another JDK", with(&[("JAVA_HOME", &absolute("other"))])),
            ("one variable more", with(&[("EXTENSIONS", "x")])),
            (
                "another umask",
                Launch {
                    umask: Some(0o077),
                    ..host.clone()
                },
            ),
            (
                "another copy of the engine",
                Launch {
                    engine: engine("copy/vlied", 1),
                    ..host.clone()
                },
            ),
            (
                "a rebuilt engine",
                Launch {
                    engine: engine("vlied", 2),
                    ..host.clone()
                },
            ),
            (
                "no engine",
                Launch {
                    engine: None,
                    ..host.clone()
                },
            ),
        ] {
            assert!(!host.serves(&call), "{case}");
        }

        let entries = |last: &str| {
            let paths = [PathBuf::from(absolute("bin")), PathBuf::from(last)];
            std::env::join_paths(paths).unwrap().into_string().unwrap()
        };
        for (name, value, served) in [
            ("JAVA_HOME", "jdk".to_owned(), false),
            ("TMPDIR", "tmp".to_owned(), false),
            ("TMPDIR", String::new(), true),
            ("PATH", entries("tools"), false),
            ("PATH", entries(""), false),
            ("PATH", entries(&absolute("tools")), true),
            ("LANG", "en_US.UTF-8".to_owned(), true),
        ] {
            let same = with(&[(name, &value)]);
            assert_eq!(same.serves(&same), served, "{name}={value:?}");
        }
    }
}
