// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The server's state and its handlers.
//!
//! Notification handlers alone mutate the database; request handlers read
//! from a snapshot (REQ-1305). The capabilities in the `initialize` result
//! are exactly the ones the server answers (REQ-9813), and each feature
//! decision adds its own as it lands.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gen_lsp_types::{
    CancelNotification, DidChangeTextDocumentNotification, DidCloseTextDocumentNotification,
    DidOpenTextDocumentNotification, DidSaveTextDocumentNotification, ExitNotification,
    InitializeParams, InitializeRequest, InitializeResult, InitializedNotification,
    ProgressNotification, Save, ServerCapabilities, ServerInfo, ShutdownRequest, TextDocumentSync,
    TextDocumentSyncKind, TextDocumentSyncOptions, WillSaveTextDocumentNotification,
    WorkspaceFolders,
};
use rustc_hash::{FxHashMap, FxHashSet};
use salsa::Database;
use vlie_common::FileId;
use vlie_salsa::{AvailabilityLevel, SourceFile, VlieDatabase};
use vlie_vfs::Vfs;

pub(crate) use self::indexing::Index;
use self::indexing::{ClasspathResult, Scanned};
pub use self::scan_hold::ScanHold;
use crate::bridge::Client;
use crate::delivery::{self, Delivery};
use crate::document::{file_language, language_of};
use crate::guard::Update;
use crate::poison::DocumentChange;
use crate::position::Encoding;
use crate::registration::{self, Registrations};
use crate::router::Router;
use crate::uri;
use crate::window::{self, Progress, ProgressReady, Window};
use crate::workspace::EditorSettings;

mod indexing;
mod scan_hold;
mod teardown;

/// One document the client has open.
#[derive(Debug, Clone)]
pub struct OpenDocument {
    /// The file the document is.
    pub file: FileId,
    /// The version the client gave its last change.
    pub version: i32,
}

/// Maps a file's canonical path to the URI the client names it by, away
/// from the server's state, so a request on another thread can name files.
#[derive(Clone, Debug, Default)]
pub struct UriMapper {
    open: Vec<(FileId, PathBuf)>,
    /// Each workspace folder as its canonical path and as the client gave it.
    roots: Vec<(PathBuf, PathBuf)>,
    /// How library documents are named (ADR-0448).
    library: crate::library::LibraryUris,
}

impl UriMapper {
    /// The client's URI for the library document `document`, or `None`
    /// when it has none.
    pub fn library_uri(
        &self,
        document: &vlie_service::library::LibraryDocument,
    ) -> Option<gen_lsp_types::Uri> {
        self.library.uri(document)
    }

    /// The client's URI for `file`, whose canonical path is `canonical`.
    pub fn uri(&self, file: FileId, canonical: &std::path::Path) -> gen_lsp_types::Uri {
        if let Some((_, path)) = self.open.iter().find(|(f, _)| *f == file) {
            return uri::from_path(path);
        }
        for (canonical_root, root) in &self.roots {
            if let Ok(relative) = canonical.strip_prefix(canonical_root) {
                return uri::from_path(&root.join(relative));
            }
        }
        uri::from_path(canonical)
    }

    /// The client's URI for `file`, from the path the database records.
    pub fn uri_in(&self, db: &VlieDatabase, file: FileId) -> Option<gen_lsp_types::Uri> {
        let source = db.lookup_file(file)?;
        let path = PathBuf::from(source.path(db).as_str());
        Some(self.uri(file, &path))
    }
}

