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
use serde_json::{Value, json};
use vlie_project::BuildInputs;
use vlie_vfs::{
    BackgroundScanner, CoalescedEvents, Debouncer, DiskSender, NativeWatcher, RawFileEvent,
    ScanSnapshot, ScanTrigger, ScannerHandle, Vfs,
};

use crate::bridge::Client;
use crate::disk_sync::is_source;
use crate::router::Router;
use crate::server::ServerState;
use crate::uri;
use crate::window;
use crate::workspace::files_changed;

mod registration;

use self::registration::ClientCoverage;

/// Default interval between background scanner passes.
const DEFAULT_SCANNER_INTERVAL: Duration = Duration::from_secs(30);

/// Default number of scanner passes between discovery walks (30 s × 2 = 60 s).
const DEFAULT_SCANNER_WALK_EVERY_N_CYCLES: u64 = 2;

/// The most events the buffer of changes made during indexing holds. A
/// buffer past it records loss and requests complete watch recovery, so a
/// very long scan never grows the buffer without bound.
const MAX_BUFFERED_EVENTS: usize = 65_536;

/// The server's own change sources and the generation they report under.
pub(crate) struct Watch {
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
    pub(crate) fn invalidate(&mut self) {
        self.stop();
        self.generation += 1;
        if let Some(coverage) = &mut self.coverage {
            coverage.supersede();
        }
    }

