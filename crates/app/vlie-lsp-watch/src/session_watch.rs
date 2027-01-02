// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Native watch sources, scanner and registration ownership per workspace.

use crate::{ConfigWatch, InputWatch, NativeTargets};
use parking_lot::RwLock;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::window_log as window;
use vlie_sync_dispatch::BuildInputs;
use vlie_vfs::{
    BackgroundScanner, ChangeKind, CoalescedEvents, Debouncer, DiskReceiver, DiskSender,
    NativeWatcher, RawFileEvent, ScanSnapshot, ScanTrigger, ScannerHandle, Vfs,
};
mod registration;
use registration::ClientCoverage;
pub use registration::{WatchReply, WatchRequest, registration_finished};

/// Default interval between background scanner passes.
pub const DEFAULT_SCANNER_INTERVAL: Duration = Duration::from_secs(30);

/// Default number of scanner passes between discovery walks (30 s × 2 = 60 s).
const DEFAULT_SCANNER_WALK_EVERY_N_CYCLES: u64 = 2;

/// The most events the buffer of changes made during indexing holds. A
/// buffer past it records loss and requests complete watch recovery, so a
/// very long scan never grows the buffer without bound.
const MAX_BUFFERED_EVENTS: usize = 65_536;

/// Filter predicate deciding whether a native file event is forwarded to the
/// disk batcher.
pub type NativeFilter = Arc<dyn Fn(&Path, ChangeKind) -> bool + Send + Sync>;

/// Callback delivering a coalesced batch of raw disk events to the session.
pub type BatchEmitter = Box<dyn FnMut(Vec<RawFileEvent>) -> bool + Send>;

/// Callback requesting the current VFS snapshot from the session loop.
pub type SnapshotRequester =
    Arc<dyn Fn(std::sync::mpsc::SyncSender<ScanSnapshot>) -> bool + Send + Sync>;

/// Settings passed when starting the background scanner for a watch generation.
pub struct ScannerSettings {
    /// Workspace folder roots to scan.
    pub roots: Vec<PathBuf>,
    /// Interval between passes when no explicit trigger is installed.
    pub interval: Duration,
    /// Number of passes between full discovery walks.
    pub walk_every_n_cycles: u64,
    /// Optional manual trigger replacing the periodic interval.
    pub trigger: Option<ScanTrigger>,
}

/// Running native watch handle; dropping stops native observation.
pub trait NativeWatchHandle: Send {
    /// Watch a directory tree recursively.
    fn watch_tree(&mut self, path: &Path) -> Result<(), String>;

    /// Watch a single file (via its parent directory).
    fn watch_file(&mut self, path: &Path) -> Result<(), String>;
}

/// Running background scanner handle; dropping stops scanning.
pub trait BackgroundScanHandle: Send {}

/// Outside-system runtime port for disk batching, native file watching,
/// background source scanning, and workspace trust queries.
pub trait WatchRuntime: Send + Sync {
    /// Start the disk batcher consuming `rx` and forwarding coalesced batches
    /// to `emit`.
    fn start_batcher(
        &self,
        rx: DiskReceiver,
        debouncer: Debouncer,
        emit: BatchEmitter,
    ) -> Result<(), String>;

    /// Start a native file watcher forwarding events accepted by `keep` into
    /// `sink`.
    fn start_native_watcher(
        &self,
        sink: DiskSender,
        keep: NativeFilter,
    ) -> Result<Box<dyn NativeWatchHandle>, String>;

    /// Start the background source scanner feeding `sink` and requesting VFS
    /// snapshots through `request_snapshot`.
    fn start_scanner(
        &self,
        vfs: &Vfs,
        sink: DiskSender,
        settings: ScannerSettings,
        request_snapshot: SnapshotRequester,
    ) -> Result<Box<dyn BackgroundScanHandle>, String>;

    /// Query whether `root` is trusted in the external trust store.
    fn is_workspace_trusted(&self, root: &Path, config_dir: Option<&Path>) -> bool;
}