/// Everything the handlers share.
pub struct ServerState {
    pub(crate) client: Client,
    pub(crate) db: VlieDatabase,
    pub(crate) vfs: Vfs,
    /// The workspace folders, in the order the client gave them.
    pub(crate) roots: Vec<PathBuf>,
    /// Optional daemon-owned snapshot of the initialized workspace roots.
    reported_roots: Option<std::sync::Arc<parking_lot::Mutex<Vec<PathBuf>>>>,
    /// The source roots indexing found under every folder.
    pub(crate) source_roots: Vec<PathBuf>,
    /// How indexing found the folders' modules claim a source file, so a
    /// file created later belongs to every compilation that compiles it.
    pub(crate) layout: vlie_workspace::SourceLayout,
    /// Whether the client accepted the file watchers' registration, so the
    /// next registration replaces them. Each registration holds the lock
    /// from its unregistration to the client's answer, so two never
    /// interleave.
    pub(crate) watchers_registered: Arc<tokio::sync::Mutex<bool>>,
    /// Local watch sources and the generation they report under.
    pub(crate) watch: crate::watch::Watch,
    /// Discovery and directory reads waiting on the disk.
    pub(crate) membership: crate::disk_sync::Membership,
    /// The editor settings in force (ADR-0445).
    pub(crate) settings: EditorSettings,
    /// Workspace trust signaled by the client's `initializationOptions.trusted`
    /// (`UserList` when omitted, falling back to `trust.toml`).
    pub(crate) client_trust: vlie_project::TrustPolicy,
    /// Optional per-user config directory override for `trust.toml` lookups,
    /// allowing integration tests to isolate per-user trust without mutating
    /// process-global environment variables.
    pub(crate) trust_config_dir: Option<PathBuf>,
    workspace_cache_dir: PathBuf,
    pub(crate) encoding: Encoding,
    pub(crate) open: FxHashMap<PathBuf, OpenDocument>,
    pub(crate) delivery: Delivery,
    pub(crate) registrations: Registrations,
    pub(crate) window: Window,
    /// The last semantic tokens sent for each document.
    pub(crate) semantic: crate::semantic::SemanticCache,
    /// The completion request in flight per document, which a newer one
    /// for the same document supersedes (REQ-1355).
    pub(crate) completions: crate::executor::Superseding,
    /// The symbols accepted from completion lists in this session, which
    /// boost them in later lists. Held outside Salsa, so accepting writes
    /// no input (REQ-1348).
    pub(crate) recency: crate::recency::Recency,
    /// The background usage collection's stores (ADR-0452).
    pub(crate) usages: crate::usages::Collector,
    /// The `vlie-lib` documents the client fetched (ADR-0448).
    pub(crate) library: crate::library::Served,
    /// Where library documents are extracted for a client that fetches no
    /// content; a document under it is a library's, never workspace source
    /// (ADR-0458).
    pub(crate) library_root: PathBuf,
    /// How many internal changes, such as a project reload, a file changed
    /// on disk or new usage counts, the database has taken. A request an
    /// edit cancelled reruns, and one an internal change cancelled answers
    /// `ContentModified` (ADR-0457, REQ-9817).
    pub(crate) internal_changes: u64,
    /// How many main-loop writes the database has taken, counted by
    /// [`ServerState::before_db_mutation`], so a request deferred for a
    /// `PriorityLayer` permit can tell whether any write, which would have
    /// cancelled it had it been running, landed while it waited (REQ-1300).
    pub(crate) db_mutations: u64,
    /// The background budget `PriorityLayer` sizes, which background
    /// requests, snapshot jobs and the workers of their diagnostics batches
    /// share so the interactive capacity it leaves free holds for all of
    /// them (REQ-1300); `None` runs every job at once and every diagnostics
    /// batch serially, as a state without the layer in front does.
    pub(crate) background: Option<crate::priority::Budget>,
    /// The background jobs' generations (ADR-0457).
    pub(crate) jobs: crate::executor::Jobs,
    /// The snapshots handed to analysis threads, which a write past 16 live
    /// snapshots drops while no thread has claimed them (REQ-8796).
    pub(crate) snapshots: crate::guard::SnapshotGuard,
    /// The reloads that renumbered the files, and the runs that wait for
    /// the workspace index being built (REQ-9865).
    pub(crate) rebuilds: crate::executor::Rebuilds,
    /// The progress of the indexing in flight. A reload or a later indexing
    /// cancels and ends it, so the client never keeps the bar of a scan the
    /// server won't install.
    pub(crate) indexing: Option<Progress>,
    /// Whether a source scan can still install reads older than disk notifications.
    pub(crate) scanning_sources: bool,
    /// What holds a source scan after it read the workspace, for tests.
    scan_hold: Option<ScanHold>,
    /// The source paths a close or a disk change brought up to date while
    /// the indexing in flight read the workspace. Its reads are older, so
    /// installing them would undo those changes, and each path is read
    /// again once the scan lands (REQ-8799, REQ-8800).
    pub(crate) synced_while_indexing: FxHashSet<PathBuf>,
    /// How many times the editor settings were requested; only the answer to
    /// the latest request applies.
    pub(crate) configuration_requests: u64,
    /// The build syncs in flight, one per folder.
    pub(crate) syncs: crate::sync::Syncs,
    pub(crate) staleness: crate::staleness::Staleness,
    /// The documents whose text an unfinished change left unknown.
    pub(crate) poisoned: crate::poison::Poisoned,
    /// Unwinds a test's document change after it was applied.
    #[cfg(test)]
    pub(crate) change_fault: Option<fn(DocumentChange, &str, Option<&str>)>,
    /// The refreshes waiting to go out (ADR-0461).
    pub(crate) refresh: crate::refresh::Refresh,
    /// The `.vlie.toml` configuration of each workspace folder in root order.
    /// The first also supplies language versions, extensions and analysis settings.
    project_configs: Vec<(PathBuf, vlie_project::Config)>,
    /// The `[format]` tables of the nearest `.vlie.toml` of each file, read
    /// on demand: formatting answers before indexing ends and for files
    /// outside the first folder.
    pub(crate) format_configs: vlie_project::FormatConfigs,
    /// Where memory reclamation stands (ADR-0871).
    pub(crate) idle: crate::idle::Idle,
    /// The background warming of the installed classpath's archive indexes.
    /// Demand lookups stay authoritative; this only decides whether one
    /// blocks. Replaced with each installed classpath and cancelled by a
    /// reload, a shutdown or the session's end.
    classpath_prefetch: vlie_stubs::Prefetch,
    /// Set by the `shutdown` request, after which no warming starts.
    shutting_down: bool,
    /// The client's `jobs` initialization option, which outranks every other
    /// source of the job count.
    pub(crate) requested_jobs: Option<usize>,
    /// The session's place in the server's log, given up when the session
    /// ends (ADR-0469).
    _log: crate::logging::Attached,
}