    /// The generation the running sources report under, which work begun
    /// for the current database carries too.
    pub(crate) fn generation(&self) -> u64 {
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
    pub(crate) fn extension_trust(&self) -> bool {
        self.extension_trust.load(Ordering::Acquire)
    }

    /// Remember the trust decision currently installed in the database.
    pub(crate) fn set_extension_trust(&self, trusted: bool) {
        self.extension_trust.store(trusted, Ordering::Release);
    }

    /// Supersede any extension-configuration recovery that read an older
    /// input, even when the new extension descriptors have the same names.
    pub(crate) fn bump_extension_revision(&mut self) -> u64 {
        self.extension_revision += 1;
        self.extension_revision
    }

    /// Coalesce events while indexing. Once loss is known, a complete
    /// recovery supersedes the whole buffer, including subsequent events.
    fn buffer(&mut self, events: Vec<RawFileEvent>) {
        if self.buffered_loss {
            return;
        }
        for event in events {
            self.buffered.push(event);
            if self.buffered.len() > MAX_BUFFERED_EVENTS {
                self.buffered.clear();
                self.buffered_loss = true;
                break;
            }
        }
    }

    /// Release a departed transport, including all its registration state.
    /// Returns whether the remaining workspace needs a new watch owner.
    pub(crate) fn disconnected(&mut self, owner: u64) -> bool {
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

    /// Whether the background scanner runs.
    #[cfg(test)]
    pub(crate) fn scanner_running(&self) -> bool {
        self.scanner.is_some()
    }

    /// Drop the buffered changes, because a scan that reads the disk after
    /// them replaces what they would have changed.
    pub(crate) fn discard_buffered(&mut self) {
        self.buffered.clear();
        self.buffered_loss = false;
    }

    /// Override the debouncer that batches disk events.
    pub(crate) fn set_debouncer(&mut self, debouncer: Debouncer) {
        self.debouncer = debouncer;
    }

    /// Override the interval between scanner passes.
    pub(crate) fn set_scanner_interval(&mut self, interval: Duration) {
        self.scanner_interval = interval;
    }

    /// Override how many scanner passes run between discovery walks.
    pub(crate) fn set_walk_every_n_cycles(&mut self, cycles: u64) {
        self.walk_every_n_cycles = cycles.max(1);
    }

    /// Run each scanner pass when `trigger` asks instead of on an interval.
    pub(crate) fn set_trigger(&mut self, trigger: ScanTrigger) {
        self.trigger = Some(trigger);
    }
}

/// Start native coverage and the batcher before indexing walks. A client
/// registration can take over only after acknowledging current coverage.
pub(crate) fn begin(state: &mut ServerState) {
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
    let mut config = ConfigWatch::of(state);
    if state.project_config().is_none() {
        config.names = vlie_workspace::ConfigNames::bundled();
    }
    if state.workspace.watch.config_roots == state.roots {
        config.project_files.extend(
            state
                .workspace
                .watch
                .config
                .read()
                .project_files
                .iter()
                .cloned(),
        );
        config.target_project_files();
        // Until discovery has reread the imports, the previous known path
        // set still covers external changes during the new scan.
        config
            .files
            .extend(state.workspace.watch.config.read().files.iter().cloned());
        config.extension_targets = config
            .files
            .iter()
            .filter_map(|file| watchable_target(file))
            .collect();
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
pub(crate) fn indexed(state: &mut ServerState) {
    refresh_config_watch(state);
    start_scanner(state);
}

/// Update watchers when the active project or extension configuration files
/// change. The native watcher covers new names and external files in place;
/// a client registers again.
pub(crate) fn refresh_config_watch(state: &mut ServerState) {
    let mut now = ConfigWatch::of(state);
    {
        let mut current = state.workspace.watch.config.write();
        // A removed or shadowed ancestor may take effect again before the
        // next watch generation begins, so keep its explicit coverage.
        now.project_files
            .extend(current.project_files.iter().cloned());
        now.target_project_files();
        if *current == now {
            return;
        }
        *current = now;
    }
    registration::coverage_changed(state);
}

/// Resume background source scanning and trust monitoring for the installed database.
pub(crate) fn start_scanner(state: &mut ServerState) {
    if let Some(sink) = state.workspace.watch.sink.clone() {
        spawn_background_scanner(state, sink);
    }
    start_trust_checks(state);
}

/// Replay changes after indexing, or recover all coverage after event loss.
pub(crate) fn replay_buffered(state: &mut ServerState) {
    let events = state.workspace.watch.buffered.take();
    if std::mem::take(&mut state.workspace.watch.buffered_loss) {
        recover(state);
    } else {
        files_changed(state, events.into_iter().map(|e| (e.path, e.kind)));
    }
}

/// Hold changes while indexing reads the workspace.
pub(crate) fn buffer_changes(state: &mut ServerState, events: Vec<RawFileEvent>) {
    state.workspace.watch.buffer(events);
}

/// Restore the state that could have changed without a report. Source and
/// build discovery run on disk jobs. Configuration reload uses the same
/// effective configuration and baseline mechanism as individual events.
fn recover(state: &mut ServerState) {
    if state.workspace.scanning_sources {
        state.workspace.watch.buffered.clear();
        state.workspace.watch.buffered_loss = true;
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
struct DiskChanged {
    generation: u64,
    events: Vec<RawFileEvent>,
}

/// The background scanner's request for the VFS's snapshot, answered on
/// the main loop, with the watch generation of the scanner that asks.
struct ScannerSnapshotRequested {
    generation: u64,
    reply: std::sync::mpsc::SyncSender<ScanSnapshot>,
}

/// Take a batch from the server's own watcher or scanner, unless a reload
/// started a new generation since they saw it.
fn disk_changed(state: &mut ServerState, DiskChanged { generation, events }: DiskChanged) {
    if generation != state.workspace.watch.generation {
        tracing::debug!(
            "dropped {} disk event(s) of watch generation {generation}",
            events.len()
        );
        return;
    }
    let external_trees = &state.workspace.watch.input_watch.trees;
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
fn snapshot_requested(
    state: &ServerState,
    ScannerSnapshotRequested { generation, reply }: ScannerSnapshotRequested,
) {
    if generation == state.workspace.watch.generation {
        let _ = reply.send(state.workspace.vfs.snapshot_for_scanner());
    }
}

#[derive(PartialEq, Eq)]
struct NativeTargets {
    trees: BTreeSet<PathBuf>,
    files: BTreeSet<PathBuf>,
}

/// Watch every folder with the server's own watcher, feeding `disk_tx`.
/// Returns `true` if the watcher started.
fn watch_natively(state: &mut ServerState, disk_tx: DiskSender) -> bool {
    // The extensions' configuration files pass too, and each imported file
    // no folder holds is watched itself, never its directory's tree
    // (REQ-1497).
    let config = state.workspace.watch.config.clone();
    let (outside, project_files, baseline_watch_targets) = {
        let config = config.read();
        let outside: Vec<PathBuf> = config
            .files
            .iter()
            .filter(|file| !state.roots.iter().any(|root| file.starts_with(root)))
            .cloned()
            .collect();
        (
            outside,
            config.project_files.clone(),
            config.baseline_watch_targets.clone(),
        )
    };
    let extra = &state.workspace.watch.input_watch;
    let trees: BTreeSet<_> = state
        .roots
        .iter()
        .chain(&extra.trees)
        .filter(|path| path.is_dir())
        .map(|path| Vfs::canonical_path(path))
        .collect();
    let files: BTreeSet<_> = outside
        .into_iter()
        .chain(project_files)
        .chain(baseline_watch_targets)
        .chain(extra.targets.iter().cloned())
        .filter_map(|path| watchable_target(&path))
        .filter(|path| {
            !trees
                .iter()
                .any(|tree| path.parent().is_some_and(|parent| parent.starts_with(tree)))
        })
        .collect();
    let targets = NativeTargets { trees, files };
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

/// Whether the server's watcher passes on an event at `path`: a source, a
/// build file, the configuration, or a directory, which may hold sources;
/// never the server's own store, which it writes itself.
fn watched_by_server(path: &Path) -> bool {
    if crate::staleness::is_published_model(path) {
        return true;
    }
    if path
        .components()
        .any(|c| matches!(c.as_os_str().to_str(), Some(".git" | ".vlie")))
    {
        return false;
    }
    is_watched_by_name(path) || path.extension().is_none()
}

/// Whether the patterns that each folder is watched with name `path`, a file
/// inside one: a source, a build file, the model or the configuration.
fn is_watched_by_name(path: &Path) -> bool {
    is_source(path)
        || crate::staleness::is_conventional_input(path)
        || path
            .file_name()
            .is_some_and(|name| name == vlie_project::CONFIG_FILE_NAME)
}

/// The build inputs no folder's patterns reach: a file of another name, and
/// anything outside every folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct InputWatch {
    /// Existing external build trees that need recursive coverage.
    trees: BTreeSet<PathBuf>,
    /// Existing plugin trees, including those inside a workspace folder,
    /// whose build inputs can have any name.
    plugin_trees: BTreeSet<PathBuf>,
    /// Files and build tree roots, or their deepest watchable ancestor.
    targets: BTreeSet<PathBuf>,
}

impl InputWatch {
    fn of(roots: &[PathBuf], inputs: &[Arc<BuildInputs>]) -> Self {
        // The inputs are canonical paths, and a folder need not be.
        let roots: Vec<PathBuf> = roots
            .iter()
            .flat_map(|root| [root.clone(), Vfs::canonical_path(root)])
            .collect();
        let inside = |path: &Path| roots.iter().any(|root| path.starts_with(root));
        let trees: BTreeSet<_> = inputs
            .iter()
            .flat_map(|inputs| inputs.trees())
            .filter(|path| !inside(path))
            .map(Path::to_path_buf)
            .collect();
        let plugin_trees: BTreeSet<_> = inputs
            .iter()
            .flat_map(|inputs| inputs.plugin_trees())
            .filter(|path| !inside(path) || !crate::staleness::is_conventional_input(path))
            .map(Path::to_path_buf)
            .collect();
        let targets = inputs
            .iter()
            .flat_map(|inputs| inputs.files())
            .filter(|path| !inside(path) || !is_watched_by_name(path))
            .filter(|path| !plugin_trees.iter().any(|tree| path.starts_with(tree)))
            .chain(trees.iter().map(PathBuf::as_path))
            .chain(plugin_trees.iter().map(PathBuf::as_path))
            .filter_map(watchable_target)
            .collect();
        InputWatch {
            trees: trees.into_iter().filter(|path| path.is_dir()).collect(),
            plugin_trees: plugin_trees
                .into_iter()
                .filter(|path| path.is_dir())
                .collect(),
            targets,
        }
    }
}

/// The client's watcher of the single file or directory at `path`, or none for
/// a path that names none.
fn path_watcher(path: &Path, relative: bool) -> Option<Value> {
    let (directory, name) = path.parent().zip(path.file_name())?;
    Some(if relative {
        json!({"globPattern": {
            "baseUri": uri::from_path(directory).0,
            "pattern": name.to_string_lossy(),
        }})
    } else {
        json!({"globPattern": vlie_common::logical_path(path).as_str()})
    })
}

/// The client's watchers for `watch`.
fn input_watchers(watch: &InputWatch, relative: bool) -> Vec<Value> {
    let under = |base: &Path, pattern: &str| {
        if relative {
            json!({"globPattern": {"baseUri": uri::from_path(base).0, "pattern": pattern}})
        } else {
            json!({"globPattern": format!("{}/{pattern}", vlie_common::logical_path(base))})
        }
    };
    let mut out = Vec::new();
    let build_globs = build_input_globs();
    for tree in watch.trees.difference(&watch.plugin_trees) {
        out.extend(build_globs.iter().map(|glob| under(tree, glob)));
    }
    for tree in &watch.plugin_trees {
        out.push(under(tree, "**/*"));
    }
    out.extend(
        watch
            .targets
            .iter()
            .filter_map(|path| path_watcher(path, relative)),
    );
    out
}

/// Cover `inputs`, the build inputs each folder has now. Returns whether they
/// lead to other places than before.
pub(crate) fn watch_inputs(state: &mut ServerState, inputs: Vec<Arc<BuildInputs>>) -> bool {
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
    if state.client_trust != vlie_project::TrustPolicy::UserList || state.project_config().is_none()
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
    state.workspace.watch.trust_check = Some(vlie_common::context::spawn(async move {
        let mut ticks = tokio::time::interval(TRUST_CHECK_INTERVAL);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticks.tick().await;
            let root = root.clone();
            let config_dir = config_dir.clone();
            let Ok(trusted) = tokio::task::spawn_blocking(move || {
                vlie_project::is_workspace_trusted_in(&root, config_dir.as_deref())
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
pub(crate) fn register(router: &mut Router<ServerState>) {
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

/// Configuration paths covered by the running watchers, including external
/// project configurations, configured baselines, and extension configuration
/// names and imports.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ConfigWatch {
    names: vlie_workspace::ConfigNames,
    files: std::collections::BTreeSet<PathBuf>,
    extension_targets: BTreeSet<PathBuf>,
    /// The external files the folders' configurations come from, or can come
    /// from once a preferred one goes.
    project_files: std::collections::BTreeSet<PathBuf>,
    /// The `watch_file` target of each of them, as for the baselines.
    project_watch_targets: BTreeSet<PathBuf>,
    baseline_files: std::collections::BTreeSet<PathBuf>,
    /// The actual `watch_file` target for each baseline: either the baseline
    /// path itself when its parent exists, or the deepest missing ancestor
    /// directory whose own parent exists so creation can be observed and
    /// upgraded to the real parent.
    baseline_watch_targets: std::collections::BTreeSet<PathBuf>,
}

/// Returns `file` when its parent directory exists, otherwise the deepest
/// missing directory along `file`'s ancestor chain whose parent exists.
fn watchable_target(file: &Path) -> Option<PathBuf> {
    let mut candidate = file;
    loop {
        let parent = candidate.parent()?;
        if parent.is_dir() {
            return Some(Vfs::canonical_path(parent).join(candidate.file_name()?));
        }
        candidate = parent;
    }
}

impl ConfigWatch {
    fn of(state: &ServerState) -> Self {
        let mut config = Self::extensions(state);
        config.extension_targets = config
            .files
            .iter()
            .filter_map(|file| watchable_target(file))
            .collect();
        let canonical_roots: Vec<_> = state
            .roots
            .iter()
            .map(|root| Vfs::canonical_path(root))
            .collect();
        config.project_files = state
            .roots
            .iter()
            // All of them, not only the one in effect, so falling back from
            // one to the next leaves the coverage as it is.
            .flat_map(|root| vlie_project::inherited_config_files(root))
            .filter(|file| needs_config_watch(file, &state.roots))
            // Canonicalize the parent, keeping the watched file name even
            // when the configuration itself is a symlink.
            .filter_map(|file| {
                file.parent()
                    .zip(file.file_name())
                    .map(|(directory, name)| Vfs::canonical_path(directory).join(name))
            })
            .filter(|file| needs_config_watch(file, &canonical_roots))
            .collect();
        config.target_project_files();
        config.baseline_files = state
            .configured_baseline_paths()
            .map(crate::server::project_config::canonical_target_path)
            .collect();
        config.baseline_watch_targets = config
            .baseline_files
            .iter()
            .filter_map(|file| watchable_target(file))
            .collect();
        config
    }

    /// Aim the watches of the project files at what exists now.
    fn target_project_files(&mut self) {
        self.project_watch_targets = self
            .project_files
            .iter()
            .filter_map(|file| watchable_target(file))
            .collect();
    }

    fn extensions(state: &ServerState) -> Self {
        let files = state
            .workspace
            .db
            .extension_config_files()
            .map(|input| {
                vlie_workspace::ExtensionConfig {
                    root: input.root(&state.workspace.db).clone(),
                    files: input.files(&state.workspace.db).clone(),
                    imported: input.imported(&state.workspace.db).clone(),
                }
                .watched_paths()
            })
            .unwrap_or_default();
        ConfigWatch {
            names: vlie_workspace::ConfigNames::of_db(&state.workspace.db),
            files,
            extension_targets: Default::default(),
            project_files: Default::default(),
            project_watch_targets: Default::default(),
            baseline_files: Default::default(),
            baseline_watch_targets: Default::default(),
        }
    }

    fn covers_baseline(&self, path: &Path) -> bool {
        if self.baseline_files.is_empty() {
            return false;
        }
        if self.baseline_files.contains(path) || self.baseline_watch_targets.contains(path) {
            return true;
        }
        let target = crate::server::project_config::canonical_target_path(path);
        self.baseline_files.contains(&target)
            || self.baseline_watch_targets.contains(&target)
            || self
                .baseline_files
                .iter()
                .any(|file| file.starts_with(&target))
    }

    /// Match an extension's named configuration file without touching the
    /// filesystem.
    fn covers_extension_by_name(&self, path: &Path) -> bool {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| self.names.contains(name))
    }

    fn covers(&self, path: &Path) -> bool {
        if self.covers_extension_by_name(path) {
            return true;
        }
        if self.files.is_empty() {
            return false;
        }
        self.files.contains(&Vfs::canonical_path(path))
    }

    /// A canonical native directory may bring or remove a covered import.
    fn covers_extension_ancestor(&self, canonical: &Path) -> bool {
        if self.files.is_empty() {
            return false;
        }
        self.files
            .range((
                std::ops::Bound::Excluded(canonical.to_path_buf()),
                std::ops::Bound::Unbounded,
            ))
            .next()
            .is_some_and(|file| file.starts_with(canonical))
    }

    /// Native parent watches also report siblings. Use canonical native
    /// paths to select only the external configurations actually covered.
    fn covers_native_event(&self, roots: &[PathBuf], path: &Path) -> bool {
        let inside = roots.iter().any(|root| path.starts_with(root));
        if inside {
            if watched_by_server(path) || self.covers_extension_by_name(path) {
                return true;
            }
            if self.files.is_empty()
                && self.project_files.is_empty()
                && self.baseline_files.is_empty()
            {
                return false;
            }
        }
        let canonical = Vfs::canonical_path(path);
        let inside = inside || roots.iter().any(|root| canonical.starts_with(root));
        (inside && (watched_by_server(path) || self.covers_extension_by_name(path)))
            || self.files.contains(&canonical)
            || self.project_files.contains(path)
            || self.project_files.contains(&canonical)
            || self.project_watch_targets.contains(&canonical)
            || self.covers_baseline(path)
            || self.covers_extension_ancestor(&canonical)
    }
}

/// Whether `path` is a configuration file an extension reads, or one their
/// import lines name.
pub(crate) fn is_extension_config(state: &ServerState, path: &Path) -> bool {
    if state.workspace.watch.coverage.is_none() {
        return ConfigWatch::extensions(state).covers(path);
    }
    state.workspace.watch.config.read().covers(path)
}

/// Whether a report of `path` can bring or remove the directory of a project
/// configuration, which was watched in its place.
pub(crate) fn is_project_config_ancestor(state: &ServerState, path: &Path) -> bool {
    let config = state.workspace.watch.config.read();
    config.project_watch_targets.contains(path) && !config.project_files.contains(path)
}

/// Whether a directory report can bring or remove an imported configuration.
pub(crate) fn is_extension_config_ancestor(state: &ServerState, path: &Path) -> bool {
    if state.workspace.watch.coverage.is_none() {
        let config = ConfigWatch::extensions(state);
        return !config.files.is_empty()
            && config.covers_extension_ancestor(&Vfs::canonical_path(path));
    }
    let config = state.workspace.watch.config.read();
    !config.files.is_empty() && config.covers_extension_ancestor(&Vfs::canonical_path(path))
}

/// Read the extensions' configuration files again after one was created,
/// changed or deleted, and give the plugins the new text (REQ-1497). Only
/// the Java files whose list of files changed rerun their plugins, because
/// `vlie_def::extension_config` compares each file's list by value; a read
/// that finds what the database holds changes nothing.
pub(crate) fn reload_extension_config(state: &mut ServerState) {
    state.workspace.watch.bump_extension_revision();
    let Some(root) = state.roots.first().cloned() else {
        return;
    };
    let names = vlie_workspace::ConfigNames::of_db(&state.workspace.db);
    let config = vlie_workspace::read_extension_config(&root, &names);
    install_extension_config(state, config);
}

struct RecoveredExtensions {
    generation: u64,
    revision: u64,
    names: vlie_workspace::ConfigNames,
    config: vlie_workspace::ExtensionConfig,
}

fn recover_extension_config(state: &mut ServerState) {
    let Some(root) = state.roots.first().cloned() else {
        return;
    };
    let names = vlie_workspace::ConfigNames::of_db(&state.workspace.db);
    let revision = state.workspace.watch.bump_extension_revision();
    let generation = state.workspace.watch.generation;
    crate::executor::spawn_disk_job(
        state,
        "extension configuration recovery",
        move || {
            let config = vlie_workspace::read_extension_config(&root, &names);
            Some(RecoveredExtensions {
                generation,
                revision,
                names,
                config,
            })
        },
        |_| None,
    );
}

fn install_recovered_extensions(state: &mut ServerState, result: Option<RecoveredExtensions>) {
    if let Some(result) = result
        && result.generation == state.workspace.watch.generation
        && result.revision == state.workspace.watch.extension_revision
        && result.names == vlie_workspace::ConfigNames::of_db(&state.workspace.db)
    {
        install_extension_config(state, result.config);
    }
}

fn install_extension_config(state: &mut ServerState, config: vlie_workspace::ExtensionConfig) {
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

/// The file watchers for the extensions' configuration (REQ-1497): each
/// configuration file name under every folder, and each imported file no
/// folder holds, by its directory where the client takes relative patterns
/// and by its path otherwise.
fn extension_config_watchers(roots: &[PathBuf], relative: bool, watch: &ConfigWatch) -> Vec<Value> {
    let globs: Vec<String> = watch.names.names().map(|n| format!("**/{n}")).collect();
    let mut out: Vec<Value> = if relative && !roots.is_empty() {
        roots
            .iter()
            .flat_map(|root| {
                let base = uri::from_path(root).0;
                globs
                    .iter()
                    .map(move |glob| json!({"globPattern": {"baseUri": base, "pattern": glob}}))
            })
            .collect()
    } else {
        globs.iter().map(|g| json!({"globPattern": g})).collect()
    };
    let canonical_roots: Vec<PathBuf> = if watch.extension_targets.is_empty() {
        Vec::new()
    } else {
        roots.iter().map(|root| Vfs::canonical_path(root)).collect()
    };
    for file in &watch.extension_targets {
        if file
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| watch.names.contains(name))
            && roots
                .iter()
                .zip(&canonical_roots)
                .any(|(root, canonical)| file.starts_with(root) || file.starts_with(canonical))
        {
            continue;
        }
        out.extend(path_watcher(file, relative));
    }
    out
}

/// A configuration needs an explicit watch unless a folder's `.vlie.toml`
/// glob already covers it.
fn needs_config_watch(file: &Path, roots: &[PathBuf]) -> bool {
    file.file_name()
        .is_none_or(|name| name != vlie_project::CONFIG_FILE_NAME)
        || !roots.iter().any(|root| file.starts_with(root))
}

/// The file watchers for configured `[lint].baseline` files.
fn baseline_watchers(relative: bool, watch: &ConfigWatch) -> Vec<Value> {
    watch
        .baseline_watch_targets
        .iter()
        .filter_map(|file| path_watcher(file, relative))
        .collect()
}

/// The patterns of the files a sync reads by their names in any build
/// directory (REQ-1132).
fn build_input_globs() -> Vec<String> {
    let (placed, names): (Vec<&str>, Vec<&str>) = BuildInputs::name_patterns()
        .iter()
        .copied()
        .partition(|pattern| pattern.contains('/'));
    // A group holds plain names only: not every client reads a `/` in one.
    std::iter::once(format!("**/{{{}}}", names.join(",")))
        .chain(placed.iter().map(|pattern| format!("**/{pattern}")))
        .chain(std::iter::once("**/buildSrc/**".to_owned()))
        .collect()
}

/// The file watchers for `roots`: each folder's sources, build files and
/// `.vlie.toml`. Folder-relative patterns also watch each external project
/// configuration reached during the watch generation.
fn watchers(
    roots: &[PathBuf],
    relative: bool,
    configs: &std::collections::BTreeSet<PathBuf>,
) -> Vec<Value> {
    let mut globs = vec!["**/*.{java,kt,kts}".to_owned()];
    globs.extend(build_input_globs());
    // The model a sync writes, and the configuration.
    globs.extend(["**/.vlie/project.json", "**/.vlie.toml"].map(str::to_owned));
    let configs = configs
        .iter()
        .filter(|file| needs_config_watch(file, roots))
        .filter_map(|file| path_watcher(file, relative && !roots.is_empty()));
    if !relative || roots.is_empty() {
        return globs
            .iter()
            .map(|glob| json!({"globPattern": glob}))
            .chain(configs)
            .collect();
    }
    roots
        .iter()
        .flat_map(|root| {
            let base = uri::from_path(root).0;
            globs
                .iter()
                .map(move |glob| json!({"globPattern": {"baseUri": base, "pattern": glob}}))
        })
        .chain(configs)
        .collect()
}

#[cfg(test)]
mod tests {
    use vlie_vfs::ChangeKind;

    use super::*;

    /// A `.vlie.toml` above every folder gets a watcher of its own where the
    /// client takes relative patterns, and one inside a folder needs none.
    #[test]
    fn a_config_above_every_folder_is_watched() {
        let roots = [PathBuf::from("/w/app")];
        let folder = watchers(&roots, true, &BTreeSet::new()).len();
        let above = watchers(&roots, true, &[PathBuf::from("/w/.vlie.toml")].into());
        assert_eq!(above.len(), folder + 1);
        assert_eq!(
            above[folder]["globPattern"],
            json!({"baseUri": uri::from_path(Path::new("/w")).0, "pattern": ".vlie.toml"})
        );
        let roots = [PathBuf::from("/w/app"), PathBuf::from("/other/app")];
        let configs = [
            PathBuf::from("/w/.vlie.toml"),
            PathBuf::from("/other/.vlie.toml"),
        ]
        .into();
        let both = watchers(&roots, true, &configs);
        assert_eq!(both.len(), 2 * (folder + 1));
        for config in configs {
            let directory = config.parent().unwrap();
            assert!(both.iter().any(|watcher| watcher["globPattern"]
                == json!({"baseUri": uri::from_path(directory).0, "pattern": ".vlie.toml"})));
        }
        let roots = [PathBuf::from("/w/app")];
        let inside = watchers(&roots, true, &[PathBuf::from("/w/app/.vlie.toml")].into());
        assert_eq!(inside.len(), folder);
        assert_eq!(
            watchers(&roots, false, &[PathBuf::from("/w/.vlie.toml")].into())
                .last()
                .unwrap()["globPattern"],
            "/w/.vlie.toml"
        );
    }

    /// A file at the root of the filesystem is named as any other, whatever
    /// asks for it.
    #[test]
    fn a_build_input_at_the_filesystem_root_is_watched_by_its_path() {
        let targets = BTreeSet::from([PathBuf::from("/.vlie.toml"), PathBuf::from("/w/a.xml")]);
        let watch = InputWatch {
            targets: targets.clone(),
            ..InputWatch::default()
        };
        let patterns: Vec<_> = input_watchers(&watch, false)
            .iter()
            .map(|watcher| watcher["globPattern"].clone())
            .collect();
        assert_eq!(patterns, ["/.vlie.toml", "/w/a.xml"]);
        let configs = watchers(&[PathBuf::from("/app")], false, &targets);
        assert!(configs.ends_with(&input_watchers(&watch, false)));
    }

    #[test]
    fn user_configuration_discovery_watches_actual_filename() {
        let roots = [PathBuf::from("/w/app")];
        let user = PathBuf::from("/home/user/.config/vlie/config.toml");
        let configs = [user].into();
        let watched = watchers(&roots, true, &configs);
        assert_eq!(
            watched.last().unwrap()["globPattern"],
            json!({
                "baseUri": uri::from_path(Path::new("/home/user/.config/vlie")).0,
                "pattern": "config.toml",
            })
        );
    }

    /// REQ-9862: a batch the watcher or the scanner buffered while a folder
    /// was removed carries the generation before the reload, so it never
    /// reaches the new database; the same batch of the current generation
    /// does.
    #[tokio::test]
    async fn a_batch_buffered_across_a_folder_removal_is_dropped() {
        let kept = tempfile::tempdir().unwrap();
        let removed = tempfile::tempdir().unwrap();
        let kept_root = kept.path().canonicalize().unwrap();
        let removed_root = removed.path().canonicalize().unwrap();
        let mut state = ServerState::for_test();
        state.roots = vec![kept_root.clone(), removed_root.clone()];
        let stale = state.workspace.watch.generation;

        // The folder goes, and the reload starts the next generation.
        state.roots.retain(|root| *root != removed_root);
        state.reload();
        vlie_workspace::bootstrap_workspace(
            &mut state.workspace.db,
            &mut state.workspace.vfs,
            &kept_root,
        );
        assert_ne!(state.workspace.watch.generation, stale);

        let source = removed_root.join("Gone.java");
        std::fs::write(&source, "class Gone {}").unwrap();
        let batch = |generation| DiskChanged {
            generation,
            events: vec![RawFileEvent {
                path: source.clone(),
                kind: ChangeKind::Created,
            }],
        };
        let before = state.workspace.internal_changes;
        disk_changed(&mut state, batch(stale));
        assert_eq!(state.workspace.internal_changes, before);
        assert!(state.workspace.vfs.lookup(&source).is_none());

        let kept_source = kept_root.join("Kept.java");
        std::fs::write(&kept_source, "class Kept {}").unwrap();
        let current = state.workspace.watch.generation;
        disk_changed(
            &mut state,
            DiskChanged {
                generation: current,
                events: vec![RawFileEvent {
                    path: kept_source.clone(),
                    kind: ChangeKind::Created,
                }],
            },
        );
        // The arrival is taken, and waits for the membership discovery to
        // place it.
        assert_eq!(state.workspace.internal_changes, before + 1);
        assert!(state.workspace.vfs.lookup(&kept_source).is_some());
    }

    /// REQ-8633: indexing starts the server's own watcher before it walks
    /// the folders, and a batch of the current generation that arrives while
    /// the scan is in flight waits instead of applying, while one of an
    /// earlier generation is still dropped.
    #[tokio::test]
    async fn the_watcher_starts_before_the_walk_and_its_batches_wait() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let mut state = ServerState::for_test();
        state.roots = vec![root.clone()];
        assert!(state.workspace.watch.native.is_none());
        begin(&mut state);
        assert!(
            state.workspace.watch.native.is_some(),
            "the watcher runs before any walk"
        );
        assert!(
            state.workspace.watch.scanner.is_none(),
            "the scanner waits for the scan"
        );

        let stale = state.workspace.watch.generation;
        state.workspace.watch.invalidate();
        state.workspace.scanning_sources = true;
        let source = root.join("Late.java");
        std::fs::write(&source, "class Late {}").unwrap();
        let batch = |generation| DiskChanged {
            generation,
            events: vec![RawFileEvent {
                path: source.clone(),
                kind: ChangeKind::Created,
            }],
        };
        disk_changed(&mut state, batch(stale));
        assert!(state.workspace.watch.buffered.is_empty());
        let current = state.workspace.watch.generation;
        disk_changed(&mut state, batch(current));
        assert_eq!(state.workspace.watch.buffered.len(), 1);
        assert!(state.workspace.vfs.lookup(&source).is_none());
    }

    #[test]
    fn buffered_changes_coalesce_across_reports_and_reset_on_discard() {
        let mut watch = Watch::default();
        let root = PathBuf::from("/w");
        let java = root.join("A.java");
        let kotlin = root.join("B.kt");
        let event = |path: &Path, kind| RawFileEvent {
            path: path.to_path_buf(),
            kind,
        };

        watch.buffer(vec![event(&java, ChangeKind::Created)]);
        watch.buffer(vec![event(&kotlin, ChangeKind::Modified)]);
        watch.buffer(vec![
            event(&java, ChangeKind::Modified),
            event(&kotlin, ChangeKind::Deleted),
            event(&kotlin, ChangeKind::Created),
        ]);
        let events = watch.buffered.take();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].path, java);
        assert_eq!(events[0].kind, ChangeKind::Created);
        assert_eq!(events[1].path, kotlin);
        assert_eq!(events[1].kind, ChangeKind::Created);
        assert!(watch.buffered.is_empty());

        watch.buffer(vec![event(&java, ChangeKind::Created)]);
        watch.discard_buffered();
        watch.buffer(vec![event(&java, ChangeKind::Modified)]);
        let events = watch.buffered.take();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].path, java);
        assert_eq!(events[0].kind, ChangeKind::Modified);
    }

    /// A buffer past its bound records full coverage loss.
    #[test]
    fn watch_coverage_full_buffer_preserves_loss() {
        let mut watch = Watch::default();
        let events: Vec<_> = (0..=MAX_BUFFERED_EVENTS)
            .map(|i| RawFileEvent {
                path: PathBuf::from(format!("/w/a/F{i}.java")),
                kind: ChangeKind::Created,
            })
            .collect();
        watch.buffer(events);
        assert!(watch.buffered_loss);
        assert!(watch.buffered.is_empty());
        watch.buffer(vec![RawFileEvent {
            path: PathBuf::from("/w/a/Later.kt"),
            kind: ChangeKind::Created,
        }]);
        assert!(watch.buffered_loss);
        assert!(watch.buffered.is_empty());
    }

    /// Loss while indexing rereads an external project configuration and
    /// baseline even when no path from outside the root survived the buffer.
    #[tokio::test]
    async fn watch_coverage_overflow_rereads_external_configuration() {
        let base = tempfile::tempdir().unwrap();
        let root = base.path().join("app");
        std::fs::create_dir(&root).unwrap();
        let config = base.path().join(".vlie.toml");
        let baseline = base.path().join("baseline.jsonl");
        std::fs::write(&config, "[lint]\nbaseline = \"baseline.jsonl\"\n").unwrap();
        std::fs::write(
            &baseline,
            "{\"file\":\"A.java\",\"code\":\"J08001\",\"message\":\"old\"}\n",
        )
        .unwrap();
        let mut state = ServerState::for_test();
        state.roots = vec![root];
        assert!(state.reload_project_configs(|_| true));
        let handle = state.workspace.db.diagnostics_configs()[0].1;
        assert!(
            handle
                .baseline(&state.workspace.db)
                .unwrap()
                .as_ref()
                .clone()
                .suppress(Path::new("A.java"), "J08001", "old")
        );
        std::fs::write(
            &baseline,
            "{\"file\":\"A.java\",\"code\":\"J08001\",\"message\":\"new\"}\n",
        )
        .unwrap();
        state.workspace.watch.buffered_loss = true;
        replay_buffered(&mut state);
        assert!(
            handle
                .baseline(&state.workspace.db)
                .unwrap()
                .as_ref()
                .clone()
                .suppress(Path::new("A.java"), "J08001", "new")
        );
        assert!(!state.workspace.watch.buffered_loss);
        assert_eq!(state.workspace.staleness.started(), 1);
        assert_eq!(
            state
                .workspace
                .jobs
                .started("extension configuration recovery"),
            1
        );
        assert_eq!(state.workspace.jobs.started("rescan"), 1);
    }

    /// Both file and ancestor notifications can use a symlink spelling of
    /// an external import while discovery records its canonical native path.
    #[cfg(unix)]
    #[tokio::test]
    async fn watch_coverage_import_notifications_follow_symlink_aliases() {
        let base = tempfile::tempdir().unwrap();
        let root = base.path().join("app");
        let real = base.path().join("real");
        let alias = base.path().join("alias");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink(&real, &alias).unwrap();
        std::fs::write(
            root.join("lombok.config"),
            "import ../real/new/lombok.properties\n",
        )
        .unwrap();
        let mut state = ServerState::for_test();
        state.roots = vec![root];
        state.reload_project_configs(|_| true);
        // Even before watching starts, the database owns canonical imports.
        let imported = alias.join("new/lombok.properties");
        assert!(is_extension_config(&state, &imported));
        assert!(is_extension_config_ancestor(&state, &alias.join("new")));
        begin(&mut state);
        assert!(is_extension_config(&state, &imported));
        assert!(is_extension_config_ancestor(&state, &alias.join("new")));
        assert!(!is_extension_config_ancestor(&state, &alias.join("news")));
        {
            let config = state.workspace.watch.config.read();
            assert!(config.covers_native_event(&state.roots, &imported));
            assert!(config.covers_native_event(&state.roots, &alias.join("new")));
            assert!(!config.covers_native_event(&state.roots, &alias.join("news")));
        }
        std::fs::create_dir(real.join("new")).unwrap();
        files_changed(&mut state, [(alias.join("new"), ChangeKind::Created)]);
        std::fs::write(&imported, "lombok.addLombokGeneratedAnnotation = true\n").unwrap();
        files_changed(&mut state, [(imported.clone(), ChangeKind::Created)]);
        let input = state.workspace.db.extension_config_files().unwrap();
        assert_eq!(input.imported(&state.workspace.db).len(), 1);
        std::fs::remove_file(&imported).unwrap();
        files_changed(&mut state, [(imported, ChangeKind::Deleted)]);
        assert!(input.imported(&state.workspace.db).is_empty());
    }

    /// A recovery read from disk may still be in flight when project
    /// settings load a fresh extension configuration with the same names.
    #[tokio::test]
    async fn watch_coverage_project_configuration_supersedes_recovery() {
        let root = tempfile::tempdir().unwrap();
        let settings = root.path().join(".vlie.toml");
        let lombok = root.path().join("lombok.config");
        std::fs::write(&settings, "[analysis]\nmemo_scale = 1\n").unwrap();
        std::fs::write(&lombok, "lombok.addLombokGeneratedAnnotation = false\n").unwrap();
        let mut state = ServerState::for_test();
        state.roots = vec![root.path().to_path_buf()];
        assert!(state.reload_project_configs(|_| true));
        let names = vlie_workspace::ConfigNames::of_db(&state.workspace.db);
        let result = RecoveredExtensions {
            generation: state.workspace.watch.generation,
            revision: state.workspace.watch.extension_revision,
            config: vlie_workspace::read_extension_config(root.path(), &names),
            names,
        };
        std::fs::write(&settings, "[analysis]\nmemo_scale = 2\n").unwrap();
        let latest = "lombok.addLombokGeneratedAnnotation = true\n";
        std::fs::write(&lombok, latest).unwrap();
        assert!(state.reload_project_configs(|_| true));
        assert_eq!(result.generation, state.workspace.watch.generation);
        assert_eq!(
            result.names,
            vlie_workspace::ConfigNames::of_db(&state.workspace.db)
        );
        let input = state.workspace.db.extension_config_files().unwrap();
        assert_eq!(input.files(&state.workspace.db)[0].text.as_ref(), latest);
        install_recovered_extensions(&mut state, Some(result));
        assert_eq!(input.files(&state.workspace.db)[0].text.as_ref(), latest);
    }

    /// An absent imported file stays covered as its parent is created and
    /// as the file itself is created, deleted, and recreated.
    #[tokio::test]
    async fn watch_coverage_missing_external_import_tracks_ancestor() {
        let base = tempfile::tempdir().unwrap();
        let base = base.path().canonicalize().unwrap();
        let root = base.join("app");
        std::fs::create_dir(&root).unwrap();
        let outside = base.join("shared");
        let imported = outside.join("config/lombok.properties");
        std::fs::write(
            root.join("lombok.config"),
            "import ../shared/config/lombok.properties\n",
        )
        .unwrap();
        let mut state = ServerState::for_test();
        state.roots = vec![root];
        state.reload_project_configs(|_| true);
        begin(&mut state);
        assert!(is_extension_config(&state, &imported));
        assert!(
            extension_config_watchers(&state.roots, false, &state.workspace.watch.config.read())
                .iter()
                .any(|pattern| pattern.to_string().contains("shared"))
        );
        assert!(
            state
                .workspace
                .watch
                .native_targets
                .as_ref()
                .unwrap()
                .files
                .contains(&outside)
        );
        std::fs::create_dir_all(imported.parent().unwrap()).unwrap();
        files_changed(&mut state, [(outside, ChangeKind::Created)]);
        assert!(
            state
                .workspace
                .watch
                .native_targets
                .as_ref()
                .unwrap()
                .files
                .contains(&imported)
        );
        std::fs::write(&imported, "lombok.addLombokGeneratedAnnotation = true\n").unwrap();
        files_changed(&mut state, [(imported.clone(), ChangeKind::Created)]);
        let input = state.workspace.db.extension_config_files().unwrap();
        assert_eq!(input.imported(&state.workspace.db).len(), 1);
        std::fs::remove_file(&imported).unwrap();
        files_changed(&mut state, [(imported.clone(), ChangeKind::Deleted)]);
        assert!(input.imported(&state.workspace.db).is_empty());
        assert!(is_extension_config(&state, &imported));
    }

    /// REQ-1497: an extension an in-project directory adds names its own
    /// configuration file, which the watchers started before indexing loaded
    /// the extension don't cover until indexing ends, and then they do,
    /// without restarting.
    #[tokio::test]
    async fn a_project_extensions_config_name_is_covered_once_indexing_loads_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let extension = root.join(".vlie/extensions/own");
        std::fs::create_dir_all(&extension).unwrap();
        std::fs::write(
            extension.join("vlie-extension.toml"),
            "[extension]\nid = \"own\"\nversion = \"1.0.0\"\napi = \">=1.5, <2.0\"\nkinds = [\"plugin\"]\ndescription = \"own\"\n\n[plugin]\nentry = \"own.star\"\nconfig = [\"own.config\"]\n\n[enable]\nprocessor = \"own.Processor\"\n",
        )
        .unwrap();
        std::fs::write(
            extension.join("own.star"),
            "PLUGIN = plugin(annotations = [], members = lambda cls: [])\n",
        )
        .unwrap();

        let mut state = ServerState::for_test();
        state.roots = vec![root.clone()];
        begin(&mut state);
        let own = root.join("own.config");
        assert!(
            state
                .workspace
                .watch
                .config
                .read()
                .covers(&root.join("lombok.config"))
        );
        assert!(!state.workspace.watch.config.read().covers(&own));
        let native = state.workspace.watch.native.is_some();
        assert!(native);

        let vlie_workspace::ExtensionReport { refused, skipped } = vlie_workspace::apply_extensions(
            &mut state.workspace.db,
            &vlie_project::Config::default(),
            &root,
            vlie_workspace::ExtensionTrust::Trusted,
        );
        assert!(skipped.is_empty());
        assert!(refused.is_empty(), "{refused:?}");
        indexed(&mut state);
        assert!(state.workspace.watch.config.read().covers(&own));
        assert!(
            state.workspace.watch.native.is_some(),
            "the watcher kept running"
        );
    }

    #[tokio::test]
    async fn changing_user_trust_reloads_extensions_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(
            other.path().join(".vlie.toml"),
            "[lint.rules]\nJ50001 = \"hint\"\n",
        )
        .unwrap();
        let extension = root.join(".vlie/extensions/own");
        std::fs::create_dir_all(&extension).unwrap();
        std::fs::write(
            extension.join("vlie-extension.toml"),
            r#"[extension]
id = "own"
version = "1.0.0"
api = ">=1.5, <2.0"
kinds = ["plugin"]
[plugin]
entry = "main.star"
config = ["own.config"]
[enable]
always = true
"#,
        )
        .unwrap();
        std::fs::write(
            extension.join("main.star"),
            "PLUGIN = plugin(annotations = [], members = lambda cls: [])",
        )
        .unwrap();
        let mut state =
            ServerState::for_test().with_trust_config_dir(Some(config.path().to_path_buf()));
        state.roots = vec![root.clone(), other.path().to_path_buf()];
        assert!(state.reload_project_configs(|_| true));
        let diagnostics = state.workspace.db.diagnostics_configs().to_vec();
        assert_eq!(diagnostics.len(), 2);
        let has_config = |state: &ServerState| {
            state
                .workspace
                .watch
                .config
                .read()
                .covers(&root.join("own.config"))
        };
        assert!(!has_config(&state));
        vlie_project::trust_workspace_in(&root, Some(config.path())).unwrap();
        // A configuration event wins the race with the trust monitor.
        let config_path = root.join(".vlie.toml");
        std::fs::write(&config_path, "").unwrap();
        files_changed(&mut state, [(config_path, vlie_vfs::ChangeKind::Created)]);
        assert!(has_config(&state));
        assert!(!state.refresh_extension_trust());
        assert!(
            state.workspace.db.diagnostics_configs() == diagnostics.as_slice(),
            "grant preserves the per-folder diagnostic inputs"
        );
        vlie_project::revoke_workspace_in(&root, Some(config.path())).unwrap();
        assert!(state.refresh_extension_trust());
        assert!(!has_config(&state));
        assert!(
            state.workspace.db.diagnostics_configs() == diagnostics.as_slice(),
            "revocation preserves the per-folder diagnostic inputs"
        );
    }

    #[tokio::test]
    async fn trust_monitor_resumes_when_indexing_leaves_the_previous_database() {
        let root = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        let mut state =
            ServerState::for_test().with_trust_config_dir(Some(config.path().to_path_buf()));
        state.roots = vec![root.path().to_path_buf()];
        assert!(state.reload_project_configs(|_| true));
        indexed(&mut state);
        assert!(state.workspace.watch.trust_check.is_some());

        // Indexing stops the old monitor. An unsuccessful scan keeps the
        // installed inputs and restarts the scanner and monitor.
        begin(&mut state);
        assert!(state.workspace.watch.trust_check.is_none());
        start_scanner(&mut state);
        assert!(state.workspace.watch.trust_check.is_some());
    }

    /// Changing `[lint.groups]` in a watched `.vlie.toml` re-resolves through
    /// `reload_project_configs` and the per-folder `DiagnosticsConfig` input
    /// without a restart.
    #[tokio::test]
    async fn lint_groups_change_reloads_per_folder_diagnostics_config() {
        use vlie_common::{DiagnosticKind, Severity};

        let root = tempfile::tempdir().unwrap();
        let config_path = root.path().join(".vlie.toml");
        std::fs::write(&config_path, "[lint.groups]\nunused = \"warning\"\n").unwrap();

        let mut state = ServerState::for_test();
        state.roots = vec![root.path().to_path_buf()];
        assert!(state.reload_project_configs(|_| true));

        let resolve = |state: &ServerState, kind: DiagnosticKind| {
            let config = state.workspace.db.diagnostics_configs()[0].1;
            config.resolve_severity(&state.workspace.db, kind, kind.default_severity())
        };
        assert_eq!(
            resolve(&state, DiagnosticKind::UnusedImport),
            Some(Severity::Warning)
        );
        assert_eq!(
            resolve(&state, DiagnosticKind::KUnusedImport),
            Some(Severity::Warning)
        );

        std::fs::write(
            &config_path,
            "[lint.groups]\nunused = \"off\"\n\"java/unused\" = \"error\"\n",
        )
        .unwrap();
        files_changed(
            &mut state,
            [(config_path.clone(), vlie_vfs::ChangeKind::Modified)],
        );

        assert_eq!(
            resolve(&state, DiagnosticKind::UnusedImport),
            Some(Severity::Error)
        );
        assert_eq!(resolve(&state, DiagnosticKind::KUnusedImport), None);

        // An unknown group name records a one-time notice and clears it once fixed.
        let group_key = format!(
            "config-lint-groups:{}",
            vlie_vfs::Vfs::canonical_path(&config_path).display()
        );
        assert!(state.window.shown(&group_key).is_none());
        std::fs::write(&config_path, "[lint.groups]\nperfomance = \"warning\"\n").unwrap();
        files_changed(
            &mut state,
            [(config_path.clone(), vlie_vfs::ChangeKind::Modified)],
        );
        assert!(
            state.window.shown(&group_key).is_some(),
            "expected unknown-group notice to be recorded"
        );
        std::fs::write(&config_path, "[lint.groups]\nperformance = \"warning\"\n").unwrap();
        files_changed(&mut state, [(config_path, vlie_vfs::ChangeKind::Modified)]);
        assert!(
            state.window.shown(&group_key).is_none(),
            "expected unknown-group notice to clear once fixed"
        );
    }

    #[test]
    fn watch_coverage_external_build_trees_include_all_conventional_inputs() {
        let tree = PathBuf::from("/w/external");
        let watch = InputWatch {
            targets: [tree.clone()].into(),
            trees: [tree].into(),
            ..InputWatch::default()
        };
        let patterns = input_watchers(&watch, false);
        assert_eq!(patterns.len(), build_input_globs().len() + 1);
        assert!(
            patterns
                .iter()
                .any(|pattern| pattern.to_string().contains("BUILD.bazel"))
        );
        assert!(
            patterns
                .iter()
                .any(|pattern| pattern.to_string().contains("*.gradle.kts"))
        );
    }

    /// REQ-1132: the client reports every file a sync reads by its name, in a
    /// folder and in an included build outside every folder, and every file
    /// of a plugin project's sources.
    #[test]
    fn client_watchers_cover_every_named_build_input() {
        let patterns = |watchers: &[Value]| -> Vec<String> {
            watchers
                .iter()
                .filter_map(|watcher| watcher["globPattern"].as_str())
                .map(str::to_owned)
                .collect()
        };
        let covers = |globs: &[String], base: &str, name: &str| {
            let grouped = globs.iter().any(|glob| {
                glob.strip_prefix(&format!("{base}**/{{"))
                    .and_then(|rest| rest.strip_suffix('}'))
                    .is_some_and(|names| names.split(',').any(|listed| listed == name))
            });
            grouped || globs.contains(&format!("{base}**/{name}"))
        };
        let folder = patterns(&watchers(&[], false, &BTreeSet::new()));
        let watch = InputWatch {
            targets: BTreeSet::new(),
            trees: ["/shared", "/shared/logic/src/main"]
                .map(PathBuf::from)
                .into(),
            plugin_trees: [PathBuf::from("/shared/logic/src/main")].into(),
        };
        let outside = patterns(&input_watchers(&watch, false));
        for name in BuildInputs::name_patterns() {
            assert!(covers(&folder, "", name), "{name}: {folder:?}");
            assert!(covers(&outside, "/shared/", name), "{name}: {outside:?}");
        }
        assert!(covers(&folder, "", "buildSrc/**"), "{folder:?}");
        assert!(outside.contains(&"/shared/logic/src/main/**/*".to_owned()));
    }

    /// REQ-1132: the sources of a plugin project inside a folder can have any
    /// name, so they get a watcher of their own, and `buildSrc` needs none.
    #[test]
    fn a_plugin_project_in_a_folder_is_watched_whole() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for (path, text) in [
            ("settings.gradle", "includeBuild 'build-logic'\n"),
            ("buildSrc/src/main/groovy/A.groovy", ""),
            ("build-logic/settings.gradle", ""),
            (
                "build-logic/build.gradle",
                "plugins { id 'groovy-gradle-plugin' }\n",
            ),
            ("build-logic/src/main/groovy/B.groovy", ""),
        ] {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let model: vlie_project::ProjectConfig =
            serde_json::from_str(r#"{"version":2,"build_system":"gradle","modules":[]}"#).unwrap();
        let (_, inputs) = vlie_project::check_model(&root, Some(&model));
        let watch = InputWatch::of(std::slice::from_ref(&root), &[Arc::new(inputs)]);
        assert!(watch.trees.is_empty(), "{watch:?}");
        assert_eq!(
            watch.plugin_trees,
            BTreeSet::from([root.join("build-logic/src/main")])
        );
        let sources = root.join("build-logic/src");
        assert!(
            !watch.targets.iter().any(
                |file| file.starts_with(&sources) && file != &root.join("build-logic/src/main")
            ),
            "the tree's watcher covers its files: {watch:?}"
        );
        // The folder's own patterns cover its configuration, which is an
        // input whether or not it is there. Those it can inherit, above it
        // and the user's, are watched one by one.
        let inherited = root
            .ancestors()
            .skip(1)
            .map(|dir| dir.join(vlie_project::config::CONFIG_FILE_NAME))
            .chain(vlie_project::config::user_config_path());
        let expected: BTreeSet<_> = inherited
            .filter_map(|path| watchable_target(&path))
            .chain([root.join("build-logic/src/main")])
            .collect();
        assert_eq!(
            watch.targets, expected,
            "the plugin root itself is watched for replacement: {watch:?}"
        );
    }

    /// A scanner of an earlier generation gets no snapshot, so it stops.
    #[test]
    fn a_stale_scanner_gets_no_snapshot() {
        let mut state = ServerState::for_test();
        let stale = state.workspace.watch.generation;
        state.workspace.watch.invalidate();
        let (reply, answer) = std::sync::mpsc::sync_channel(1);
        snapshot_requested(
            &state,
            ScannerSnapshotRequested {
                generation: stale,
                reply,
            },
        );
        assert!(answer.recv().is_err());
        let (reply, answer) = std::sync::mpsc::sync_channel(1);
        let generation = state.workspace.watch.generation;
        snapshot_requested(&state, ScannerSnapshotRequested { generation, reply });
        assert!(answer.recv().is_ok());
    }
}