struct SystemNativeWatch(NativeWatcher);

impl NativeWatchHandle for SystemNativeWatch {
    fn watch_tree(&mut self, path: &Path) -> Result<(), String> {
        self.0.watch(path).map_err(|e| e.to_string())
    }

    fn watch_file(&mut self, path: &Path) -> Result<(), String> {
        self.0.watch_file(path).map_err(|e| e.to_string())
    }
}

struct SystemScanHandle {
    _handle: ScannerHandle,
}

impl BackgroundScanHandle for SystemScanHandle {}

/// Production [`WatchRuntime`] backed by OS watchers, threads, and the
/// per-user workspace trust file on disk.
#[derive(Copy, Clone, Debug, Default)]
pub struct SystemWatchRuntime;

impl WatchRuntime for SystemWatchRuntime {
    fn start_batcher(
        &self,
        rx: DiskReceiver,
        debouncer: Debouncer,
        emit: BatchEmitter,
    ) -> Result<(), String> {
        vlie_vfs::spawn_disk_batcher(rx, debouncer, emit)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn start_native_watcher(
        &self,
        sink: DiskSender,
        keep: NativeFilter,
    ) -> Result<Box<dyn NativeWatchHandle>, String> {
        NativeWatcher::forwarding_with_kind(sink, move |path, kind| keep(path, kind))
            .map(|watcher| Box::new(SystemNativeWatch(watcher)) as Box<dyn NativeWatchHandle>)
            .map_err(|e| e.to_string())
    }

    fn start_scanner(
        &self,
        vfs: &Vfs,
        sink: DiskSender,
        settings: ScannerSettings,
        request_snapshot: SnapshotRequester,
    ) -> Result<Box<dyn BackgroundScanHandle>, String> {
        let (snapshot_tx, snapshot_rx) = std::sync::mpsc::sync_channel(16);
        std::thread::Builder::new()
            .name("vlie-lsp-snapshot-bridge".to_owned())
            .spawn(move || {
                while let Ok(reply) = snapshot_rx.recv() {
                    if !request_snapshot(reply) {
                        return;
                    }
                }
            })
            .map_err(|e| e.to_string())?;

        let discover = vlie_workspace::discover_sources(settings.roots.clone(), vfs.disk_reader());
        let mut scanner = BackgroundScanner::new(discover, sink, snapshot_tx)
            .with_roots(settings.roots)
            .with_interval(settings.interval)
            .with_walk_every_n_cycles(settings.walk_every_n_cycles);
        if let Some(trigger) = settings.trigger {
            scanner = scanner.with_trigger(trigger);
        }
        scanner
            .spawn()
            .map(|handle| {
                Box::new(SystemScanHandle { _handle: handle }) as Box<dyn BackgroundScanHandle>
            })
            .map_err(|e| e.to_string())
    }

    fn is_workspace_trusted(&self, root: &Path, config_dir: Option<&Path>) -> bool {
        vlie_sync_dispatch::is_workspace_trusted_in(root, config_dir)
    }
}

/// The server's own change sources and the generation they report under.
pub struct Watch {
    /// Outside-system runtime port for watchers, batchers, scanners, and trust.
    runtime: Arc<dyn WatchRuntime>,
    /// The generation every event of the running sources carries; a reload
    /// advances it.
    generation: u64,
    coverage: Option<ClientCoverage>,
    /// Native coverage during handoffs and for clients that cannot watch.
    /// Dropping the handle stops it.
    native: Option<Box<dyn NativeWatchHandle>>,
    native_targets: Option<NativeTargets>,
    /// The background scanner; dropping its handle stops the thread.
    scanner: Option<Box<dyn BackgroundScanHandle>>,
    /// How the disk batcher groups the watcher's and scanner's events.
    debouncer: Debouncer,
    /// How many scanner passes run between discovery walks.
    walk_every_n_cycles: u64,
    /// What runs each scanner pass instead of its interval, when set.
    trigger: Option<ScanTrigger>,
    /// The sink of the disk batcher, which the watcher and the scanner of
    /// this generation both feed. Dropping it, with theirs, ends the batcher.
    sink: Option<DiskSender>,
    /// The configuration paths the running watchers cover. The native watcher
    /// reads the shared set for every event, so changes take effect in place.
    config: Arc<RwLock<ConfigWatch>>,
    config_roots: Vec<PathBuf>,
    /// Each folder's build inputs (REQ-1132). The native watcher reads them
    /// for every event.
    inputs: Arc<RwLock<Vec<Arc<BuildInputs>>>>,
    /// What the running watchers cover of them beyond the folders' patterns.
    input_watch: InputWatch,
    /// The changes reported while indexing reads the workspace, which are
    /// replayed once the scan is installed (REQ-8633).
    buffered: CoalescedEvents,
    buffered_loss: bool,
    dropped: u64,
    extension_revision: u64,
    /// Polls trust for the current watch generation.
    trust_check: Option<tokio::task::JoinHandle<()>>,
    /// Installed extension decision shared with the polling task.
    extension_trust: Arc<AtomicBool>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(task) = self.trust_check.take() {
            task.abort();
        }
    }
}