/// Keys accepted in the editor initialization options.
pub(crate) const INITIALIZATION_OPTIONS: [&str; 3] =
    [JOBS_OPTION, TELEMETRY_OPTION, TRUSTED_OPTION];
const JOBS_OPTION: &str = "jobs";
const TELEMETRY_OPTION: &str = "telemetry";
const TRUSTED_OPTION: &str = "trusted";

impl ServerState {
    /// A server that talks to the editor through `client`.
    pub fn new(client: Client) -> Self {
        let window = Window::default();
        let log = crate::logging::attach(client.clone(), window.shared_trace());
        ServerState {
            _log: log,
            client,
            db: VlieDatabase::new(),
            vfs: Vfs::new(),
            roots: Vec::new(),
            reported_roots: None,
            source_roots: Vec::new(),
            layout: vlie_workspace::SourceLayout::default(),
            watchers_registered: Arc::default(),
            watch: crate::watch::Watch::default(),
            membership: crate::disk_sync::Membership::default(),
            settings: EditorSettings::default(),
            client_trust: vlie_project::TrustPolicy::UserList,
            trust_config_dir: None,
            workspace_cache_dir: vlie_common::user_cache_dir(),
            encoding: Encoding::Utf16,
            open: FxHashMap::default(),
            delivery: Delivery::default(),
            registrations: Registrations::default(),
            window,
            semantic: crate::semantic::SemanticCache::default(),
            completions: crate::executor::Superseding::default(),
            recency: crate::recency::Recency::default(),
            usages: crate::usages::Collector::default(),
            library: crate::library::Served::default(),
            library_root: crate::library::extracted_root(),
            internal_changes: 0,
            db_mutations: 0,
            background: None,
            jobs: crate::executor::Jobs::default(),
            snapshots: crate::guard::SnapshotGuard::default(),
            rebuilds: crate::executor::Rebuilds::default(),
            indexing: None,
            scanning_sources: false,
            scan_hold: None,
            synced_while_indexing: FxHashSet::default(),
            configuration_requests: 0,
            syncs: crate::sync::Syncs::default(),
            staleness: crate::staleness::Staleness::default(),
            poisoned: crate::poison::Poisoned::default(),
            #[cfg(test)]
            change_fault: None,
            refresh: crate::refresh::Refresh::default(),
            project_configs: Vec::new(),
            format_configs: vlie_project::FormatConfigs::default(),
            idle: crate::idle::Idle::default(),
            classpath_prefetch: vlie_stubs::Prefetch::default(),
            shutting_down: false,
            requested_jobs: None,
        }
    }

