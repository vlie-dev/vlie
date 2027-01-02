// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory [`WatchRuntime`] substitute for deterministic `vlie-lsp-watch`
//! unit tests without OS file watchers, scanner timers, or disk trust files.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::time::Duration;

use parking_lot::Mutex;
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_lsp_watch::session_watch::{
    BackgroundScanHandle, BatchEmitter, NativeFilter, NativeWatchHandle, ScannerSettings,
    SnapshotRequester, WatchRuntime,
};
use vlie_vfs::{ChangeKind, Debouncer, DiskReceiver, DiskSender, RawFileEvent, ScanSnapshot, Vfs};

/// Snapshot of the active scanner configuration recorded by [`MockWatchRuntime`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedScanner {
    /// Workspace roots passed to `start_scanner`.
    pub roots: Vec<PathBuf>,
    /// Periodic interval passed to `start_scanner`.
    pub interval: Duration,
    /// Walk cadence passed to `start_scanner`.
    pub walk_every_n_cycles: u64,
    /// Whether an explicit trigger was configured.
    pub has_trigger: bool,
}

struct ActiveNative {
    id: u64,
    sink: DiskSender,
    keep: NativeFilter,
    trees: Vec<PathBuf>,
    files: Vec<PathBuf>,
}

struct ActiveScanner {
    id: u64,
    sink: DiskSender,
    recorded: RecordedScanner,
    passes: u64,
    request_snapshot: SnapshotRequester,
}

/// Pending scanner pass waiting for the session loop to answer its snapshot
/// request before emitting discovered sources.
pub struct MockScannerPass {
    reply_rx: Receiver<ScanSnapshot>,
    sink: DiskSender,
    roots: Vec<PathBuf>,
    should_walk: bool,
    virtual_sources: BTreeSet<PathBuf>,
}

impl MockScannerPass {
    /// Complete the scanner pass once the session loop has replied (or dropped
    /// the stale request). Returns how many `Created` events were queued.
    pub fn finish(self) -> usize {
        let Ok(snapshot) = self.reply_rx.try_recv() else {
            return 0;
        };
        if !self.should_walk {
            return 0;
        }
        let known: FxHashSet<&Path> = snapshot.files.iter().map(|f| f.path.as_path()).collect();
        let mut emitted = 0;
        for source in &self.virtual_sources {
            if self.roots.iter().any(|root| source.starts_with(root))
                && !known.contains(source.as_path())
                && self.sink.send(RawFileEvent {
                    path: source.clone(),
                    kind: ChangeKind::Created,
                })
            {
                emitted += 1;
            }
        }
        emitted
    }
}

#[derive(Default)]
struct State {
    batcher_error: Option<String>,
    native_error: Option<String>,
    scanner_error: Option<String>,
    fail_watch_tree: FxHashMap<PathBuf, String>,
    fail_watch_file: FxHashMap<PathBuf, String>,
    active_native: Option<ActiveNative>,
    active_scanner: Option<ActiveScanner>,
    native_starts: u64,
    scanner_starts: u64,
    virtual_sources: BTreeSet<PathBuf>,
    trusted_roots: FxHashSet<PathBuf>,
}

/// Deterministic in-memory [`WatchRuntime`] substitute.
#[derive(Default)]
pub struct MockWatchRuntime {
    state: Arc<Mutex<State>>,
    next_id: AtomicU64,
}

impl MockWatchRuntime {
    /// Create a fresh in-memory watch runtime.
    pub fn new() -> Self {
        Self::default()
    }

    /// Script a failure returned by the next [`WatchRuntime::start_batcher`].
    pub fn set_batcher_error(&self, error: Option<String>) {
        self.state.lock().batcher_error = error;
    }

    /// Script a failure returned by [`WatchRuntime::start_native_watcher`].
    pub fn set_native_error(&self, error: Option<String>) {
        self.state.lock().native_error = error;
    }

    /// Script a failure returned by [`WatchRuntime::start_scanner`].
    pub fn set_scanner_error(&self, error: Option<String>) {
        self.state.lock().scanner_error = error;
    }

    /// Script a failure when watching `path` as a recursive tree.
    pub fn fail_watch_tree(&self, path: impl Into<PathBuf>, message: impl Into<String>) {
        self.state
            .lock()
            .fail_watch_tree
            .insert(path.into(), message.into());
    }

