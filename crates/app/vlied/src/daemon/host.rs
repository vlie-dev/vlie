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
use vlie_lsp_memory::host_link::HostLink;
use vlie_lsp_session::session::FoldersRefused;
use vlie_runtime::scheduler::Lane;
use vlie_workspace::{ContentInterner, InternerPartition, RepoGroupId, TenantId};
use vlie_workspace_git::SiblingBase;
use vlied::WorkspaceSession;
use vlied_check::SharingContext;

use super::root_watch::{Registration, RootWatcher};

use super::call::outcome_status;
use vlied_logging::trace::RequestTrace;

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
#[derive(PartialEq, Eq, Hash, Clone)]
pub struct CanonicalRoot(PathBuf);

pub type WorkspaceRegistry = FxHashMap<CanonicalRoot, Arc<WorkspaceSlot>>;

impl CanonicalRoot {
    /// Resolve a root, including symlink aliases, before indexing it.
    pub fn new(path: &Path) -> std::io::Result<Self> {
        path.canonicalize().map(Self)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

/// A language server's root snapshot, owned by its server state.
pub type LspRoots = Arc<vlie_lsp_session::session::SessionEndpoint>;

/// A trusted automatic sync that can invoke build tools needs a process
/// group of its own for cancellation.
pub fn needs_worker_for_sync(root: &Path) -> bool {
    vlie_sync_dispatch::is_workspace_trusted(root)
        && vlie_sync_dispatch::sync::needs_automatic_sync(root)
}

/// Whether an automatic sync of `root` has to run the build tool: the model
/// isn't current, and no sibling worktree left one for the same build files.
pub fn needs_build(root: &Path) -> bool {
    let options = vlie_sync_dispatch::sync::SyncOptions::new(root.to_path_buf());
    needs_worker_for_sync(root)
        // A template that can't be read is as good as none.
        && !vlie_sync_dispatch::sync::try_reuse_template(root, &options).unwrap_or(false)
}

/// The one writer that `editor` and the editors of `slots` have, or `None`
/// when none of them has one yet. Fails when they have more than one.
fn writer_of(
    editor: &LspRoots,
    slots: &[Arc<WorkspaceSlot>],
) -> Result<Option<Arc<vlie_lsp_session::session::WorkspaceActor>>, ()> {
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

/// Get the slots of an attachment and hold the registry until its writer
/// and editor associations are published together.
fn lock_attachment_slots<'a>(
    workspaces: &'a Arc<Mutex<WorkspaceRegistry>>,
    interner: &Arc<ContentInterner>,
    added: &[PathBuf],
    group_for: impl Fn(&Path) -> RepoGroupId,
) -> (
    parking_lot::MutexGuard<'a, WorkspaceRegistry>,
    Vec<Arc<WorkspaceSlot>>,
) {
    let mut groups = FxHashMap::default();
    let mut map = workspaces.lock();
    loop {
        // A root present on the previous pass may have been retired while
        // the missing groups were read. Prepare every absent root before
        // publishing any slot. Each group is read at most once.
        let missing: Vec<_> = added
            .iter()
            .filter(|root| {
                !map.contains_key(&CanonicalRoot((*root).clone())) && !groups.contains_key(*root)
            })
            .collect();
        if missing.is_empty() {
            break;
        }
        drop(map);
        for root in missing {
            groups
                .entry(root.clone())
                .or_insert_with(|| group_for(root));
        }
        map = workspaces.lock();
    }
    let slots = added
        .iter()
        .map(|root| {
            let key = CanonicalRoot(root.clone());
            if let Some(existing) = map.get(&key) {
                Arc::clone(existing)
            } else {
                // The preceding loop checked every absent key while holding
                // this same map lock, so each has a resolved group.
                let repo_group = *groups.get(root).expect("every absent root has a group");
                let slot = WorkspaceSlot::new(root.clone(), repo_group, workspaces, interner);
                map.insert(key, Arc::clone(&slot));
                slot
            }
        })
        .collect();
    (map, slots)
}

/// What the daemon's process was started as.
pub struct DaemonHost {
    /// The `--listen` address, as it prints.
    pub(super) listens_at: Option<String>,
    pub(super) scheduler: vlie_runtime::scheduler::Scheduler,
    pub(super) roots: vlied_transport::listen::RootPolicy,
    pub(super) stopping: tokio::sync::watch::Sender<bool>,
    /// Set once the system has warned of memory pressure.
    pub(super) pressed: tokio::sync::watch::Sender<bool>,
    clients: AtomicUsize,
    /// Number of editor reconnect calls admitted during this daemon lifetime.
    reconnects: AtomicUsize,
    started: Instant,
    workspaces: Arc<Mutex<WorkspaceRegistry>>,
    interner: Arc<ContentInterner>,
    root_watcher: Arc<RootWatcher>,
    lsp: Arc<Mutex<Vec<Weak<HostLink>>>>,
    /// The sessions that answer for unsaved editor buffers.
    pub(super) editors: super::editors::Editors,
    launch: Launch,
    /// What the log had to say about the environment's filter. A session here
    /// has the same environment, and its client is to hear of it too.
    log_notice: Option<String>,
    /// The log file, or `None` for a daemon that logs to its terminal.
    pub(super) log: Option<PathBuf>,
}

impl DaemonHost {
    /// Scheduler for the daemon's admitted work.
    pub fn scheduler(&self) -> &vlie_runtime::scheduler::Scheduler {
        &self.scheduler
    }

    /// Install a scheduler with a controlled lane budget for a fixture.
    #[cfg(feature = "test-utils")]
    pub fn test_set_scheduler(&mut self, scheduler: vlie_runtime::scheduler::Scheduler) {
        self.scheduler = scheduler;
    }

    /// Registry of retained roots, to inject a concurrent attachment or retirement.
    #[cfg(feature = "test-utils")]
    pub fn test_registry(&self) -> &Arc<Mutex<WorkspaceRegistry>> {
        &self.workspaces
    }

    /// Root watcher for a fixture-driven removal event.
    #[cfg(feature = "test-utils")]
    pub fn test_root_watcher(&self) -> &RootWatcher {
        &self.root_watcher
    }

    /// Resolve a fixture's attachment while its lookup simulates a registry race.
    #[cfg(feature = "test-utils")]
    pub fn test_attachment_slots<'a>(
        &'a self,
        added: &[PathBuf],
        group: impl Fn(&Path) -> RepoGroupId,
    ) -> (
        parking_lot::MutexGuard<'a, WorkspaceRegistry>,
        Vec<Arc<WorkspaceSlot>>,
    ) {
        lock_attachment_slots(&self.workspaces, &self.interner, added, group)
    }

    /// Construct a replacement for a fixture's previously registered slot.
    #[cfg(feature = "test-utils")]
    pub fn test_replacement(&self, slot: &WorkspaceSlot) -> Arc<WorkspaceSlot> {
        WorkspaceSlot::new(
            slot.root.clone(),
            slot.repo_group,
            &self.workspaces,
            &self.interner,
        )
    }

    /// Register the fixture's replacement slot with the actual watcher.
    #[cfg(feature = "test-utils")]
    pub fn test_watch(&self, slot: &Arc<WorkspaceSlot>) {
        slot.watch(&self.root_watcher, &self.workspaces);
    }

    /// Deliver a fixture's filesystem removal event for a particular slot.
    #[cfg(feature = "test-utils")]
    pub fn test_teardown(&self, slot: &WorkspaceSlot) -> bool {
        teardown_removed_root(
            &self.workspaces,
            &self.interner,
            &slot.root,
            &slot.watch_registration,
        )
    }

    /// Run reclamation with a fixture-controlled root existence query.
    #[cfg(feature = "test-utils")]
    pub fn test_prune_missing_roots_with(&self, exists: impl Fn(&Path) -> bool) {
        self.prune_missing_roots_with(exists);
    }

    /// Notify the host that the operating system reports memory pressure.
    #[cfg(feature = "test-utils")]
    pub fn signal_memory_pressure(&self) {
        self.pressed.send_replace(true);
    }

    /// Reads this process's own state. Call it before another thread starts,
    /// as [`vlie::daemon::umask`] asks.
    pub fn of_this_process(log_notice: Option<String>) -> std::io::Result<Self> {
        let launch = Launch {
            engine: std::env::current_exe()
                .ok()
                .and_then(|path| EngineFile::read(&path)),
            // A call never carries the token, so the daemon's own mustn't
            // keep it from matching.
            environment: std::env::vars_os()
                .filter(|(name, _)| name != vlie_ipc::TOKEN_VAR)
                .collect(),
            umask: vlie::daemon::umask(),
        };
        let scheduler = vlie_lsp_scheduling::priority::scheduler(vlie_analysis::Jobs::auto())?;
        let workspaces: Arc<Mutex<WorkspaceRegistry>> = Arc::default();
        let interner = Arc::new(ContentInterner::new());
        let watch_workspaces = Arc::clone(&workspaces);
        let watch_interner = Arc::clone(&interner);
        let root_watcher = Arc::new(RootWatcher::new(move |removed, registration| {
            teardown_removed_root(&watch_workspaces, &watch_interner, removed, registration)
        }));
        Ok(Self {
            scheduler,
            stopping: tokio::sync::watch::channel(false).0,
            pressed: tokio::sync::watch::channel(false).0,
            clients: AtomicUsize::new(0),
            reconnects: AtomicUsize::new(0),
            started: Instant::now(),
            workspaces,
            interner,
            root_watcher,
            lsp: Arc::default(),
            editors: Default::default(),
            launch,
            log_notice,
            log: None,
            listens_at: None,
            roots: Default::default(),
        })
    }

    /// `call` as this daemon runs one that came to its `--listen` address. The
    /// client's engine, environment and umask mean nothing here, so it gets
    /// the daemon's, in the client's working directory.
    pub fn localize(&self, call: Call) -> Result<Call, String> {
        let directory = Path::new(&call.directory);
        if !directory.is_absolute() || !directory.is_dir() {
            return Err(format!(
                "the working directory {} doesn't exist where the daemon runs",
                directory.display()
            ));
        }
        let engine = self.launch.engine.as_ref();
        let engine = engine.ok_or("the daemon can't find its own engine")?;
        Ok(Call {
            engine: engine.path.clone().into_os_string(),
            environment: self.launch.environment.clone().into_iter().collect(),
            umask: self.launch.umask,
            ..call
        })
    }

    /// Whether this process does for `call` what the engine beside its client
    /// would.
    pub fn matches(&self, call: &Call) -> bool {
        self.launch.serves(&Launch {
            engine: EngineFile::read(Path::new(&call.engine)),
            environment: call.environment.iter().cloned().collect(),
            umask: call.umask,
        })
    }

    /// One session per canonical root, with a lock held only for work on that root.
    pub fn workspace(&self, root: CanonicalRoot) -> Arc<WorkspaceSlot> {
        // Check the fast path first; if absent, compute `repo_group_id` off the
        // map lock so disk I/O never runs while `workspaces` is locked.
        let slot = if let Some(existing) = self.workspaces.lock().get(&root).cloned() {
            existing
        } else {
            let repo_group = vlie_workspace::repo_group_id(root.path());
            let mut workspaces = self.workspaces.lock();
            if let Some(existing) = workspaces.get(&root) {
                Arc::clone(existing)
            } else {
                let slot = WorkspaceSlot::new(
                    root.path().to_path_buf(),
                    repo_group,
                    &self.workspaces,
                    &self.interner,
                );
                workspaces.insert(root, Arc::clone(&slot));
                slot
            }
        };
        slot.watch(&self.root_watcher, &self.workspaces);
        slot
    }

    /// Tear down any workspace session whose root directory no longer exists
    /// on disk (for example after `git worktree remove`) and prune its
    /// zero-reference interner entries without waiting on any active session lock.
    pub fn prune_missing_roots(&self) {
        self.prune_missing_roots_with(Path::exists);
    }

    fn prune_missing_roots_with(&self, exists: impl Fn(&Path) -> bool) {
        // Keep the registry available during filesystem access. The retained
        // slot identifies the session observed before the check.
        for slot in self.slots() {
            if !exists(&slot.root) && teardown_removed_slot(&self.workspaces, &self.interner, &slot)
            {
                self.root_watcher
                    .unwatch(&slot.root, &slot.watch_registration);
            }
        }
    }

    #[cfg(feature = "test-utils")]
    pub fn interner(&self) -> &Arc<ContentInterner> {
        &self.interner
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

    #[cfg(feature = "test-utils")]
    pub fn lsp_link(&self) -> Arc<HostLink> {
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
    pub fn slots(&self) -> Vec<Arc<WorkspaceSlot>> {
        self.workspaces.lock().values().cloned().collect()
    }

    /// Register an editor endpoint in the same canonical root slots used
    /// for finite calls, as its workspace folders come and go.
    pub(super) fn lsp_roots(&self) -> (LspRoots, Arc<Mutex<Vec<PathBuf>>>) {
        let workspaces = self.workspaces.clone();
        let interner = self.interner.clone();
        let root_watcher = self.root_watcher.clone();
        let lsp = self.lsp.clone();
        let tracked = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
        let tracked_cb = Arc::clone(&tracked);
        let endpoint =
            vlie_lsp_session::session::SessionEndpoint::new(move |editor, added, removed| {
                let (slots, actor, pruned_groups) = {
                    // Held until every slot lists the editor and the editor has
                    // its writer, so no other attachment sees half of one.
                    let (map, slots) = lock_attachment_slots(
                        &workspaces,
                        &interner,
                        added,
                        vlie_workspace::repo_group_id,
                    );
                    let actor = writer_of(editor, &slots).map_err(|()| FoldersRefused {
                        folders: added.to_vec(),
                    })?;
                    let mut pruned_groups = Vec::new();
                    for root in removed {
                        if let Some(slot) = map.get(&CanonicalRoot(root.clone())) {
                            let empty = {
                                let mut editors = slot.editors.lock();
                                editors
                                    .retain(|endpoint| !endpoint.ptr_eq(&Arc::downgrade(editor)));
                                editors.iter().all(|endpoint| endpoint.strong_count() == 0)
                            };
                            if empty {
                                *slot.editor_base.lock() = None;
                                *slot.editor_metrics.lock() = EditorMetrics::default();
                                pruned_groups.push(slot.repo_group);
                            }
                        }
                    }
                    let actor = actor.or_else(|| {
                        let lookup_workspaces = Arc::clone(&workspaces);
                        let publish_workspaces = Arc::clone(&workspaces);
                        let sharing = vlie_lsp_workspace_indexing::WorkspaceSharing {
                            interner: Arc::clone(&interner),
                            tenant: TenantId::LOCAL,
                            find_sibling: Arc::new(move |partition, target_root| {
                                find_warm_sibling(&lookup_workspaces, partition, target_root)
                            }),
                            publish_sibling: Arc::new(move |root, published| {
                                let key = CanonicalRoot(root.to_path_buf());
                                let slot = publish_workspaces.lock().get(&key).cloned();
                                if let Some(slot) = slot {
                                    match published {
                                        Some((base, delta_files)) => {
                                            let files = Some(base.file_count());
                                            *slot.editor_base.lock() = Some(base);
                                            let mut metrics = slot.editor_metrics.lock();
                                            metrics.files = files;
                                            if delta_files.is_some()
                                                || metrics.delta_files.is_none()
                                            {
                                                metrics.delta_files = delta_files;
                                            }
                                        }
                                        None => {
                                            *slot.editor_base.lock() = None;
                                            *slot.editor_metrics.lock() = EditorMetrics::default();
                                        }
                                    }
                                }
                            }),
                        };
                        vlie_lsp_session::session::WorkspaceActor::hosted_with_sharing(
                            Self::track_link(&lsp),
                            sharing,
                        )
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
                    (slots, actor, pruned_groups)
                };
                for repo_group in pruned_groups {
                    interner.prune(InternerPartition::new(TenantId::LOCAL, repo_group));
                }
                if actor.is_some() {
                    for slot in slots {
                        slot.watch(&root_watcher, &workspaces);
                        // Attachment must never wait on a command that is itself
                        // waiting for an editor turn. Only release the idle command
                        // session and command metrics; the editor actor's own base
                        // and metrics stay intact when a second editor attaches.
                        if let Some(mut session) = slot.session.try_lock() {
                            *session = slot.fresh_session();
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
        self.editors.serve(&endpoint);
        (endpoint, tracked)
    }

    pub fn sessions(&self) -> Vec<SessionInfo> {
        self.prune_missing_roots();
        let slots: Vec<_> = self
            .workspaces
            .lock()
            .iter()
            .map(|(root, slot)| (root.path().to_path_buf(), Arc::clone(slot)))
            .collect();
        let mut sessions: Vec<_> = slots
            .into_iter()
            .filter_map(|(root, slot)| {
                let partition = InternerPartition::new(TenantId::LOCAL, slot.repo_group);
                let group_stats = self.interner.partition_stats(partition);
                let repo_group = Some(slot.repo_group.to_hex());
                if let Some(editor) = slot.editor() {
                    let memory_bytes = editor
                        .attached_actor()
                        .and_then(|actor| actor.host_link())
                        .and_then(|link| link.memo_bytes());
                    let metrics = *slot.editor_metrics.lock();
                    return Some(SessionInfo {
                        root: root.to_string_lossy().into_owned(),
                        kind: SessionKind::Lsp,
                        busy: true,
                        hibernated: false,
                        files: metrics.files,
                        memory_bytes,
                        repo_group,
                        shared_entries: Some(group_stats.shared_entries),
                        delta_files: metrics.delta_files,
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
                    repo_group,
                    shared_entries: Some(group_stats.shared_entries),
                    delta_files: metrics.delta_files,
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
    pub async fn control(self: &Arc<Self>, request: Control) -> ControlReply {
        match request {
            Control::Status => tokio::task::block_in_place(|| {
                ControlReply::Status(Status {
                    pid: std::process::id(),
                    uptime_secs: self.started.elapsed().as_secs(),
                    rss_bytes: vlie_runtime::memory::current_rss(),
                    stub_memo_size: vlie_library_index::stub_memo_size(),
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
            Control::UnsavedOverlays { paths } => match self.editors.unsaved(paths).await {
                Ok(found) => ControlReply::UnsavedOverlays(found),
                Err(error) => ControlReply::Error(error),
            },
            Control::EditorSession { .. } => ControlReply::Error(
                "an editor session must be registered on an active connection".into(),
            ),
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
                            *slot.command_base.lock() = None;
                            let mut session = slot.session.lock();
                            *session = slot.fresh_session();
                            *slot.metrics.lock() = SessionMetrics::default();
                            let removed = {
                                let mut workspaces = host.workspaces.lock();
                                if slot.editor().is_none()
                                    && Arc::strong_count(&slot) == 2
                                    && workspaces
                                        .get(&root)
                                        .is_some_and(|current| Arc::ptr_eq(current, &slot))
                                {
                                    workspaces.remove(&root);
                                    true
                                } else {
                                    false
                                }
                            };
                            drop(session);
                            if removed {
                                host.root_watcher
                                    .unwatch(&slot.root, &slot.watch_registration);
                            }
                            host.interner
                                .prune(InternerPartition::new(TenantId::LOCAL, slot.repo_group));
                        })
                        .await
                        .is_err()
                    {
                        return ControlReply::Error("maintenance failed".into());
                    }
                }
                self.scheduler.purge_workers();
                vlie_runtime::memory::purge();
                ControlReply::Done
            }
            Control::Serves {
                address,
                allow_roots,
                token_roots,
                library_roots,
            } => {
                let same = |roots: &[PathBuf], requested: &[OsString]| {
                    roots
                        .iter()
                        .map(|path| path.as_os_str())
                        .eq(requested.iter().map(OsString::as_os_str))
                };
                ControlReply::Serves(
                    self.listens_at == address
                        && same(&self.roots.allow, &allow_roots)
                        && same(&self.roots.token, &token_roots)
                        && same(&self.roots.libraries, &library_roots),
                )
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
                        vlie_library_index::drain_stub_cache();
                        vlie_library_index::clear_stub_memo();
                        vlie_store::Store::compact_open_stores()
                    })
                    .await
                else {
                    return ControlReply::Error("maintenance failed".into());
                };
                self.scheduler.purge_workers();
                vlie_runtime::memory::purge();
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

/// Tear down a workspace whose root disappeared from disk without blocking on
/// an active session lock, releasing its session, sibling base snapshot, and
/// zero-reference interner entries. Returns `true` when teardown completed (or
/// the slot was already gone) and `false` when a running call still holds the
/// session lock so a later pass should retry.
fn teardown_removed_root(
    workspaces: &Arc<Mutex<WorkspaceRegistry>>,
    interner: &Arc<ContentInterner>,
    removed_root: &Path,
    registration: &Arc<Registration>,
) -> bool {
    let key = CanonicalRoot(removed_root.to_path_buf());
    let slot = workspaces.lock().get(&key).cloned();
    let Some(slot) = slot else {
        return true;
    };
    if !Arc::ptr_eq(&slot.watch_registration, registration) {
        // The event belongs to a slot that has already retired.
        return true;
    }
    teardown_removed_slot(workspaces, interner, &slot)
}

/// Retire the observed slot only while it is still the registry's slot.
fn teardown_removed_slot(
    workspaces: &Arc<Mutex<WorkspaceRegistry>>,
    interner: &Arc<ContentInterner>,
    slot: &Arc<WorkspaceSlot>,
) -> bool {
    let key = CanonicalRoot(slot.root.clone());
    let Some(mut session) = slot.session.try_lock() else {
        return false;
    };
    let mut map = workspaces.lock();
    match map.get(&key) {
        None => return true,
        Some(current) if !Arc::ptr_eq(current, slot) => return false,
        Some(_) => {}
    }
    let removed = if slot.editor().is_none() {
        *slot.editor_base.lock() = None;
        *slot.editor_metrics.lock() = EditorMetrics::default();
        map.remove(&key);
        true
    } else {
        false
    };
    drop(map);
    *slot.command_base.lock() = None;
    // Dropping the old session prunes its interner entries. Unpublish the
    // removed slot first so inspection cannot report teardown as a busy call
    // after its entries have been reclaimed.
    *session = slot.fresh_session();
    *slot.metrics.lock() = SessionMetrics::default();
    drop(session);
    interner.prune(InternerPartition::new(TenantId::LOCAL, slot.repo_group));
    vlie_runtime::memory::purge();
    removed || slot.editor().is_some()
}

/// Find a warm sibling base snapshot in `partition` whose root differs from
/// `target_root`, preferring the sibling with the most indexed files.
fn find_warm_sibling(
    workspaces: &Mutex<WorkspaceRegistry>,
    partition: InternerPartition,
    target_root: &Path,
) -> Option<Arc<SiblingBase>> {
    if partition.tenant != TenantId::LOCAL {
        return None;
    }
    let candidates: Vec<Arc<WorkspaceSlot>> = workspaces
        .lock()
        .iter()
        .filter(|(root, slot)| {
            slot.repo_group == partition.repo_group && root.path() != target_root
        })
        .map(|(_, slot)| Arc::clone(slot))
        .collect();
    candidates
        .into_iter()
        .filter_map(|slot| slot.active_sibling_base())
        .filter(|base| base.root().exists())
        .max_by_key(|base| base.file_count())
}

/// A serialized workspace, including the recovery boundary for every call.
pub struct WorkspaceSlot {
    root: PathBuf,
    watch_registration: Arc<Registration>,
    repo_group: RepoGroupId,
    /// Disk-only base snapshot published by the retained command session.
    command_base: Mutex<Option<Arc<SiblingBase>>>,
    /// Disk-only base snapshot published by the attached LSP workspace actor.
    editor_base: Mutex<Option<Arc<SiblingBase>>>,
    sharing: Mutex<Option<SharingContext>>,
    // Hold session before metrics. The host map and editor registry are
    // never held while waiting for a session lock or writer turn.
    session: Mutex<WorkspaceSession>,
    metrics: Mutex<SessionMetrics>,
    editor_metrics: Mutex<EditorMetrics>,
    /// The editors that serve this root, all with one writer.
    editors: Mutex<Vec<Weak<vlie_lsp_session::session::SessionEndpoint>>>,
    /// Wait for the previous call on this root before taking a lane permit.
    pub(super) admission: Arc<tokio::sync::Mutex<()>>,
}

#[derive(Copy, Clone, Default)]
struct EditorMetrics {
    files: Option<usize>,
    delta_files: Option<usize>,
}

#[derive(Copy, Clone)]
struct SessionMetrics {
    files: Option<usize>,
    /// The estimate of the session's memory: the lower bound of its retained
    /// memo bytes.
    memory_bytes: Option<usize>,
    delta_files: Option<usize>,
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
            delta_files: None,
            loaded: false,
            hibernated: false,
            swept: false,
            unmeasured: false,
            last_used: Instant::now(),
        }
    }
}

impl WorkspaceSlot {
    /// The canonical root of this slot.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The per-root admission gate used before scheduling work.
    pub fn admission(&self) -> &Arc<tokio::sync::Mutex<()>> {
        &self.admission
    }

    /// The watcher identity, for simulating a stale removal event.
    #[cfg(feature = "test-utils")]
    pub fn test_registration(&self) -> &Arc<Registration> {
        &self.watch_registration
    }

    fn new(
        root: PathBuf,
        repo_group: RepoGroupId,
        workspaces: &Arc<Mutex<WorkspaceRegistry>>,
        interner: &Arc<ContentInterner>,
    ) -> Arc<Self> {
        let slot = Arc::new(Self {
            root,
            watch_registration: Arc::new(Registration),
            repo_group,
            command_base: Mutex::default(),
            editor_base: Mutex::default(),
            sharing: Mutex::default(),
            session: Mutex::new(WorkspaceSession::retained()),
            metrics: Mutex::default(),
            editor_metrics: Mutex::default(),
            editors: Mutex::default(),
            admission: Arc::default(),
        });
        let workspaces_for_lookup = Arc::clone(workspaces);
        let weak_slot = Arc::downgrade(&slot);
        let sharing = SharingContext {
            interner: Arc::clone(interner),
            tenant: TenantId::LOCAL,
            find_sibling: Arc::new(move |partition, target_root| {
                find_warm_sibling(&workspaces_for_lookup, partition, target_root)
            }),
            publish_sibling: Arc::new(move |base| {
                if let Some(slot) = weak_slot.upgrade() {
                    *slot.command_base.lock() = base;
                }
            }),
        };
        *slot.sharing.lock() = Some(sharing.clone());
        *slot.session.lock() = WorkspaceSession::retained_with_sharing(sharing);
        slot
    }

    /// Register only while this slot still owns its root.
    fn watch(self: &Arc<Self>, watcher: &RootWatcher, workspaces: &Mutex<WorkspaceRegistry>) {
        let key = CanonicalRoot(self.root.clone());
        watcher.watch(&self.root, &self.watch_registration, || {
            workspaces
                .lock()
                .get(&key)
                .is_some_and(|slot| Arc::ptr_eq(slot, self))
        });
    }

    fn active_sibling_base(&self) -> Option<Arc<SiblingBase>> {
        if self.editor().is_some()
            && let Some(base) = self.editor_base.lock().clone()
        {
            return Some(base);
        }
        self.command_base.lock().clone()
    }

    /// Build a clean retained session wired to this slot's interner context.
    pub(super) fn fresh_session(&self) -> WorkspaceSession {
        match self.sharing.lock().clone() {
            Some(sharing) => WorkspaceSession::retained_with_sharing(sharing),
            None => WorkspaceSession::retained(),
        }
    }

    /// The editor that serves this root, if one does.
    pub(super) fn editor(&self) -> Option<LspRoots> {
        self.editors.lock().iter().find_map(Weak::upgrade)
    }

    /// Does `work` on the session once no other call holds it, or gives
    /// `None` when `cancellation` comes first. A panic of `work` is caught.
    pub fn run<T>(
        &self,
        cancellation: &vlie_salsa::CallCancellation,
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
        let answer = vlie_runtime::isolation::catch(AssertUnwindSafe(|| work(&mut workspace)));
        workspace.set_editor(None);
        if answer.is_err() || (!was_attached && self.editor().is_some()) {
            // An editor may have attached while a command held the lock.
            // Release that command revision once its admitted call ends.
            *workspace = self.fresh_session();
        }
        let mut metrics = self.metrics.lock();
        metrics.loaded = workspace.is_loaded();
        metrics.hibernated = workspace.is_hibernated();
        metrics.files = workspace.is_loaded().then(|| workspace.file_count());
        metrics.delta_files = workspace
            .is_loaded()
            .then(|| workspace.delta_files())
            .flatten();
        if !workspace.is_loaded() {
            metrics.memory_bytes = None;
        }
        metrics.swept = false;
        metrics.unmeasured = workspace.is_loaded();
        metrics.last_used = Instant::now();
        answer.map(Some)
    }

    /// [`run`](Self::run) for a check, whose work is a phase of `trace`.
    pub(super) fn run_traced(
        &self,
        cancellation: &vlie_salsa::CallCancellation,
        trace: Option<&RequestTrace>,
        is_check: bool,
        work: impl FnOnce(&mut WorkspaceSession) -> Outcome,
    ) -> std::thread::Result<Option<Outcome>> {
        let answer = self.run(cancellation, |workspace| {
            if let Some(trace) = trace {
                trace.begin_phase("work", Some("check"), None);
            }
            work(workspace)
        });
        let work_status = match &answer {
            // The call was cancelled before its work began.
            Ok(None) => return answer,
            Ok(Some(outcome)) => outcome_status(outcome, cancellation.is_cancelled(), is_check),
            Err(_) if cancellation.is_cancelled() => "cancelled",
            Err(_) => "failed",
        };
        if let Some(trace) = trace {
            trace.end_phase(work_status);
        }
        answer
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
        metrics.delta_files = loaded.then(|| session.delta_files()).flatten();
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
    pub fn last_used(&self) -> Instant {
        self.metrics.lock().last_used
    }

    #[cfg(feature = "test-utils")]
    pub fn is_hibernated(&self) -> bool {
        self.metrics.lock().hibernated
    }

    #[cfg(feature = "test-utils")]
    pub fn is_swept(&self) -> bool {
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
pub struct Launch {
    pub engine: Option<EngineFile>,
    pub environment: BTreeMap<OsString, OsString>,
    pub umask: Option<u32>,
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
    pub fn serves(&self, call: &Launch) -> bool {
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
pub struct EngineFile {
    pub path: PathBuf,
    pub length: u64,
    pub modified: SystemTime,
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