    /// Override the directory holding `trust.toml` when consulting the per-user
    /// trust list (`None` uses [`vlie_common::user_config_dir`]).
    pub fn with_trust_config_dir(mut self, trust_config_dir: Option<PathBuf>) -> Self {
        self.trust_config_dir = trust_config_dir;
        self
    }

    /// Configure an explicit workspace index cache base before indexing.
    pub fn set_workspace_cache_dir(&mut self, cache: PathBuf) {
        self.workspace_cache_dir = cache;
    }

    /// Configure the directory used for per-user trust lookups.
    pub fn set_trust_config_dir(&mut self, trust_config_dir: Option<PathBuf>) {
        self.trust_config_dir = trust_config_dir;
    }

    /// Whether `root` is trusted for build and extension execution: an explicit
    /// `initializationOptions.trusted` overrides the per-user trust list;
    /// omitting it falls back to [`vlie_project::is_workspace_trusted`].
    pub(crate) fn is_folder_trusted(&self, root: &Path) -> bool {
        match self.client_trust {
            vlie_project::TrustPolicy::ClientTrusted => true,
            vlie_project::TrustPolicy::ClientUntrusted => false,
            vlie_project::TrustPolicy::UserList => match self.trust_config_dir.as_deref() {
                Some(dir) => vlie_project::is_workspace_trusted_in(root, Some(dir)),
                None => vlie_project::is_workspace_trusted(root),
            },
        }
    }

    /// Mark the write about to happen as an internal change, not a
    /// document edit, so the requests it cancels answer `ContentModified`.
    pub(crate) fn internal_change(&mut self) {
        self.internal_changes += 1;
    }

    /// Remember the source at `path`, which a close or a disk change just
    /// brought up to date, while indexing reads the workspace, so the scan's
    /// older read of it doesn't undo the change when it lands.
    pub(crate) fn synced_from_disk(&mut self, path: &Path) {
        if self.scanning_sources {
            self.synced_while_indexing.insert(Vfs::canonical_path(path));
        }
    }

    /// Override the [`vlie_vfs::Debouncer`] used to batch disk events from
    /// the native watcher and background scanner.
    pub fn set_disk_debouncer(&mut self, debouncer: vlie_vfs::Debouncer) {
        self.watch.set_debouncer(debouncer);
    }

    /// Override the interval between background scanner passes.
    pub fn set_scanner_interval(&mut self, interval: Duration) {
        self.watch.set_scanner_interval(interval);
    }

    /// Override how many background scanner passes run between discovery
    /// walks for newly created files (clamped to at least 1).
    pub fn set_scanner_walk_every_n_cycles(&mut self, cycles: u64) {
        self.watch.set_walk_every_n_cycles(cycles);
    }

    /// Run each background scanner pass when `trigger` asks, instead of on
    /// the scanner's interval, so a test controls when a pass runs.
    pub fn set_scan_trigger(&mut self, trigger: vlie_vfs::ScanTrigger) {
        self.watch.set_trigger(trigger);
    }

    /// Hold each source scan, once it has read the workspace, until `hold`
    /// is released, so a test changes the disk while a scan is in flight.
    pub fn set_scan_hold(&mut self, hold: ScanHold) {
        self.scan_hold = Some(hold);
    }

    /// The handle every outgoing message goes through.
    pub fn client(&self) -> &Client {
        &self.client
    }

    /// The position encoding negotiated at `initialize`.
    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    /// A snapshot of the database for a request to read on another thread.
    pub fn snapshot(&self) -> VlieDatabase {
        self.db.clone()
    }

    /// The open document at `path`, if the client has it open.
    pub fn open_document(&self, path: &std::path::Path) -> Option<&OpenDocument> {
        self.open.get(path)
    }

    /// The Salsa input of file `file`, if the workspace has it.
    pub fn source_file(&self, file: FileId) -> Option<SourceFile> {
        self.db.lookup_file(file)
    }