    /// Clear any scripted tree-watch failure for `path`.
    pub fn clear_watch_tree_failure(&self, path: &Path) {
        self.state.lock().fail_watch_tree.remove(path);
    }

    /// Script a failure when watching `path` as an individual file target.
    pub fn fail_watch_file(&self, path: impl Into<PathBuf>, message: impl Into<String>) {
        self.state
            .lock()
            .fail_watch_file
            .insert(path.into(), message.into());
    }

    /// Register a virtual source file visible to scanner walks.
    pub fn add_virtual_source(&self, path: impl Into<PathBuf>) {
        self.state.lock().virtual_sources.insert(path.into());
    }

    /// Remove a virtual source file from scanner walks.
    pub fn remove_virtual_source(&self, path: &Path) {
        self.state.lock().virtual_sources.remove(path);
    }

    /// Mark `root` trusted or untrusted in the in-memory trust store.
    pub fn set_trusted(&self, root: impl Into<PathBuf>, trusted: bool) {
        let root = root.into();
        let mut state = self.state.lock();
        if trusted {
            state.trusted_roots.insert(root);
        } else {
            state.trusted_roots.remove(&root);
        }
    }

    /// Whether a native watch handle is currently active.
    pub fn is_native_active(&self) -> bool {
        self.state.lock().active_native.is_some()
    }

    /// Total number of native watchers started.
    pub fn native_start_count(&self) -> u64 {
        self.state.lock().native_starts
    }

    /// Currently watched recursive trees on the active native watcher.
    pub fn watched_trees(&self) -> Vec<PathBuf> {
        self.state
            .lock()
            .active_native
            .as_ref()
            .map(|active| active.trees.clone())
            .unwrap_or_default()
    }

    /// Currently watched individual files on the active native watcher.
    pub fn watched_files(&self) -> Vec<PathBuf> {
        self.state
            .lock()
            .active_native
            .as_ref()
            .map(|active| active.files.clone())
            .unwrap_or_default()
    }

    /// Whether a background scanner handle is currently active.
    pub fn is_scanner_active(&self) -> bool {
        self.state.lock().active_scanner.is_some()
    }

    /// Settings recorded for the currently active scanner, if any.
    pub fn scanner_settings(&self) -> Option<RecordedScanner> {
        self.state
            .lock()
            .active_scanner
            .as_ref()
            .map(|active| active.recorded.clone())
    }

    /// Deliver a simulated OS file event through the active native watcher.
    /// Returns `true` when an active native watcher watched the path's tree or
    /// file parent and its filter accepted `(path, kind)`.
    pub fn emit_native(&self, path: &Path, kind: ChangeKind) -> bool {
        let Some((sink, keep, watched)) = ({
            let state = self.state.lock();
            state.active_native.as_ref().map(|active| {
                let in_tree = active.trees.iter().any(|tree| path.starts_with(tree));
                let in_file_parent = active.files.iter().any(|file| {
                    path == file || path.parent().is_some() && path.parent() == file.parent()
                });
                (
                    active.sink.clone(),
                    Arc::clone(&active.keep),
                    in_tree || in_file_parent,
                )
            })
        }) else {
            return false;
        };
        if !watched || !keep(path, kind) {
            return false;
        }
        sink.send(RawFileEvent {
            path: path.to_path_buf(),
            kind,
        })
    }

    /// Begin one deterministic scanner pass by requesting a VFS snapshot from
    /// the session loop. Returns `None` if no scanner is active.
    pub fn request_scanner_snapshot(&self) -> Option<MockScannerPass> {
        let (request_snapshot, sink, roots, should_walk, virtual_sources) = {
            let mut state = self.state.lock();
            let virtual_sources = state.virtual_sources.clone();
            let active = state.active_scanner.as_mut()?;
            active.passes += 1;
            let cadence = active.recorded.walk_every_n_cycles.max(1);
            let should_walk = active.passes % cadence == 0;
            (
                Arc::clone(&active.request_snapshot),
                active.sink.clone(),
                active.recorded.roots.clone(),
                should_walk,
                virtual_sources,
            )
        };
        let (reply_tx, reply_rx) = std::sync::mpsc::sync_channel(1);
        if !request_snapshot(reply_tx) {
            return None;
        }
        Some(MockScannerPass {
            reply_rx,
            sink,
            roots,
            should_walk,
            virtual_sources,
        })
    }
}

