// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How the server learns of changes on disk (SPC-0140, SPC-0266): the
//! client's watchers or the server's own, the background scanner, and the
//! extensions' configuration watch.
//!
//! Everything the server's own watcher and scanner report carries the
//! watch generation it was started under. A reload replaces the database
//! and starts a new generation, so a batch the old watcher or scanner had
//! buffered, such as one debounced across a folder's removal, is dropped
//! rather than applied to the new database (REQ-9862).
//!
//! Native watching starts before indexing walks the folders, and remains
//! active until the client confirms current coverage. The changes reported
//! while the walk and the scan are in flight wait
//! in a buffer, and the server replays them once the scan is installed, in
//! the order they arrived (REQ-8633). Event loss and watch handoffs recover
//! all covered inputs as well as source membership. A reload or later
//! indexing drops the buffer because the scan reads after those changes.

use std::collections::BTreeSet;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use parking_lot::RwLock;
use vlie_sync_dispatch::BuildInputs;
use vlie_vfs::{
    BackgroundScanner, CoalescedEvents, Debouncer, DiskSender, NativeWatcher, RawFileEvent,
    ScanSnapshot, ScanTrigger, ScannerHandle, Vfs,
};

use crate::bridge::Client;
use crate::router::Router;
use crate::server::ServerState;
use crate::window;
use crate::workspace::files_changed;
use vlie_lsp_watch::{ConfigWatch, InputWatch, NativeTargets};

mod registration;

use self::registration::ClientCoverage;
pub use registration::{RegistrationPhase, WatchReply, WatchRequest, registration_finished};
#[cfg(feature = "test-utils")]
pub use registration::RegistrationState;

/// Default interval between background scanner passes.
const DEFAULT_SCANNER_INTERVAL: Duration = Duration::from_secs(30);

/// Default number of scanner passes between discovery walks (30 s × 2 = 60 s).
const DEFAULT_SCANNER_WALK_EVERY_N_CYCLES: u64 = 2;

/// The most events the buffer of changes made during indexing holds. A
/// buffer past it records loss and requests complete watch recovery, so a
/// very long scan never grows the buffer without bound.
pub const MAX_BUFFERED_EVENTS: usize = 65_536;

/// The server's own change sources and the generation they report under.
pub struct Watch {
    /// The generation every event of the running sources carries; a reload
    /// advances it.
    generation: u64,
    coverage: Option<ClientCoverage>,
    /// Native coverage during handoffs and for clients that cannot watch.
    /// Dropping the handle stops it.
    native: Option<NativeWatcher>,
    native_targets: Option<NativeTargets>,
    /// The background scanner; dropping its handle stops the thread.
    scanner: Option<ScannerHandle>,
    /// How the disk batcher groups the watcher's and scanner's events.
    debouncer: Debouncer,
    /// How often the scanner runs a pass when no trigger paces it.
    scanner_interval: Duration,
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
        Watch {
            generation: 0,
            coverage: None,
            native: None,
            native_targets: None,
            scanner: None,
            debouncer: Debouncer::with_defaults(),
            scanner_interval: DEFAULT_SCANNER_INTERVAL,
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
}

impl Watch {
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

    fn client(&self, state: &ServerState) -> Client {
        self.coverage
            .as_ref()
            .map_or_else(|| state.client.clone(), ClientCoverage::client)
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
        (self.buffered.take(), std::mem::take(&mut self.buffered_loss))
    }

    /// Whether the background scanner runs.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn scanner_running(&self) -> bool {
        self.scanner.is_some()
    }

    /// Observe the registration handshake without changing the watch state.
    #[cfg(feature = "test-utils")]
    pub fn registration_state(&self) -> Option<RegistrationState> {
        self.coverage.as_ref().map(ClientCoverage::state)
    }

    /// Observe actual native coverage for downstream deterministic tests.
    #[cfg(feature = "test-utils")]
    pub fn native_running(&self) -> bool {
        self.native.is_some()
    }

    /// Observe the installed native watch targets.
    #[cfg(feature = "test-utils")]
    pub fn native_targets(&self) -> Option<&NativeTargets> {
        self.native_targets.as_ref()
    }

    /// Observe whether the trust monitor has been started.
    #[cfg(feature = "test-utils")]
    pub fn trust_monitor_running(&self) -> bool {
        self.trust_check.is_some()
    }

    /// Observe the number of coalesced events held during indexing.
    #[cfg(feature = "test-utils")]
    pub fn buffered_len(&self) -> usize {
        self.buffered.len()
    }