    /// The URI of `file` in the client's own form.
    ///
    /// The VFS stores canonical paths, which can differ from the paths the
    /// client names files by, such as `/private/var` for `/var` on macOS. A
    /// client matches URIs as strings, so every URI the server sends maps
    /// the canonical path back under the workspace folder the client gave.
    pub fn client_uri(&self, file: FileId) -> gen_lsp_types::Uri {
        self.uri_mapper().uri(file, self.vfs.file_path(file))
    }

    /// A [`UriMapper`] that a request can carry onto another thread.
    pub fn uri_mapper(&self) -> UriMapper {
        UriMapper {
            open: self
                .open
                .iter()
                .map(|(path, doc)| (doc.file, path.clone()))
                .collect(),
            roots: self
                .roots
                .iter()
                .filter_map(|root| root.canonicalize().ok().map(|c| (c, root.clone())))
                .collect(),
            library: crate::library::LibraryUris::new(
                crate::library::declares_content(self),
                self.library_root.clone(),
            ),
        }
    }

    /// Publish the initialized roots into a shared inspection snapshot.
    pub fn report_roots(&mut self, roots: std::sync::Arc<parking_lot::Mutex<Vec<PathBuf>>>) {
        self.reported_roots = Some(roots);
    }

    fn initialize(
        &mut self,
        params: &InitializeParams,
    ) -> Result<InitializeResult, async_lsp::ResponseError> {
        let capabilities = serde_json::to_value(&params.capabilities).unwrap_or_default();
        self.client.filter().set_client(capabilities);
        self.encoding = Encoding::negotiate(
            params
                .capabilities
                .general
                .as_ref()
                .and_then(|general| general.position_encodings.as_deref()),
        );
        self.roots = match &params.workspace_folders_initialize_params.workspace_folders {
            Some(WorkspaceFolders::WorkspaceFolderList(folders)) => folders
                .iter()
                .filter_map(|folder| uri::to_path(&folder.uri))
                .collect(),
            _ => Vec::new(),
        };
        if self.roots.is_empty() {
            #[expect(
                deprecated,
                reason = "a client that sends no workspace folders names its root only in the deprecated `rootUri`"
            )]
            self.roots
                .extend(params.root_uri.as_ref().and_then(uri::to_path));
        }
        if let Some(roots) = &self.reported_roots {
            *roots.lock() = self
                .roots
                .iter()
                .map(|root| root.canonicalize().unwrap_or_else(|_| root.to_path_buf()))
                .collect();
        }
        self.delivery.configure(self.client.filter(), self.encoding);
        self.requested_jobs = params
            .initialization_options
            .as_ref()
            .and_then(|options| options.get(JOBS_OPTION))
            .and_then(serde_json::Value::as_u64)
            .and_then(|jobs| usize::try_from(jobs).ok());
        let jobs = self.analysis_jobs();
        let threads = crate::executor::start_analysis_runtime(jobs).map_err(|e| {
            async_lsp::ResponseError::new(async_lsp::ErrorCode::INTERNAL_ERROR, e.to_string())
        })?;
        tracing::info!(threads, "analysis runtime started");
        let telemetry = params
            .initialization_options
            .as_ref()
            .and_then(|options| options.get(TELEMETRY_OPTION))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        self.client_trust = match params
            .initialization_options
            .as_ref()
            .and_then(|options| options.get(TRUSTED_OPTION))
            .and_then(serde_json::Value::as_bool)
        {
            Some(true) => vlie_project::TrustPolicy::ClientTrusted,
            Some(false) => vlie_project::TrustPolicy::ClientUntrusted,
            None => vlie_project::TrustPolicy::UserList,
        };
        let progress = self.client.filter().negotiated().work_done_progress;
        self.window
            .configure(params.trace.as_ref(), telemetry, progress);

        let mut capabilities = ServerCapabilities {
            position_encoding: Some(self.encoding.kind()),
            text_document_sync: Some(TextDocumentSync::Options(TextDocumentSyncOptions {
                open_close: Some(true),
                change: Some(TextDocumentSyncKind::Incremental),
                // `willSave` and `didSave` skip the diagnostic debounce
                // (REQ-9830, REQ-9832), and `willSaveWaitUntil` runs
                // format-on-save when `vlie.formatOnSave` is enabled (REQ-9831).
                will_save: Some(true),
                will_save_wait_until: Some(true),
                save: Some(Save::Bool(true)),
            })),
            workspace: Some(crate::workspace::options()),
            execute_command_provider: Some(crate::commands::options()),
            experimental: Some(crate::protocol::experimental()),
            ..ServerCapabilities::default()
        };
        if let Some(workspace) = capabilities.workspace.as_mut() {
            crate::library::advertise(self, workspace);
        }
        // Every feature above `Lexical` is advertised here or registered at
        // its level, as the client's dynamic registration decides (ADR-0432).
        self.registrations
            .initialize(self.client.filter(), &mut capabilities);

        Ok(InitializeResult {
            capabilities,
            server_info: Some(ServerInfo {
                name: "vlie".to_owned(),
                version: Some(env!("CARGO_PKG_VERSION").to_owned()),
            }),
        })
    }

    /// The job count the analysis runtime's thread cap follows: the
    /// client's `jobs` initialization option, then `VLIE_JOBS`, then the
    /// first folder's `.vlie.toml` `[analysis] jobs`, then the machine's
    /// parallelism, with `0` at any of them meaning the machine's, as
    /// `vlie check` resolves `--jobs` (SPC-0130).
    fn analysis_jobs(&self) -> vlie_analysis::Jobs {
        let configured = self
            .roots
            .first()
            .and_then(|root| vlie_project::load_from(root).ok())
            .and_then(|config| config.analysis.jobs);
        vlie_analysis::resolve_jobs(self.requested_jobs, configured).0
    }

    /// Index the workspace roots, as cancellable work-done progress, once
    /// the client has the `initialize` result (REQ-8264, REQ-9826). A
    /// session without a root indexes too, because indexing is what raises
    /// the availability level and loads the platform its documents compile
    /// against.
    fn initialized(&mut self) {
        self.syncs.queue_first_syncs(self.roots.clone());
        crate::workspace::request_configuration(self);
        crate::idle::start(self);
        self.rebuilds.indexing();
        window::start_progress(self, "Indexing", Index);
    }

    pub(crate) fn open_files_parsed(&mut self) {
        if self.db.availability() == AvailabilityLevel::Lexical {
            self.db.set_availability(AvailabilityLevel::OpenFilesParsed);
            self.level_reached();
        }
    }

    fn level_reached(&mut self) {
        registration::level_reached(self);
        crate::refresh::request(self, crate::refresh::Cause::LevelReached);
    }

    fn schedule_open_diagnostics(&mut self) {
        let open: Vec<FileId> = self.open.values().map(|doc| doc.file).collect();
        for file in open {
            delivery::document_changed(self, file);
        }
    }

    /// The first folder's configuration supplies workspace-wide analysis settings.
    pub(crate) fn project_config(&self) -> Option<&vlie_project::Config> {
        self.project_configs.first().map(|(_, config)| config)
    }

    /// Install every folder's configuration in workspace order when the
    /// database has none, including when indexing ends without a source scan.
    fn initialize_project_configs(&mut self) -> bool {
        if !self.project_configs.is_empty() {
            return false;
        }
        let mut changed = false;
        for index in 0..self.roots.len() {
            changed |= self.apply_project_config(index);
        }
        changed
    }

    /// Reload the configurations reached by a watched change. Initialize all
    /// folders first if the change arrives before the first scan installs them.
    pub(crate) fn reload_project_configs(&mut self, reaches: impl Fn(&Path) -> bool) -> bool {
        if self.project_configs.is_empty() {
            return self.roots.iter().any(|root| reaches(root))
                && self.initialize_project_configs();
        }
        let mut changed = false;
        for index in 0..self.roots.len() {
            if reaches(&self.roots[index]) {
                changed |= self.apply_project_config(index);
            }
        }
        changed
    }

    /// Reload the first folder's extensions if its trust decision changed.
    pub(crate) fn refresh_extension_trust(&mut self) -> bool {
        let Some(root) = self.roots.first() else {
            return false;
        };
        if self.shutting_down
            || self.project_config().is_none()
            || self.watch.extension_trust() == self.is_folder_trusted(root)
        {
            return false;
        }
        let changed = self.apply_project_config(0);
        if changed {
            crate::watch::refresh_config_watch(self);
        }
        changed
    }

    /// Load the `.vlie.toml` for the workspace folder at `index` (REQ-9944,
    /// REQ-9950). The first workspace folder supplies project-wide settings.
    /// A malformed configuration file is shown once and defaults apply.
    fn apply_project_config(&mut self, index: usize) -> bool {
        let root = self.roots[index].clone();
        let canonical_root = Vfs::canonical_path(&root);
        let config = match vlie_project::find_config_file(&root) {
            Some(path) => {
                let key = format!("config:{}", Vfs::canonical_path(&path).display());
                match vlie_project::load(&path) {
                    Ok(config) => {
                        window::clear_condition(self, &key);
                        config
                    }
                    Err(e) => {
                        window::show_once(
                            self,
                            &key,
                            format!("Vlie ignores .vlie.toml until it is fixed: {e}"),
                        );
                        vlie_project::Config::default()
                    }
                }
            }
            None => vlie_project::Config::default(),
        };
        let previous = self.project_configs.get(index).map(|(_, config)| config);
        let lint_changed = previous.is_none_or(|old| old.lint != config.lint);
        let trusted = index == 0 && self.is_folder_trusted(&root);
        let workspace_changed = index == 0
            && (previous.is_none_or(|old| old != &config)
                || self.watch.extension_trust() != trusted);
        if lint_changed || workspace_changed {
            self.internal_change();
            self.before_db_mutation(Update::Configuration);
        }
        if workspace_changed {
            vlie_workspace::apply_language_versions(&mut self.db, &config);
            // Apply the shared extension loading rules under the client trust
            // policy, with refusals in the server's log (REQ-1457, REQ-1459).
            let vlie_workspace::ExtensionReport { refused, skipped } =
                vlie_workspace::apply_extensions(&mut self.db, &config, &root, trusted.into());
            self.watch.set_extension_trust(trusted);
            if !skipped.is_empty() {
                let notice = vlie_workspace::skipped_extensions_notice(&skipped, self.client_trust);
                window::show_once(self, &format!("extension-trust:{}", root.display()), notice);
            }
            for refused in refused {
                tracing::warn!("{refused}");
            }
        }
        if lint_changed {
            // An editor shows every level; the client filters.
            let diagnostics = vlie_workspace::diagnostics_config(&self.db, &config, None);
            let mut configs = self.db.diagnostics_configs().to_vec();
            if let Some((_, entry)) = configs.get_mut(index) {
                *entry = diagnostics;
            } else {
                configs.push((vlie_common::logical_path(&canonical_root), diagnostics));
            }
            self.db.set_diagnostics_configs(configs);
        }
        if let Some((_, entry)) = self.project_configs.get_mut(index) {
            *entry = config;
        } else {
            self.project_configs.push((root, config));
        }
        if workspace_changed {
            crate::idle::size_memos(self);
        }
        lint_changed || workspace_changed
    }

    /// Replace the database with a fresh index of the workspace, keeping the
    /// open documents, after the project model changed.
    pub(crate) fn reload(&mut self) {
        // The fresh file table gives the files new ids, so a request that
        // named a file by its old id answers `ContentModified` (REQ-9817)
        // rather than run again on whichever file has that id now.
        self.internal_change();
        self.supersede_indexing();
        self.refresh.forget_declarations();
        self.watch.invalidate();
        self.membership.forget();
        let documents: Vec<(PathBuf, FileId)> = self
            .open
            .iter()
            .map(|(path, doc)| (path.clone(), doc.file))
            .collect();
        let mut texts: Vec<(PathBuf, Arc<str>)> = Vec::with_capacity(documents.len());
        for (path, file) in documents {
            if let Some(text) = self.overlay_text(file) {
                texts.push((path, text));
            }
        }
        // Replacing the database leaves the old revision readable by its
        // snapshots, so it is cancelled before the files get new ids, and
        // no run goes on with work that names a file by its old id.
        self.before_db_mutation(Update::Reload);
        self.db.trigger_cancellation();
        self.rebuilds.reloaded();
        self.db = VlieDatabase::new();
        self.vfs = Vfs::new();
        self.project_configs.clear();
        let mut renumbered = Vec::with_capacity(texts.len());
        for (path, text) in texts {
            let language = language_of(&path);
            let file = self.vfs.intern_file(&path, file_language(language));
            self.vfs.set_overlay(file, text.to_string());
            if let Some(entry) = self.open.get_mut(&path) {
                renumbered.push((entry.file, file));
                entry.file = file;
            }
        }
        delivery::renumber(self, &renumbered);
        if !self.open.is_empty() {
            self.reapply_open_documents();
            self.open_files_parsed();
        }
        window::start_progress(self, "Indexing", Index);
    }
}