struct MockNativeHandle {
    id: u64,
    state: Arc<Mutex<State>>,
}

impl NativeWatchHandle for MockNativeHandle {
    fn watch_tree(&mut self, path: &Path) -> Result<(), String> {
        let mut state = self.state.lock();
        if let Some(error) = state.fail_watch_tree.get(path).cloned() {
            return Err(error);
        }
        if let Some(active) = state.active_native.as_mut()
            && active.id == self.id
            && !active.trees.iter().any(|existing| existing == path)
        {
            active.trees.push(path.to_path_buf());
        }
        Ok(())
    }

    fn watch_file(&mut self, path: &Path) -> Result<(), String> {
        let mut state = self.state.lock();
        if let Some(error) = state.fail_watch_file.get(path).cloned() {
            return Err(error);
        }
        if let Some(active) = state.active_native.as_mut()
            && active.id == self.id
            && !active.files.iter().any(|existing| existing == path)
        {
            active.files.push(path.to_path_buf());
        }
        Ok(())
    }
}

impl Drop for MockNativeHandle {
    fn drop(&mut self) {
        let mut state = self.state.lock();
        if state
            .active_native
            .as_ref()
            .is_some_and(|active| active.id == self.id)
        {
            state.active_native = None;
        }
    }
}

struct MockScanHandle {
    id: u64,
    state: Arc<Mutex<State>>,
}

impl BackgroundScanHandle for MockScanHandle {}

impl Drop for MockScanHandle {
    fn drop(&mut self) {
        let mut state = self.state.lock();
        if state
            .active_scanner
            .as_ref()
            .is_some_and(|active| active.id == self.id)
        {
            state.active_scanner = None;
        }
    }
}

impl WatchRuntime for MockWatchRuntime {
    fn start_batcher(
        &self,
        rx: DiskReceiver,
        _debouncer: Debouncer,
        mut emit: BatchEmitter,
    ) -> Result<(), String> {
        if let Some(error) = self.state.lock().batcher_error.clone() {
            return Err(error);
        }
        std::thread::Builder::new()
            .name("vlie-mock-disk-batcher".to_owned())
            .spawn(move || {
                while let Ok(first) = rx.recv_event_timeout(Duration::MAX) {
                    let mut batch = vec![first];
                    while let Ok(event) = rx.try_recv_event() {
                        batch.push(event);
                    }
                    if !emit(batch) {
                        break;
                    }
                }
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn start_native_watcher(
        &self,
        sink: DiskSender,
        keep: NativeFilter,
    ) -> Result<Box<dyn NativeWatchHandle>, String> {
        let mut state = self.state.lock();
        if let Some(error) = state.native_error.clone() {
            return Err(error);
        }
        let id = self.next_id.fetch_add(1, Ordering::AcqRel) + 1;
        state.native_starts += 1;
        state.active_native = Some(ActiveNative {
            id,
            sink,
            keep,
            trees: Vec::new(),
            files: Vec::new(),
        });
        Ok(Box::new(MockNativeHandle {
            id,
            state: Arc::clone(&self.state),
        }))
    }

    fn start_scanner(
        &self,
        _vfs: &Vfs,
        sink: DiskSender,
        settings: ScannerSettings,
        request_snapshot: SnapshotRequester,
    ) -> Result<Box<dyn BackgroundScanHandle>, String> {
        let mut state = self.state.lock();
        if let Some(error) = state.scanner_error.clone() {
            return Err(error);
        }
        let id = self.next_id.fetch_add(1, Ordering::AcqRel) + 1;
        state.scanner_starts += 1;
        state.active_scanner = Some(ActiveScanner {
            id,
            sink,
            recorded: RecordedScanner {
                roots: settings.roots,
                interval: settings.interval,
                walk_every_n_cycles: settings.walk_every_n_cycles,
                has_trigger: settings.trigger.is_some(),
            },
            passes: 0,
            request_snapshot,
        });
        Ok(Box::new(MockScanHandle {
            id,
            state: Arc::clone(&self.state),
        }))
    }

    fn is_workspace_trusted(&self, root: &Path, _config_dir: Option<&Path>) -> bool {
        self.state.lock().trusted_roots.contains(root)
    }
}