impl Default for Watch {
    fn default() -> Self {
        Self::with_runtime(Arc::new(SystemWatchRuntime))
    }
}

impl Watch {
    /// Create a watch coordinator backed by `runtime`.
    pub fn with_runtime(runtime: Arc<dyn WatchRuntime>) -> Self {
        Watch {
            runtime,
            generation: 0,
            coverage: None,
            native: None,
            native_targets: None,
            scanner: None,
            debouncer: Debouncer::with_defaults(),
            walk_every_n_cycles: DEFAULT_SCANNER_WALK_EVERY_N_CYCLES,
            trigger: None,
            sink: None,
            config: Arc::default(),
            config_roots: Vec::new(),
            inputs: Arc::default(),
            input_watch: InputWatch::default(),
            buffered: CoalescedEvents::default(),
            buffered_loss: false,
            dropped: 0,
            extension_revision: 0,
            trust_check: None,
            extension_trust: Arc::default(),
        }
    }

    /// Whether a transport owns watch coverage.
    pub fn has_coverage(&self) -> bool {
        self.coverage.is_some()
    }

    /// Stop the watcher and the scanner and start a new generation, so
    /// nothing they reported before reaches the database that follows.
    pub fn invalidate(&mut self) {
        self.stop();
        self.generation += 1;
        if let Some(coverage) = &mut self.coverage {
            coverage.supersede();
        }
    }