/// Register every handler on `router`.
pub fn register(router: &mut Router<ServerState>) {
    router.refuse_requests(crate::poison::refusal);
    router
        .request::<InitializeRequest, _>(|state, params| {
            std::future::ready(state.initialize(&params))
        })
        .request::<ShutdownRequest, _>(|state, ()| state.flush_workspace_stores())
        .notification::<InitializedNotification>(|state, _| {
            state.initialized();
            ControlFlow::Continue(())
        })
        // The lifecycle layer ends the loop on `exit` before it gets here.
        .notification::<ExitNotification>(|_, ()| ControlFlow::Break(Ok(())))
        // The concurrency layer consumes `$/cancelRequest` and aborts the
        // request; reaching here means the request had already finished.
        .notification::<CancelNotification>(|_, _| ControlFlow::Continue(()))
        // Work-done and partial-result tokens are the server's to report;
        // a client's progress for its own tokens needs nothing from it.
        .notification::<ProgressNotification>(|_, _| ControlFlow::Continue(()))
        .notification::<DidOpenTextDocumentNotification>(|state, params| {
            let uri = params.text_document.uri.clone();
            state.change_document(&uri, DocumentChange::Open, |state| state.did_open(params));
            ControlFlow::Continue(())
        })
        .notification::<DidChangeTextDocumentNotification>(|state, params| {
            let uri = params.text_document.text_document_identifier.uri.clone();
            state.change_document(&uri, DocumentChange::Edit, |state| state.did_change(params));
            crate::idle::edited(state);
            ControlFlow::Continue(())
        })
        .notification::<DidCloseTextDocumentNotification>(|state, params| {
            let uri = params.text_document.uri.clone();
            state.change_document(&uri, DocumentChange::Close, |state| state.did_close(params));
            ControlFlow::Continue(())
        })
        // The text arrives through `didChange`, so a save changes no text the
        // server holds; it only skips the diagnostic debounce.
        .notification::<DidSaveTextDocumentNotification>(|state, params| {
            if let Some(file) = state.open_file(&params.text_document.uri) {
                delivery::did_save(state, file);
                crate::usages::collect(state);
            }
            ControlFlow::Continue(())
        })
        .notification::<WillSaveTextDocumentNotification>(|state, params| {
            if let Some(file) = state.open_file(&params.text_document.uri) {
                delivery::will_save(state, file);
            }
            ControlFlow::Continue(())
        })
        .event::<ProgressReady<Index>>(|state, ready| {
            state.index(&ready.progress);
            ControlFlow::Continue(())
        });
    crate::executor::on_each_job::<Scanned>(router, ServerState::scanned);
    crate::executor::on_job::<ClasspathResult>(router, ServerState::classpathed);
    crate::watch::register(router);
    crate::disk_sync::register(router);
    crate::sync::register(router);
    crate::staleness::register(router);
    crate::executor::register(router);
    crate::refresh::register(router);
    delivery::register(router);
    crate::structure::register(router);
    crate::navigation::register(router);
    crate::library::register(router);
    crate::hierarchy::register(router);
    crate::assist::register(router);
    crate::actions::register(router);
    crate::inlay::register(router);
    crate::inline_values::register(router);
    crate::colors::register(router);
    crate::lenses::register(router);
    crate::commands::register(router);
    crate::semantic::register(router);
    crate::rename::register(router);
    crate::formatting::register(router);
    crate::notebooks::register(router);
    crate::completion::register(router);
    crate::usages::register(router);
    crate::debug::register(router);
    crate::text_search::register(router);
    crate::idle::register(router);
    window::register(router);
    crate::workspace::register(router);
}

#[cfg(test)]
impl ServerState {
    /// A server whose client is gone, for tests that drive the state alone.
    pub(crate) fn for_test() -> ServerState {
        let filter = Arc::new(crate::capabilities::CapabilityFilter::new());
        ServerState::new(Client::new(async_lsp::ClientSocket::new_closed(), filter))
    }
}

#[cfg(test)]
mod tests;