    /// Observe whether indexing must recover coverage after event loss.
    #[cfg(feature = "test-utils")]
    pub fn buffered_loss(&self) -> bool {
        self.buffered_loss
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

    /// Override the interval between scanner passes.
    pub fn set_scanner_interval(&mut self, interval: Duration) {
        self.scanner_interval = interval;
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

/// Start native coverage and the batcher before indexing walks. A client
/// registration can take over only after acknowledging current coverage.
pub fn begin(state: &mut ServerState) {
    state.workspace.watch.invalidate();
    state.workspace.build_prompts.pause();
    crate::window::build_sync::replay(state);
    if state.workspace.watch.coverage.is_none() {
        state.workspace.watch.coverage = Some(ClientCoverage::new(
            state.connection_id,
            state.client.clone(),
        ));
    }
    let (disk_tx, disk_rx) = vlie_vfs::disk_channel(vlie_vfs::DISK_EVENT_CHANNEL_CAPACITY);
    let mut config = config_watch(state);
    if state.project_config().is_none() {
        config.set_names(vlie_workspace_extensions::ConfigNames::bundled());
    }
    if state.workspace.watch.config_roots == state.roots {
        let previous = state.workspace.watch.configuration();
        config.retain_projects(&previous);
        config.retain_extensions(&previous);
    }
    state.workspace.watch.config_roots.clone_from(&state.roots);
    *state.workspace.watch.config.write() = config;
    let generation = state.workspace.watch.generation;
    let client = state.workspace.watch.client(state);
    let emit =
        move |events: Vec<RawFileEvent>| client.emit(DiskChanged { generation, events }).is_ok();
    match vlie_vfs::spawn_disk_batcher(disk_rx, state.workspace.watch.debouncer, emit) {
        Ok(_) => {
            state.workspace.watch.sink = Some(disk_tx);
            registration::coverage_changed(state);
        }
        Err(e) => {
            window::log_error(&state.client, format!("the disk batcher didn't start: {e}"));
            state.workspace.watch.stop();
        }
    }
}

/// Start the background scanner, once indexing has installed what it read,
/// for a change no watcher reported or one the operating system dropped
/// (REQ-1095, REQ-8259). The watchers started before indexing keep running,
/// and cover what the extensions the indexing loaded read (REQ-1497).
pub fn indexed(state: &mut ServerState) {
    refresh_config_watch(state);
    start_scanner(state);
}

/// Update watchers when the active project or extension configuration files
/// change. The native watcher covers new names and external files in place;
/// a client registers again.
pub fn refresh_config_watch(state: &mut ServerState) {
    let mut now = config_watch(state);
    {
        let mut current = state.workspace.watch.config.write();
        // A removed or shadowed ancestor may take effect again before the
        // next watch generation begins, so keep its explicit coverage.
        now.retain_projects(&current);
        if *current == now {
            return;
        }
        *current = now;
    }
    registration::coverage_changed(state);
}

/// Resume background source scanning and trust monitoring for the installed database.
pub fn start_scanner(state: &mut ServerState) {
    if let Some(sink) = state.workspace.watch.sink.clone() {
        spawn_background_scanner(state, sink);
    }
    start_trust_checks(state);
}

/// Replay changes after indexing, or recover all coverage after event loss.
pub fn replay_buffered(state: &mut ServerState) {
    let (events, lost) = state.workspace.watch.take_buffered();
    if lost {
        recover(state);
    } else {
        files_changed(state, events.into_iter().map(|e| (e.path, e.kind)));
    }
}

/// Hold changes while indexing reads the workspace.
pub fn buffer_changes(state: &mut ServerState, events: Vec<RawFileEvent>) {
    state.workspace.watch.buffer(events);
}

/// Restore the state that could have changed without a report. Source and
/// build discovery run on disk jobs. Configuration reload uses the same
/// effective configuration and baseline mechanism as individual events.
fn recover(state: &mut ServerState) {
    if state.workspace.scanning_sources {
        state.workspace.watch.record_loss();
        return;
    }
    if state.reload_project_configs(|_| true) {
        crate::delivery::configuration_changed(state);
    }
    refresh_config_watch(state);
    recover_extension_config(state);
    let roots = state.roots.clone();
    crate::staleness::refresh(state, roots.clone());
    crate::disk_sync::sync_paths(
        state,
        roots.into_iter().map(|root| {
            let kind = if root.exists() {
                vlie_vfs::ChangeKind::Created
            } else {
                vlie_vfs::ChangeKind::Deleted
            };
            (root, kind)
        }),
    );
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
pub fn disk_changed(state: &mut ServerState, DiskChanged { generation, events }: DiskChanged) {
    if generation != state.workspace.watch.generation {
        tracing::debug!(
            "dropped {} disk event(s) of watch generation {generation}",
            events.len()
        );
        return;
    }
    let external_trees = state.workspace.watch.input_watch.trees();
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
        state.workspace.watch.native_targets = None;
    }
    let dropped = state
        .workspace
        .watch
        .sink
        .as_ref()
        .map_or(0, DiskSender::dropped);
    let lost = dropped != state.workspace.watch.dropped;
    state.workspace.watch.dropped = dropped;
    let roots: BTreeSet<_> = state
        .roots
        .iter()
        .flat_map(|root| [root.clone(), Vfs::canonical_path(root)])
        .collect();
    let root_rescan = events
        .iter()
        .any(|event| event.kind == vlie_vfs::ChangeKind::Created && roots.contains(&event.path));
    if lost || root_rescan {
        recover(state);
    }
    files_changed(
        state,
        events
            .into_iter()
            .filter(|event| {
                !(root_rescan
                    && event.kind == vlie_vfs::ChangeKind::Created
                    && roots.contains(&event.path))
            })
            .map(|event| (event.path, event.kind)),
    );
}

/// Answer the scanner of the current generation with the VFS's snapshot; a
/// scanner of an earlier one gets no answer and stops.
pub fn snapshot_requested(
    state: &ServerState,
    ScannerSnapshotRequested { generation, reply }: ScannerSnapshotRequested,
) {
    if generation == state.workspace.watch.generation {
        let _ = reply.send(state.workspace.vfs.snapshot_for_scanner());
    }
}

/// Watch every folder with the server's own watcher, feeding `disk_tx`.
/// Returns `true` if the watcher started.
fn watch_natively(state: &mut ServerState, disk_tx: DiskSender) -> bool {
    // The extensions' configuration files pass too, and each imported file
    // no folder holds is watched itself, never its directory's tree
    // (REQ-1497).
    let config = state.workspace.watch.config.clone();
    let targets = NativeTargets::of(
        &state.roots,
        &config.read(),
        &state.workspace.watch.input_watch,
    );
    if state.workspace.watch.native_targets.as_ref() == Some(&targets) {
        return true;
    }
    let root_paths: Vec<_> = state
        .roots
        .iter()
        .flat_map(|root| [root.clone(), Vfs::canonical_path(root)])
        .collect();
    let inputs = state.workspace.watch.inputs.clone();
    let keep = move |path: &Path| {
        if inputs.read().iter().any(|inputs| inputs.affected_by(path)) {
            return true;
        }
        config.read().covers_native_event(&root_paths, path)
    };
    let mut watcher = match NativeWatcher::forwarding(disk_tx, keep) {
        Ok(watcher) => watcher,
        Err(e) => {
            window::log_error(
                &state.client,
                format!(
                    "the file watcher didn't start, so changes on disk reach the server only through the editor and the background scanner: {e}"
                ),
            );
            return false;
        }
    };
    let mut complete = true;
    for root in &targets.trees {
        if let Err(e) = watcher.watch(root) {
            complete = false;
            window::log_error(
                &state.client,
                format!("the file watcher can't watch {}: {e}", root.display()),
            );
        }
    }
    for file in &targets.files {
        if let Err(e) = watcher.watch_file(file) {
            complete = false;
            window::log_error(
                &state.client,
                format!("the file watcher can't watch {}: {e}", file.display()),
            );
        }
    }
    state.workspace.watch.native_targets = complete.then_some(targets);
    state.workspace.watch.native = Some(watcher);
    true
}

/// Spawn [`BackgroundScanner`] over every folder, discovering new sources
/// as indexing does, feeding `disk_tx` and asking the main loop for the
/// VFS's snapshot. Returns `true` if the scanner started.
fn spawn_background_scanner(state: &mut ServerState, disk_tx: DiskSender) -> bool {
    if state.roots.is_empty() {
        return false;
    }
    let generation = state.workspace.watch.generation;
    let (snapshot_tx, snapshot_rx) = std::sync::mpsc::sync_channel(16);
    let client = state.workspace.watch.client(state);
    let bridge = std::thread::Builder::new()
        .name("vlie-lsp-snapshot-bridge".to_owned())
        .spawn(move || {
            while let Ok(reply) = snapshot_rx.recv() {
                if client
                    .emit(ScannerSnapshotRequested { generation, reply })
                    .is_err()
                {
                    return;
                }
            }
        });
    if let Err(e) = bridge {
        window::log_error(
            &state.client,
            format!("the background scanner didn't start: {e}"),
        );
        return false;
    }

    let discover =
        vlie_workspace::discover_sources(state.roots.clone(), state.workspace.vfs.disk_reader());
    let mut scanner = BackgroundScanner::new(discover, disk_tx, snapshot_tx)
        .with_roots(state.roots.clone())
        .with_interval(state.workspace.watch.scanner_interval)
        .with_walk_every_n_cycles(state.workspace.watch.walk_every_n_cycles);
    if let Some(trigger) = &state.workspace.watch.trigger {
        scanner = scanner.with_trigger(trigger.clone());
    }
    match scanner.spawn() {
        Ok(handle) => {
            state.workspace.watch.scanner = Some(handle);
            true
        }
        Err(e) => {
            window::log_error(
                &state.client,
                format!("the background scanner didn't start: {e}"),
            );
            false
        }
    }
}

/// Cover `inputs`, the build inputs each folder has now. Returns whether they
/// lead to other places than before.
pub fn watch_inputs(state: &mut ServerState, inputs: Vec<Arc<BuildInputs>>) -> bool {
    let now = InputWatch::of(&state.roots, &inputs);
    *state.workspace.watch.inputs.write() = inputs;
    let changed = state.workspace.watch.input_watch != now;
    state.workspace.watch.input_watch = now;
    // Even with the same inputs, a newly created external ancestor can make a
    // deeper native watch possible.
    registration::coverage_changed(state);
    changed
}

/// Maximum polling delay for noticing a grant or revocation while idle.
const TRUST_CHECK_INTERVAL: Duration = Duration::from_secs(1);

/// A periodic check of the external per-user trust list.
struct TrustCheck {
    generation: u64,
}

/// Poll the external trust list off the server loop and wake it only when
/// the installed decision differs from the current decision.
fn start_trust_checks(state: &mut ServerState) {
    if state.client_trust != vlie_sync_dispatch::TrustPolicy::UserList
        || state.project_config().is_none()
    {
        return;
    }
    let Some(root) = state.roots.first().cloned() else {
        return;
    };
    if let Some(task) = state.workspace.watch.trust_check.take() {
        task.abort();
    }
    let client = state.workspace.watch.client(state);
    let config_dir = state.trust_config_dir();
    let installed = state.workspace.watch.extension_trust.clone();
    let generation = state.workspace.watch.generation;
    state.workspace.watch.trust_check = Some(vlie_runtime::context::spawn(async move {
        let mut ticks = tokio::time::interval(TRUST_CHECK_INTERVAL);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticks.tick().await;
            let root = root.clone();
            let config_dir = config_dir.clone();
            let Ok(trusted) = tokio::task::spawn_blocking(move || {
                vlie_sync_dispatch::is_workspace_trusted_in(&root, config_dir.as_deref())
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

/// Register the handlers of the server's own watcher and scanner.
pub fn register(router: &mut Router<ServerState>) {
    crate::executor::on_job::<Option<RecoveredExtensions>>(router, install_recovered_extensions);
    registration::register(router);
    router
        .event::<TrustCheck>(|state, check| {
            if check.generation == state.workspace.watch.generation
                && state.refresh_extension_trust()
            {
                crate::delivery::configuration_changed(state);
            }
            ControlFlow::Continue(())
        })
        .event::<DiskChanged>(|state, changed| {
            disk_changed(state, changed);
            ControlFlow::Continue(())
        })
        .event::<ScannerSnapshotRequested>(|state, requested| {
            snapshot_requested(state, requested);
            ControlFlow::Continue(())
        });
}

fn extension_config_watch(state: &ServerState) -> ConfigWatch {
    let files = state
        .workspace
        .db
        .extension_config_files()
        .map(|input| {
            vlie_workspace_extensions::ExtensionConfig {
                root: input.root(&state.workspace.db).clone(),
                files: input.files(&state.workspace.db).clone(),
                imported: input.imported(&state.workspace.db).clone(),
            }
            .watched_paths()
        })
        .unwrap_or_default();
    ConfigWatch::extensions(
        vlie_workspace_extensions::ConfigNames::of_db(&state.workspace.db),
        files,
    )
}

fn config_watch(state: &ServerState) -> ConfigWatch {
    extension_config_watch(state).with_projects(
        &state.roots,
        state.configured_baseline_paths().map(Path::to_path_buf),
    )
}

/// Whether `path` is a configuration file an extension reads, or one their
/// import lines name.
pub fn is_extension_config(state: &ServerState, path: &Path) -> bool {
    if state.workspace.watch.coverage.is_none() {
        return extension_config_watch(state).covers(path);
    }
    state.workspace.watch.configuration().covers(path)
}

/// Whether a report of `path` can bring or remove the directory of a project
/// configuration, which was watched in its place.
pub fn is_project_config_ancestor(state: &ServerState, path: &Path) -> bool {
    let config = state.workspace.watch.configuration();
    config.covers_project_ancestor(path)
}

/// Whether a directory report can bring or remove an imported configuration.
pub fn is_extension_config_ancestor(state: &ServerState, path: &Path) -> bool {
    if state.workspace.watch.coverage.is_none() {
        let config = extension_config_watch(state);
        return config.covers_extension_ancestor(&Vfs::canonical_path(path));
    }
    let config = state.workspace.watch.configuration();
    config.covers_extension_ancestor(&Vfs::canonical_path(path))
}

/// Read the extensions' configuration files again after one was created,
/// changed or deleted, and give the plugins the new text (REQ-1497). Only
/// the Java files whose list of files changed rerun their plugins, because
/// `vlie_def::extension_config` compares each file's list by value; a read
/// that finds what the database holds changes nothing.
pub fn reload_extension_config(state: &mut ServerState) {
    state.workspace.watch.bump_extension_revision();
    let Some(root) = state.roots.first().cloned() else {
        return;
    };
    let names = vlie_workspace_extensions::ConfigNames::of_db(&state.workspace.db);
    let config = vlie_workspace_extensions::read_extension_config(&root, &names);
    install_extension_config(state, config);
}

/// A disk read of extension configuration captured at one watch revision.
pub struct RecoveredExtensions {
    generation: u64,
    revision: u64,
    names: vlie_workspace_extensions::ConfigNames,
    config: vlie_workspace_extensions::ExtensionConfig,
}

impl RecoveredExtensions {
    /// Perform a disk read for the captured generation, revision and names.
    pub fn read(
        root: &Path,
        generation: u64,
        revision: u64,
        names: vlie_workspace_extensions::ConfigNames,
    ) -> Self {
        let config = vlie_workspace_extensions::read_extension_config(root, &names);
        Self {
            generation,
            revision,
            names,
            config,
        }
    }

    /// Watch generation the read belongs to.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Configuration names captured before the read.
    pub fn names(&self) -> &vlie_workspace_extensions::ConfigNames {
        &self.names
    }
}

fn recover_extension_config(state: &mut ServerState) {
    let Some(root) = state.roots.first().cloned() else {
        return;
    };
    let names = vlie_workspace_extensions::ConfigNames::of_db(&state.workspace.db);
    let revision = state.workspace.watch.bump_extension_revision();
    let generation = state.workspace.watch.generation;
    crate::executor::spawn_disk_job(
        state,
        "extension configuration recovery",
        move || Some(RecoveredExtensions::read(&root, generation, revision, names)),
        |_| None,
    );
}

/// Install the read only if it still names the current configuration.
pub fn install_recovered_extensions(state: &mut ServerState, result: Option<RecoveredExtensions>) {
    if let Some(result) = result
        && result.generation() == state.workspace.watch.generation()
        && result.revision == state.workspace.watch.extension_revision()
        && *result.names() == vlie_workspace_extensions::ConfigNames::of_db(&state.workspace.db)
    {
        install_extension_config(state, result.config);
    }
}

fn install_extension_config(
    state: &mut ServerState,
    config: vlie_workspace_extensions::ExtensionConfig,
) {
    use salsa::Setter;
    match state.workspace.db.extension_config_files() {
        Some(input)
            if input.files(&state.workspace.db) == &config.files
                && input.imported(&state.workspace.db) == &config.imported =>
        {
            refresh_config_watch(state);
            return;
        }
        Some(input) => {
            state.internal_change();
            state.before_db_mutation(crate::guard::Update::Configuration);
            input.set_files(&mut state.workspace.db).to(config.files);
            input
                .set_imported(&mut state.workspace.db)
                .to(config.imported);
        }
        None => {
            state.internal_change();
            state.before_db_mutation(crate::guard::Update::Configuration);
            let input = vlie_salsa::ExtensionConfigFiles::builder(
                config.root,
                config.files,
                config.imported,
            )
            .durability(vlie_salsa::Durability::MEDIUM)
            .new(&state.workspace.db);
            state.workspace.db.set_extension_config_files(input);
        }
    }
    // A new import line names a file the watchers don't cover yet.
    refresh_config_watch(state);
    crate::delivery::configuration_changed(state);
}