    /// The generation the running sources report under, which work begun
    /// for the current database carries too.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    fn stop(&mut self) {
        self.native = None;
        self.native_targets = None;
        self.scanner = None;
        self.sink = None;
        self.dropped = 0;
        if let Some(task) = self.trust_check.take() {
            task.abort();
        }
    }

    /// The trust decision currently installed in the database.
    pub fn extension_trust(&self) -> bool {
        self.extension_trust.load(Ordering::Acquire)
    }

    /// Remember the trust decision currently installed in the database.
    pub fn set_extension_trust(&self, trusted: bool) {
        self.extension_trust.store(trusted, Ordering::Release);
    }

    /// Supersede any extension-configuration recovery that read an older
    /// input, even when the new extension descriptors have the same names.
    pub fn bump_extension_revision(&mut self) -> u64 {
        self.extension_revision += 1;
        self.extension_revision
    }

    /// Coalesce events while indexing. Once loss is known, a complete
    /// recovery supersedes the whole buffer, including subsequent events.
    pub fn buffer(&mut self, events: Vec<RawFileEvent>) {
        if self.buffered_loss {
            return;
        }
        for event in events {
            self.buffered.push(event);
            if self.buffered.len() > MAX_BUFFERED_EVENTS {
                self.record_loss();
                break;
            }
        }
    }

    /// Release a departed transport, including all its registration state.
    /// Returns whether the remaining workspace needs a new watch owner.
    pub fn disconnected(&mut self, owner: u64) -> bool {
        if self
            .coverage
            .as_ref()
            .is_some_and(|coverage| coverage.owner() == owner)
        {
            self.coverage = None;
            self.invalidate();
            return true;
        }
        false
    }

    fn client(&self, fallback: &Client) -> Client {
        self.coverage
            .as_ref()
            .map_or_else(|| fallback.clone(), ClientCoverage::client)
    }

    /// Current configuration watch coverage.
    pub fn configuration(&self) -> parking_lot::RwLockReadGuard<'_, ConfigWatch> {
        self.config.read()
    }

    /// The number of the installed extension configuration revision.
    pub fn extension_revision(&self) -> u64 {
        self.extension_revision
    }

    /// Mark the buffer as having lost coverage; a full recovery replaces it.
    pub fn record_loss(&mut self) {
        self.buffered.clear();
        self.buffered_loss = true;
    }

    /// Take the queued events and whether full coverage must be recovered.
    pub fn take_buffered(&mut self) -> (Vec<RawFileEvent>, bool) {
        (
            self.buffered.take(),
            std::mem::take(&mut self.buffered_loss),
        )
    }

    /// Drop the buffered changes, because a scan that reads the disk after
    /// them replaces what they would have changed.
    pub fn discard_buffered(&mut self) {
        self.buffered.clear();
        self.buffered_loss = false;
    }

    /// Override the debouncer that batches disk events.
    pub fn set_debouncer(&mut self, debouncer: Debouncer) {
        self.debouncer = debouncer;
    }

    /// Override how many scanner passes run between discovery walks.
    pub fn set_walk_every_n_cycles(&mut self, cycles: u64) {
        self.walk_every_n_cycles = cycles.max(1);
    }

    /// Run each scanner pass when `trigger` asks instead of on an interval.
    pub fn set_trigger(&mut self, trigger: ScanTrigger) {
        self.trigger = Some(trigger);
    }
}

impl Watch {
    /// Start the batcher and coverage for the newly selected watch generation.
    pub fn start_coverage(
        &mut self,
        owner: u64,
        client: &Client,
        roots: &[PathBuf],
        mut config: ConfigWatch,
    ) {
        if self.coverage.is_none() {
            self.coverage = Some(ClientCoverage::new(owner, client.clone()));
        }
        let (disk_tx, disk_rx) = vlie_vfs::disk_channel(vlie_vfs::DISK_EVENT_CHANNEL_CAPACITY);
        if self.config_roots == roots {
            let previous = self.configuration();
            config.retain_projects(&previous);
            config.retain_extensions(&previous);
        }
        self.config_roots = roots.to_vec();
        *self.config.write() = config;
        let generation = self.generation;
        let transport = self.client(client);
        let emit: BatchEmitter = Box::new(move |events: Vec<RawFileEvent>| {
            transport.emit(DiskChanged { generation, events }).is_ok()
        });
        match self.runtime.start_batcher(disk_rx, self.debouncer, emit) {
            Ok(()) => {
                self.sink = Some(disk_tx);
                registration::coverage_changed(self, roots, client);
            }
            Err(e) => {
                window::log_error(client, format!("the disk batcher didn't start: {e}"));
                self.stop();
            }
        }
    }

    /// Cover what the configuration names `now`, without a new generation.
    pub fn refresh_config(&mut self, roots: &[PathBuf], client: &Client, mut now: ConfigWatch) {
        {
            let mut current = self.config.write();
            // A removed or shadowed ancestor may take effect again before the
            // next watch generation begins, so keep its explicit coverage.
            now.retain_projects(&current);
            if *current == now {
                return;
            }
            *current = now;
        }
        registration::coverage_changed(self, roots, client);
    }

    /// Resume background source scanning and trust monitoring for the installed database.
    pub fn start_scanner(&mut self, roots: &[PathBuf], client: &Client, vfs: &Vfs) {
        if let Some(sink) = self.sink.clone() {
            spawn_background_scanner(self, roots, client, vfs, sink);
        }
    }

