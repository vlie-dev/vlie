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
use vlie_lsp::HostLink;
use vlie_lsp::session::FoldersRefused;
use vlie_runtime::scheduler::Lane;
use vlie_workspace::{ContentInterner, InternerPartition, RepoGroupId, TenantId};
use vlie_workspace_git::SiblingBase;
use vlied::{SharingContext, WorkspaceSession};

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
#[derive(PartialEq, Eq, Hash)]
pub(super) struct CanonicalRoot(PathBuf);

type WorkspaceRegistry = FxHashMap<CanonicalRoot, Arc<WorkspaceSlot>>;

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
    vlie_sync_dispatch::is_workspace_trusted(root)
        && vlie_sync_dispatch::sync::needs_automatic_sync(root)
}

/// Whether an automatic sync of `root` has to run the build tool: the model
/// isn't current, and no sibling worktree left one for the same build files.
pub(super) fn needs_build(root: &Path) -> bool {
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
pub(super) struct DaemonHost {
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
        Ok(Call {
            engine: engine.path.clone().into_os_string(),
            environment: self.launch.environment.clone().into_iter().collect(),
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
    pub(super) fn prune_missing_roots(&self) {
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

    #[cfg(test)]
    pub(super) fn interner(&self) -> &Arc<ContentInterner> {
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
        let interner = self.interner.clone();
        let root_watcher = self.root_watcher.clone();
        let lsp = self.lsp.clone();
        let tracked = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
        let tracked_cb = Arc::clone(&tracked);
        let endpoint = vlie_lsp::session::SessionEndpoint::new(move |editor, added, removed| {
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
                            editors.retain(|endpoint| !endpoint.ptr_eq(&Arc::downgrade(editor)));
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
                    let sharing = vlie_lsp::session::WorkspaceSharing {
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
                                        if delta_files.is_some() || metrics.delta_files.is_none() {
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
                    vlie_lsp::session::WorkspaceActor::hosted_with_sharing(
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

    fn sessions(&self) -> Vec<SessionInfo> {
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
    pub(super) async fn control(self: &Arc<Self>, request: Control) -> ControlReply {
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
pub(super) struct WorkspaceSlot {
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
    editors: Mutex<Vec<Weak<vlie_lsp::session::SessionEndpoint>>>,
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
        cancellation: &vlied::CallCancellation,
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

    #[test]
    fn stale_model_needs_a_worker_only_with_a_build_tool() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path();
        vlie_sync_dispatch::trust_workspace(root).unwrap();
        assert!(!needs_worker_for_sync(root));
        std::fs::create_dir(root.join(".vlie")).unwrap();
        std::fs::write(
            root.join(".vlie/project.json"),
            r#"{"version": 4, "build_system": "gradle", "modules": []}"#,
        )
        .unwrap();
        assert!(!needs_worker_for_sync(root));
        assert!(!needs_build(root));
        // A wrapper alone can refresh an existing model.
        std::fs::write(root.join("gradlew"), "").unwrap();
        assert!(needs_worker_for_sync(root));
        // A wrapper alone is insufficient to start a first sync.
        std::fs::remove_file(root.join(".vlie/project.json")).unwrap();
        assert!(!needs_worker_for_sync(root));
        std::fs::write(root.join("build.gradle"), "").unwrap();
        assert!(needs_worker_for_sync(root));
        vlie_sync_dispatch::revoke_workspace(root).unwrap();
        assert!(!needs_worker_for_sync(root));
    }

    #[tokio::test]
    async fn maintenance_waiting_for_a_root_leaves_background_admission_free() {
        use std::time::Duration;
        let mut host = DaemonHost::of_this_process(None).unwrap();
        host.scheduler = vlie_runtime::scheduler::Scheduler::new(2, 1).unwrap();
        let host = Arc::new(host);
        let busy = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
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
            // Poll the maintenance into its root wait before admitting
            // background work on an independent root.
            assert!(
                std::future::poll_fn(|cx| std::task::Poll::Ready(maintenance.as_mut().poll(cx)))
                    .await
                    .is_pending()
            );
            let other = host.workspace(CanonicalRoot::new(other.path()).unwrap());
            let other_root = other.root.clone();
            let other_guard = other
                .admission
                .clone()
                .try_lock_owned()
                .expect("waiting maintenance held an unrelated root's admission");
            let (background, _) = host.scheduler.background();
            let permit = background
                .try_acquire_owned()
                .expect("waiting maintenance took the background permit");
            // Exercise the real session lock and worker pool, with a bounded
            // operation independent of classpath discovery and cache I/O.
            let visited = host.scheduler.submit(Lane::Background, move || {
                let _root = other_guard;
                let _permit = permit;
                other
                    .run(&vlied::CallCancellation::default(), |_| other.root.clone())
                    .unwrap()
                    .unwrap()
            });
            assert_eq!(
                tokio::time::timeout(Duration::from_secs(10), visited)
                    .await
                    .unwrap()
                    .unwrap()
                    .unwrap(),
                other_root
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
                            scope: vlied::CheckScope::WorkingSet,
                            min_severity: None,
                            reporting: vlied::CheckReporting {
                                strict: false,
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
            path_map: Vec::new(),
            directory: directory.into(),
            environment: Vec::new(),
            umask: None,
            stdout_terminal: false,
            stderr_terminal: false,
            one_stream: false,
            no_release_check: false,
        };
        let local = host.localize(call(directory.path())).unwrap();
        assert!(!local.engine.is_empty());
        assert_eq!(local.umask, vlie::daemon::umask());
        assert!(!local.environment.is_empty());
        assert_eq!(local.args, ["check"]);
        let mut opted_out = call(directory.path());
        opted_out.args = vec!["lsp".into()];
        opted_out.no_release_check = true;
        opted_out.environment = vec![("VLIE_UNTRUSTED_REMOTE_TEST".into(), "discarded".into())];
        let opted_out = host.localize(opted_out).unwrap();
        assert!(opted_out.no_release_check);
        assert!(host.matches(&opted_out));
        assert_eq!(opted_out.environment, local.environment);
        assert!(
            !opted_out
                .environment
                .iter()
                .any(|(key, _)| key == "VLIE_UNTRUSTED_REMOTE_TEST")
        );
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

    #[test]
    fn removing_a_worktree_tears_down_its_session_and_reclaims_unique_interner_entries() {
        let git = |dir: &Path, args: &[&str]| {
            let status = std::process::Command::new("git")
                .current_dir(dir)
                .args([
                    "-c",
                    "user.name=test",
                    "-c",
                    "user.email=test@example.com",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "core.hooksPath=/dev/null",
                ])
                .args(args)
                .status()
                .unwrap();
            assert!(status.success(), "git {args:?} failed: {status}");
        };

        let tmp = tempfile::tempdir().unwrap();
        let base_dir = tmp.path().join("base");
        let sibling_dir = tmp.path().join("sibling");
        std::fs::create_dir_all(base_dir.join("src")).unwrap();
        for i in 0..5 {
            std::fs::write(
                base_dir.join(format!("src/C{i}.java")),
                format!("class C{i} {{ int v = {i}; }}\n"),
            )
            .unwrap();
        }
        git(&base_dir, &["init", "-q"]);
        git(&base_dir, &["add", "-A"]);
        git(&base_dir, &["commit", "-qm", "init"]);
        git(
            &base_dir,
            &[
                "worktree",
                "add",
                "-q",
                "--detach",
                sibling_dir.to_str().unwrap(),
            ],
        );
        std::fs::write(
            sibling_dir.join("src/C0.java"),
            "class C0 { int uniqueToSibling = 42; }\n",
        )
        .unwrap();

        let host = DaemonHost::of_this_process(None).unwrap();
        let run_check = |dir: &Path| {
            let slot = host.workspace(CanonicalRoot::new(dir).unwrap());
            slot.run(&vlied::CallCancellation::default(), |workspace| {
                workspace
                    .check(
                        vlied::CheckRequest {
                            project_dir: dir,
                            config_path: None,
                            jobs_flag: Some(1),
                            scope: vlied::CheckScope::WorkingSet,
                            min_severity: None,
                            reporting: vlied::CheckReporting {
                                strict: false,
                                measure: vlied::Measure::default(),
                                format: vlie::cli::OutputFormat::Text,
                            },
                        },
                        |_| {},
                    )
                    .unwrap();
            })
            .unwrap()
            .unwrap();
        };

        run_check(&base_dir);
        run_check(&sibling_dir);

        let group = vlie_workspace::repo_group_id(&base_dir);
        let partition = InternerPartition::new(TenantId::LOCAL, group);
        let before = host.interner().partition_stats(partition);
        assert_eq!(before.live_entries, 6);
        assert_eq!(before.shared_entries, 4);

        let sessions = host.sessions();
        assert_eq!(sessions.len(), 2);
        let sibling_canonical = sibling_dir
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let sibling_info = sessions
            .iter()
            .find(|s| s.root == sibling_canonical)
            .expect("sibling listed");
        assert_eq!(sibling_info.delta_files, Some(1));
        assert_eq!(sibling_info.shared_entries, Some(4));
        assert_eq!(
            sibling_info.repo_group.as_deref(),
            Some(group.to_hex().as_str())
        );

        // Remove the sibling worktree via `git worktree remove` and wait for
        // the root watcher to tear down the session and prune its interner entries.
        git(
            &base_dir,
            &[
                "worktree",
                "remove",
                "--force",
                sibling_dir.to_str().unwrap(),
            ],
        );
        let deadline = Instant::now() + std::time::Duration::from_secs(10);
        while Instant::now() < deadline {
            if host.interner().slot_count(partition) == 5 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(host.interner().slot_count(partition), 5);
        let after = host.interner().partition_stats(partition);
        assert_eq!(after.live_entries, 5);
        assert_eq!(after.shared_entries, 0);
        assert!(
            !host
                .workspaces
                .lock()
                .contains_key(&CanonicalRoot(PathBuf::from(&sibling_canonical)))
        );
        let remaining = host.sessions();
        assert_eq!(remaining.len(), 1);
        assert_ne!(remaining[0].root, sibling_canonical);
    }

    #[test]
    fn attachment_resolves_newly_missing_roots_without_holding_the_registry() {
        let host = DaemonHost::of_this_process(None).unwrap();
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let previous = host.workspace(CanonicalRoot::new(first.path()).unwrap());
        let roots = [previous.root.clone(), second.path().canonicalize().unwrap()];
        let lookups = std::cell::RefCell::new(Vec::new());
        let (map, slots) =
            lock_attachment_slots(&host.workspaces, &host.interner, &roots, |root| {
                let mut registry = host.workspaces.try_lock().expect("the registry is free");
                if root == roots[1] {
                    registry.remove(&CanonicalRoot(roots[0].clone()));
                }
                drop(registry);
                lookups.borrow_mut().push(root.to_path_buf());
                vlie_workspace::repo_group_id(root)
            });
        assert_eq!(*lookups.borrow(), [roots[1].clone(), roots[0].clone()]);
        assert_eq!(map.len(), 2);
        for (root, slot) in roots.iter().zip(&slots) {
            assert!(Arc::ptr_eq(&map[&CanonicalRoot(root.clone())], slot));
        }
        assert!(!Arc::ptr_eq(&slots[0], &previous));
        drop(map);
        let (_map, reused) =
            lock_attachment_slots(&host.workspaces, &host.interner, &roots, |_| {
                panic!("a warm attachment already has its groups")
            });
        assert!(reused.iter().zip(&slots).all(|(a, b)| Arc::ptr_eq(a, b)));
    }

    #[test]
    fn delayed_root_retirement_keeps_the_replacement_registered() {
        let host = DaemonHost::of_this_process(None).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = CanonicalRoot::new(dir.path()).unwrap();
        let old = host.workspace(CanonicalRoot(root.0.clone()));
        let replacement = WorkspaceSlot::new(
            old.root.clone(),
            old.repo_group,
            &host.workspaces,
            &host.interner,
        );
        host.workspaces
            .lock()
            .insert(CanonicalRoot(root.0.clone()), replacement.clone());
        replacement.watch(&host.root_watcher, &host.workspaces);
        // A filesystem observation about the old slot completes only
        // after another call has published and watched the new slot.
        assert!(teardown_removed_root(
            &host.workspaces,
            &host.interner,
            &old.root,
            &old.watch_registration,
        ));
        host.root_watcher
            .unwatch(&old.root, &old.watch_registration);
        old.watch(&host.root_watcher, &host.workspaces);
        assert!(
            host.root_watcher
                .watches(&replacement.root, &replacement.watch_registration)
        );
        assert!(
            host.workspaces
                .lock()
                .get(&root)
                .is_some_and(|slot| Arc::ptr_eq(slot, &replacement))
        );
    }

    #[test]
    fn root_reclamation_checks_filesystem_outside_the_registry_lock() {
        let host = DaemonHost::of_this_process(None).unwrap();
        let retained = tempfile::tempdir().unwrap();
        let removed = tempfile::tempdir().unwrap();
        let recreated = tempfile::tempdir().unwrap();
        let retained_slot = host.workspace(CanonicalRoot::new(retained.path()).unwrap());
        let removed_slot = host.workspace(CanonicalRoot::new(removed.path()).unwrap());
        let stale_slot = host.workspace(CanonicalRoot::new(recreated.path()).unwrap());
        let replacement = WorkspaceSlot::new(
            stale_slot.root.clone(),
            stale_slot.repo_group,
            &host.workspaces,
            &host.interner,
        );
        host.prune_missing_roots_with(|path| {
            let mut registry = host.workspaces.try_lock().expect("the registry is free");
            if path == stale_slot.root {
                // The path has acquired a new slot since the snapshot. An
                // earlier observation must not remove its new session.
                registry.insert(CanonicalRoot(path.to_path_buf()), replacement.clone());
                return false;
            }
            path != removed_slot.root
        });
        let slots = host.slots();
        assert_eq!(slots.len(), 2);
        assert!(slots.iter().any(|slot| Arc::ptr_eq(slot, &retained_slot)));
        assert!(slots.iter().any(|slot| Arc::ptr_eq(slot, &replacement)));
    }

    #[test]
    fn inspection_and_reclaim_do_not_block_on_active_session_for_removed_root() {
        let tmp = tempfile::tempdir().unwrap();
        let root_dir = tmp.path().join("ephemeral");
        std::fs::create_dir_all(root_dir.join("src")).unwrap();
        std::fs::write(root_dir.join("src/A.java"), "class A {}\n").unwrap();

        let host = DaemonHost::of_this_process(None).unwrap();
        let slot = host.workspace(CanonicalRoot::new(&root_dir).unwrap());
        slot.run(&vlied::CallCancellation::default(), |workspace| {
            workspace
                .check(
                    vlied::CheckRequest {
                        project_dir: &root_dir,
                        config_path: None,
                        jobs_flag: Some(1),
                        scope: vlied::CheckScope::WorkingSet,
                        min_severity: None,
                        reporting: vlied::CheckReporting {
                            strict: false,
                            measure: vlied::Measure::default(),
                            format: vlie::cli::OutputFormat::Text,
                        },
                    },
                    |_| {},
                )
                .unwrap();
        })
        .unwrap()
        .unwrap();

        let group = vlie_workspace::repo_group_id(&root_dir);
        let partition = InternerPartition::new(TenantId::LOCAL, group);
        assert_eq!(host.interner().partition_stats(partition).live_entries, 1);

        // Hold the session lock across root removal so inspection and reclaim
        // must skip teardown rather than blocking.
        let held = slot.session.lock();
        std::fs::remove_dir_all(&root_dir).unwrap();

        let started = Instant::now();
        let sessions = host.sessions();
        host.reclaim(Instant::now(), None, || None);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "sessions() and reclaim must not wait on an active session lock"
        );
        assert_eq!(sessions.len(), 1);
        assert!(sessions[0].busy);

        // Releasing the lock allows the next pass to tear down and reclaim.
        drop(held);
        let deadline = Instant::now() + std::time::Duration::from_secs(10);
        while Instant::now() < deadline {
            host.prune_missing_roots();
            if host.interner().slot_count(partition) == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(host.interner().slot_count(partition), 0);
        assert!(host.sessions().is_empty());
    }

    #[test]
    fn delta_attached_sibling_persists_item_trees_to_its_workspace_store() {
        let git = |dir: &Path, args: &[&str]| {
            let status = std::process::Command::new("git")
                .current_dir(dir)
                .args([
                    "-c",
                    "user.name=test",
                    "-c",
                    "user.email=test@example.com",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "core.hooksPath=/dev/null",
                ])
                .args(args)
                .status()
                .unwrap();
            assert!(status.success(), "git {args:?} failed: {status}");
        };

        let tmp = tempfile::tempdir().unwrap();
        let base_dir = tmp.path().join("base");
        let sibling_dir = tmp.path().join("sibling");
        std::fs::create_dir_all(base_dir.join("src")).unwrap();
        for i in 0..4 {
            std::fs::write(
                base_dir.join(format!("src/C{i}.java")),
                format!("class C{i} {{ int v = {i}; }}\n"),
            )
            .unwrap();
        }
        git(&base_dir, &["init", "-q"]);
        git(&base_dir, &["add", "-A"]);
        git(&base_dir, &["commit", "-qm", "init"]);
        git(
            &base_dir,
            &[
                "worktree",
                "add",
                "-q",
                "--detach",
                sibling_dir.to_str().unwrap(),
            ],
        );
        std::fs::write(
            sibling_dir.join("src/C0.java"),
            "class C0 { int changed = 1; }\n",
        )
        .unwrap();

        let host = DaemonHost::of_this_process(None).unwrap();
        for dir in [&base_dir, &sibling_dir] {
            let slot = host.workspace(CanonicalRoot::new(dir).unwrap());
            slot.run(&vlied::CallCancellation::default(), |workspace| {
                workspace
                    .check(
                        vlied::CheckRequest {
                            project_dir: dir,
                            config_path: None,
                            jobs_flag: Some(1),
                            scope: vlied::CheckScope::WorkingSet,
                            min_severity: None,
                            reporting: vlied::CheckReporting {
                                strict: false,
                                measure: vlied::Measure::default(),
                                format: vlie::cli::OutputFormat::Text,
                            },
                        },
                        |_| {},
                    )
                    .unwrap();
            })
            .unwrap()
            .unwrap();
        }

        let sibling_canon = sibling_dir.canonicalize().unwrap();
        let mut vfs = vlie_vfs::Vfs::new();
        let mut db = vlie_salsa::VlieDatabase::new();
        let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &sibling_canon);
        let store = vlied::open_store(&sibling_canon, report.model_fingerprint)
            .expect("sibling store opens");
        let entries: Vec<_> = report
            .files_indexed
            .iter()
            .map(|&id| {
                let sf = db.lookup_file(id).unwrap();
                vlie_item_tree::persist::StoreEntry {
                    path: sf.path(&db).clone(),
                    compilation: None,
                    language: sf.language(&db),
                    content_hash: sf.content_hash(&db),
                }
            })
            .collect();
        let indexes = [vlie_item_tree::persist::erased::<
            vlie_item_tree::persist::ItemTreeIndex,
        >()];
        let presence = vlie_item_tree::persist::probe_paths(&store, &entries, &indexes);
        let stored_count = report
            .files_indexed
            .iter()
            .filter(|&&id| {
                let sf = db.lookup_file(id).unwrap();
                presence.needs_attach(&db, sf)
            })
            .count();
        assert_eq!(
            stored_count, 4,
            "all 4 files in delta-attached sibling must be persisted to its LMDB store"
        );
    }
}