    /// Cover each folder's build `inputs`, as the latest freshness check found
    /// them. Returns whether places beyond the folders' patterns changed.
    pub fn watch_inputs(
        &mut self,
        roots: &[PathBuf],
        client: &Client,
        inputs: Vec<Arc<BuildInputs>>,
    ) -> bool {
        let now = InputWatch::of(roots, &inputs);
        *self.inputs.write() = inputs;
        let changed = self.input_watch != now;
        self.input_watch = now;
        // Even with the same inputs, a newly created external ancestor can make a
        // deeper native watch possible.
        registration::coverage_changed(self, roots, client);
        changed
    }

    /// Poll the external trust list off the server loop and wake it only when
    /// the installed decision differs from the current decision.
    pub fn start_trust_checks(
        &mut self,
        root: PathBuf,
        config_dir: Option<PathBuf>,
        client: &Client,
    ) {
        if let Some(task) = self.trust_check.take() {
            task.abort();
        }
        let client = self.client(client);
        let installed = self.extension_trust.clone();
        let runtime = Arc::clone(&self.runtime);
        let generation = self.generation;
        self.trust_check = Some(vlie_runtime::context::spawn(async move {
            let mut ticks = tokio::time::interval(TRUST_CHECK_INTERVAL);
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                ticks.tick().await;
                let runtime = Arc::clone(&runtime);
                let root = root.clone();
                let config_dir = config_dir.clone();
                let Ok(trusted) = tokio::task::spawn_blocking(move || {
                    runtime.is_workspace_trusted(&root, config_dir.as_deref())
                })
                .await
                else {
                    return;
                };
                if trusted != installed.load(Ordering::Acquire)
                    && client.emit(TrustCheck { generation }).is_err()
                {
                    return;
                }
            }
        }));
    }
}

/// Maximum polling delay for noticing a grant or revocation while idle.
const TRUST_CHECK_INTERVAL: Duration = Duration::from_secs(1);

/// A periodic check of the external per-user trust list.
pub struct TrustCheck {
    /// Generation of the watch that polled the list.
    pub generation: u64,
}

/// Changes the server's own watcher or background scanner saw on disk,
/// batched, for the main loop, with the watch generation that saw them.
pub struct DiskChanged {
    /// Generation of the reporting source.
    pub generation: u64,
    /// Coalesced changes reported by that source.
    pub events: Vec<RawFileEvent>,
}

/// The background scanner's request for the VFS's snapshot, answered on
/// the main loop, with the watch generation of the scanner that asks.
pub struct ScannerSnapshotRequested {
    /// Generation of the requesting scanner.
    pub generation: u64,
    /// Sink of the requested snapshot.
    pub reply: std::sync::mpsc::SyncSender<ScanSnapshot>,
}

/// Take a batch from the server's own watcher or scanner, unless a reload
/// started a new generation since they saw it.
pub fn classify_events(
    watch: &mut Watch,
    roots: &[PathBuf],
    DiskChanged { generation, events }: DiskChanged,
) -> Option<(bool, Vec<RawFileEvent>)> {
    if generation != watch.generation {
        tracing::debug!(
            "dropped {} disk event(s) of watch generation {generation}",
            events.len()
        );
        return None;
    }
    let external_trees = watch.input_watch.trees();
    if !external_trees.is_empty()
        && events.iter().any(|event| {
            matches!(
                event.kind,
                vlie_vfs::ChangeKind::Created | vlie_vfs::ChangeKind::Deleted
            ) && external_trees.contains(&Vfs::canonical_path(&event.path))
        })
    {
        // A replaced external tree needs a fresh recursive watch even if
        // its pathname and the model's declared inputs have not changed.
        watch.native_targets = None;
    }
    let dropped = watch.sink.as_ref().map_or(0, DiskSender::dropped);
    let lost = dropped != watch.dropped;
    watch.dropped = dropped;
    let roots: BTreeSet<_> = roots
        .iter()
        .flat_map(|root| [root.clone(), Vfs::canonical_path(root)])
        .collect();
    let root_rescan = events
        .iter()
        .any(|event| event.kind == vlie_vfs::ChangeKind::Created && roots.contains(&event.path));
    let events = events
        .into_iter()
        .filter(|event| {
            !(root_rescan
                && event.kind == vlie_vfs::ChangeKind::Created
                && roots.contains(&event.path))
        })
        .collect();
    Some((lost || root_rescan, events))
}

/// Answer the scanner of the current generation with the VFS's snapshot; a
/// scanner of an earlier one gets no answer and stops.
pub fn snapshot_requested(
    watch: &Watch,
    vfs: &Vfs,
    ScannerSnapshotRequested { generation, reply }: ScannerSnapshotRequested,
) {
    if generation == watch.generation {
        let _ = reply.send(vfs.snapshot_for_scanner());
    }
}

/// Watch every folder with the server's own watcher, feeding `disk_tx`.
fn watch_natively(watch: &mut Watch, roots: &[PathBuf], client: &Client, disk_tx: DiskSender) {
    // The extensions' configuration files pass too, and each imported file
    // no folder holds is watched itself, never its directory's tree
    // (REQ-1497).
    let config = watch.config.clone();
    let targets = NativeTargets::of(roots, &config.read(), &watch.input_watch);
    if watch.native_targets.as_ref() == Some(&targets) {
        return;
    }
    let root_paths: Vec<_> = roots
        .iter()
        .flat_map(|root| [root.clone(), Vfs::canonical_path(root)])
        .collect();
    let inputs = watch.inputs.clone();
    let keep: NativeFilter = Arc::new(move |path: &Path, kind: ChangeKind| {
        if inputs.read().iter().any(|inputs| inputs.affected_by(path)) {
            return true;
        }
        config.read().covers_native_event(&root_paths, path, kind)
    });
    let mut watcher = match watch.runtime.start_native_watcher(disk_tx, keep) {
        Ok(watcher) => watcher,
        Err(e) => {
            window::log_error(
                client,
                format!(
                    "the file watcher didn't start, so changes on disk reach the server only through the editor and the background scanner: {e}"
                ),
            );
            return;
        }
    };
    let mut complete = true;
    for root in &targets.trees {
        if let Err(e) = watcher.watch_tree(root) {
            complete = false;
            window::log_error(
                client,
                format!("the file watcher can't watch {}: {e}", root.display()),
            );
        }
    }
    for file in &targets.files {
        if let Err(e) = watcher.watch_file(file) {
            complete = false;
            window::log_error(
                client,
                format!("the file watcher can't watch {}: {e}", file.display()),
            );
        }
    }
    watch.native_targets = complete.then_some(targets);
    watch.native = Some(watcher);
}

/// Spawn [`BackgroundScanner`] over every folder, discovering new sources
/// as indexing does, feeding `disk_tx` and asking the main loop for the
/// VFS's snapshot.
fn spawn_background_scanner(
    watch: &mut Watch,
    roots: &[PathBuf],
    client: &Client,
    vfs: &Vfs,
    disk_tx: DiskSender,
) {
    if roots.is_empty() {
        return;
    }
    let generation = watch.generation;
    let transport = watch.client(client);
    let request_snapshot: SnapshotRequester = Arc::new(move |reply| {
        transport
            .emit(ScannerSnapshotRequested { generation, reply })
            .is_ok()
    });
    let settings = ScannerSettings {
        roots: roots.to_vec(),
        interval: DEFAULT_SCANNER_INTERVAL,
        walk_every_n_cycles: watch.walk_every_n_cycles,
        trigger: watch.trigger.clone(),
    };
    match watch
        .runtime
        .start_scanner(vfs, disk_tx, settings, request_snapshot)
    {
        Ok(handle) => watch.scanner = Some(handle),
        Err(e) => window::log_error(client, format!("the background scanner didn't start: {e}")),
    }
}
