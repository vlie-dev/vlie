// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The server's state and its handlers.
//!
//! Notifications and main-loop events mutate the database; requests read
//! from snapshots or run disk-only work without a snapshot (REQ-1305).
//! The capabilities in the `initialize` result are exactly the ones the
//! server answers (REQ-9813), and each feature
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
pub(crate) use self::working_set::ModuleWorkingSets;
use self::working_set::WorkingSets;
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
mod membership;
pub(crate) mod project_config;
mod release_notice;
mod reload;
mod scan_hold;
mod teardown;
mod working_set;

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
    open: FxHashMap<FileId, PathBuf>,
    /// Each workspace folder as its canonical path and as the client gave it.
    roots: Vec<(PathBuf, PathBuf)>,
    /// How library documents are named (ADR-0448).
    library: crate::library::LibraryUris,
}

impl UriMapper {
    pub(crate) fn library_locations_available(&self) -> bool {
        self.library.locations_available()
    }

    /// The client's URI for the library document `document`, or `None`
    /// when it has none.
    pub fn library_uri(
        &self,
        document: &vlie_service::library::LibraryDocument,
    ) -> Option<gen_lsp_types::Uri> {
        self.library.uri(document)
    }

    /// The client's URI for a filesystem path under the workspace, mapping it
    /// back under the deepest matching client workspace folder (preserving this
    /// connection's spelling on ties).
    pub fn path_uri(&self, canonical: &std::path::Path) -> gen_lsp_types::Uri {
        let map = |candidate: &std::path::Path| {
            self.roots
                .iter()
                .enumerate()
                .filter_map(|(index, (canonical_root, root))| {
                    let relative = candidate.strip_prefix(canonical_root).ok()?;
                    Some((
                        canonical_root.components().count(),
                        std::cmp::Reverse(index),
                        root,
                        relative,
                    ))
                })
                .max_by_key(|&(depth, order, _, _)| (depth, order))
                .map(|(_, _, root, relative)| {
                    uri::from_path(&vlie_common::join_path(root, relative))
                })
        };
        if let Some(mapped) = map(canonical) {
            return mapped;
        }
        let resolved = Vfs::canonical_path(canonical);
        if resolved != canonical
            && let Some(mapped) = map(&resolved)
        {
            return mapped;
        }
        uri::from_path(canonical)
    }

    /// The client's URI for `file`, whose canonical path is `canonical`.
    pub fn uri(&self, file: FileId, canonical: &std::path::Path) -> gen_lsp_types::Uri {
        if let Some(path) = self.open.get(&file) {
            return uri::from_path(path);
        }
        self.path_uri(canonical)
    }

    /// The client's URI for an existing source, using its recorded path.
    pub(crate) fn source_uri(&self, db: &VlieDatabase, source: SourceFile) -> gen_lsp_types::Uri {
        let path = vlie_common::path_from_logical(source.path(db).as_str());
        self.uri(source.file_id(db), &path)
    }
}

/// Metadata retained for each workspace folder whose disk-only `SiblingBase`
/// was published to the daemon host, so post-bootstrap disk updates can
/// refresh the snapshot without losing model fingerprints or generated roots.
pub(crate) struct PublishedRoot {
    pub(crate) root: PathBuf,
    pub(crate) model_fingerprint: u64,
    pub(crate) generated_roots_rel: Vec<PathBuf>,
    pub(crate) delta_files: Option<usize>,
}

/// Mutable analysis inputs and workspace-scoped background state. A session
/// lends this data to a connection for one serialized handler turn.
pub struct WorkspaceData {
    pub(crate) db: VlieDatabase,
    pub(crate) vfs: Vfs,
    /// The daemon memory link for this shared workspace.
    pub(crate) host: Option<Arc<crate::HostLink>>,
    /// Daemon content interner and sibling coordination hooks, when hosted.
    pub(crate) sharing: Option<crate::session::WorkspaceSharing>,
    /// Per-folder interner retentions kept alive while this workspace holds them.
    pub(crate) retentions: Vec<vlie_workspace::SessionRetention>,
    /// Roots for which this workspace published a disk-only sibling base.
    pub(crate) published_roots: Vec<PublishedRoot>,
    /// The source roots indexing found under every folder.
    pub(crate) source_roots: Vec<PathBuf>,
    /// Model and classpath warnings retained for finite workspace calls.
    pub(crate) workspace_warnings: Vec<String>,
    /// How indexing found the folders' modules claim a source file, so a
    /// file created later belongs to every compilation that compiles it.
    pub(crate) layout: vlie_workspace::SourceLayout,
    /// Per-workspace-root working-set selections in workspace-folder order.
    pub(crate) working_sets: WorkingSets,
    /// Local watch sources and the generation they report under.
    pub(crate) watch: crate::watch::Watch,
    /// Discovery and directory reads waiting on the disk.
    pub(crate) membership: crate::disk_sync::Membership,
    /// The background usage collection's stores (ADR-0452).
    pub(crate) usages: crate::usages::Collector,
    /// Retained per-file diagnostic reports shared across workspace pulls
    /// and connections, invalidated on database writes without holding the
    /// lock across Salsa queries.
    pub(crate) diagnostics: Arc<parking_lot::Mutex<vlie_service::diagnostics::DiagnosticCache>>,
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
    /// The semantic gates that took a turn. A gate leaves every input as it
    /// was, so it counts in neither number above.
    pub(crate) gates: crate::session::GateTurns,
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
    pub(crate) scan_hold: Option<ScanHold>,
    /// The source paths a close or a disk change brought up to date while
    /// the indexing in flight read the workspace. Its reads are older, so
    /// installing them would undo those changes, and each path is read
    /// again once the scan lands (REQ-8799, REQ-8800).
    pub(crate) synced_while_indexing: FxHashSet<PathBuf>,
    pub(crate) staleness: crate::staleness::Staleness,
    pub(crate) build_prompts: crate::window::build_sync::BuildPrompts,
    /// The `.vlie.toml` configuration of each workspace folder in root order.
    /// The first also supplies language versions, extensions and analysis settings.
    pub(crate) project_configs: Vec<(PathBuf, vlie_project::Config)>,
    /// The resolved `[lint].baseline` path of each workspace folder in root order.
    pub(crate) baseline_paths: Vec<Option<PathBuf>>,
    /// Where memory reclamation stands (ADR-0871).
    pub(crate) idle: crate::idle::Idle,
    /// The background warming of the installed classpath's archive indexes.
    /// Demand lookups stay authoritative; this only decides whether one
    /// blocks. Replaced with each installed classpath and cancelled by a
    /// reload, a shutdown or the session's end.
    pub(crate) classpath_prefetch: vlie_stubs::Prefetch,
    pub(crate) started: bool,
    pub(crate) fingerprints: Vec<vlie_workspace::BootstrapFingerprint>,
    pub(crate) overlays: crate::session::overlays::Overlays,
    pub(crate) clients: FxHashMap<u64, WorkspaceClient>,
    pub(crate) clients_generation: u64,
    leader: Option<u64>,
    roots: Vec<PathBuf>,
    /// Changes to the union of attached folders across connections.
    pub(crate) root_generation: u64,
}

impl Default for WorkspaceData {
    fn default() -> Self {
        Self {
            db: VlieDatabase::new(),
            vfs: Vfs::new(),
            host: None,
            sharing: None,
            retentions: Vec::new(),
            published_roots: Vec::new(),
            source_roots: Vec::new(),
            workspace_warnings: Vec::new(),
            layout: vlie_workspace::SourceLayout::default(),
            working_sets: WorkingSets::default(),
            watch: crate::watch::Watch::default(),
            membership: crate::disk_sync::Membership::default(),
            usages: crate::usages::Collector::default(),
            diagnostics: Arc::new(parking_lot::Mutex::new(
                vlie_service::diagnostics::DiagnosticCache::new(),
            )),
            internal_changes: 0,
            db_mutations: 0,
            gates: crate::session::GateTurns::default(),
            jobs: crate::executor::Jobs::default(),
            snapshots: crate::guard::SnapshotGuard::default(),
            rebuilds: crate::executor::Rebuilds::default(),
            indexing: None,
            scanning_sources: false,
            scan_hold: None,
            synced_while_indexing: FxHashSet::default(),
            staleness: crate::staleness::Staleness::default(),
            build_prompts: Default::default(),
            project_configs: Vec::new(),
            baseline_paths: Vec::new(),
            idle: crate::idle::Idle::default(),
            classpath_prefetch: vlie_stubs::Prefetch::default(),
            started: false,
            fingerprints: Vec::new(),
            overlays: Default::default(),
            clients: FxHashMap::default(),
            clients_generation: 0,
            leader: None,
            roots: Vec::new(),
            root_generation: 0,
        }
    }
}

pub(crate) struct WorkspaceClient {
    pub(crate) client: Client,
    roots: Vec<PathBuf>,
    /// The editor, as [`ServerState::editor_name`] names it.
    editor: Arc<str>,
}

struct PeerChanged {
    level: bool,
}

struct RehomeWorkspace;

/// Owned inputs to a trust decision. Capturing or comparing these values
/// touches no filesystem; probing a root may read the user trust list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FolderTrustProbe {
    policy: vlie_project::TrustPolicy,
    config_dir: Option<PathBuf>,
    confined: bool,
}

impl FolderTrustProbe {
    /// Whether this policy and the current trust list authorize the root.
    pub(crate) fn is_trusted(&self, root: &Path) -> bool {
        if self.confined {
            return false;
        }
        match self.policy {
            vlie_project::TrustPolicy::ClientTrusted => true,
            vlie_project::TrustPolicy::ClientUntrusted => false,
            vlie_project::TrustPolicy::UserList => {
                vlie_project::is_workspace_trusted_in(root, self.config_dir.as_deref())
            }
        }
    }
}

/// Everything the handlers share.
pub struct ServerState {
    pub(crate) workspace: WorkspaceData,
    pub(crate) connection_id: u64,
    /// The editor at the other end, for messages that name this session.
    editor_name: Arc<str>,
    pub(crate) connection_roots: Option<Vec<PathBuf>>,
    /// Last `WorkspaceData::clients_generation` synchronized for this connection.
    pub(crate) synced_clients_generation: Option<u64>,
    /// Last `Rebuilds::reloads` synchronized into `self.open`.
    pub(crate) synced_reloads: Option<u64>,
    /// Changes to this connection's folder attachments invalidate disk work.
    pub(crate) folder_generation: u64,
    pub(crate) client: Client,
    release_notices: bool,
    /// The workspace folders, in the order the client gave them.
    pub(crate) roots: Vec<PathBuf>,
    /// The providers code actions come from.
    pub(crate) fixes: vlie_service::fixes::FixRegistry,
    /// Daemon endpoint publishing workspace folder attachments.
    pub(crate) session_endpoint: Option<Arc<crate::session::SessionEndpoint>>,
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
    /// The `vlie-lib` documents the client fetched (ADR-0448).
    pub(crate) library: crate::library::Served,
    /// Where library documents are extracted for a client that fetches no
    /// content; a document under it is a library's, never workspace source
    /// (ADR-0458).
    pub(crate) library_root: PathBuf,
    /// The background budget `PriorityLayer` sizes, which background
    /// requests, snapshot jobs and the workers of their diagnostics batches
    /// share so the interactive capacity it leaves free holds for all of
    /// them (REQ-1300); `None` runs every job at once and every diagnostics
    /// batch serially, as a state without the layer in front does.
    pub(crate) background: Option<crate::priority::Budget>,
    /// How many times the editor settings were requested; only the answer to
    /// the latest request applies.
    pub(crate) configuration_requests: u64,
    /// Whether the initial configuration change registration awaits a reply.
    pub(crate) configuration_registration_pending: bool,
    /// The build syncs in flight, one per folder.
    pub(crate) syncs: crate::sync::Syncs,
    /// The documents whose text an unfinished change left unknown.
    pub(crate) poisoned: crate::poison::Poisoned,
    /// Unwinds a test's document change after it was applied.
    #[cfg(test)]
    pub(crate) change_fault: Option<fn(DocumentChange, &str, Option<&str>)>,
    /// The refreshes waiting to go out (ADR-0461).
    pub(crate) refresh: crate::refresh::Refresh,
    /// The `[format]` tables of the nearest `.vlie.toml` of each file, read
    /// on demand: formatting answers before indexing ends and for files
    /// outside the first folder.
    pub(crate) format_configs: crate::formatting::WorkspaceFormats,
    /// Set by the `shutdown` request, after which no warming or idle
    /// reclamation starts.
    pub(crate) shutting_down: bool,
    /// The client's `jobs` initialization option, which outranks every other
    /// source of the job count.
    pub(crate) requested_jobs: Option<usize>,
    /// Guard preventing duplicate or re-entrant file-creation edits.
    pub(crate) file_ops: crate::workspace::FileOpsGuard,
    /// The session's place in the server's log, given up when the session
    /// ends (ADR-0469).
    _log: crate::logging::Attached,
}

impl std::ops::Deref for ServerState {
    type Target = WorkspaceData;

    fn deref(&self) -> &Self::Target {
        &self.workspace
    }
}

impl std::ops::DerefMut for ServerState {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.workspace
    }
}

impl ServerState {
    /// A server that talks to the editor through `client`.
    pub fn new(client: Client) -> Self {
        let window = Window::default();
        let log = crate::logging::attach(client.clone(), window.shared_trace());
        let format_configs = crate::formatting::WorkspaceFormats::new(client.clone());
        static NEXT_CONNECTION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        ServerState {
            workspace: WorkspaceData::default(),
            connection_id: NEXT_CONNECTION.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            editor_name: Arc::from("an editor"),
            connection_roots: None,
            synced_clients_generation: None,
            synced_reloads: None,
            folder_generation: 0,
            fixes: Default::default(),
            _log: log,
            client,
            release_notices: false,
            roots: Vec::new(),
            session_endpoint: None,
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
            library: crate::library::Served::default(),
            library_root: crate::library::extracted_root(),
            background: None,
            configuration_requests: 0,
            configuration_registration_pending: false,
            syncs: crate::sync::Syncs::default(),
            poisoned: crate::poison::Poisoned::default(),
            #[cfg(test)]
            change_fault: None,
            refresh: crate::refresh::Refresh::default(),
            format_configs,
            shutting_down: false,
            requested_jobs: None,
            file_ops: crate::workspace::FileOpsGuard::default(),
        }
    }

    /// Override the directory holding `trust.toml` when consulting the per-user
    /// trust list (`None` uses [`vlie_common::user_config_dir`]).
    #[cfg(test)]
    pub(crate) fn with_trust_config_dir(mut self, trust_config_dir: Option<PathBuf>) -> Self {
        self.trust_config_dir = trust_config_dir;
        self
    }

    /// Configure an explicit workspace index cache base before indexing.
    pub fn set_workspace_cache_dir(&mut self, cache: PathBuf) {
        self.workspace_cache_dir = cache;
    }

    /// Offer and compute code actions with `fixes` instead of the built-in
    /// providers.
    pub fn set_fix_registry(&mut self, fixes: vlie_service::fixes::FixRegistry) {
        self.fixes = fixes;
    }

    /// Configure the directory used for per-user trust lookups.
    pub fn set_trust_config_dir(&mut self, trust_config_dir: Option<PathBuf>) {
        self.trust_config_dir = trust_config_dir;
    }

    /// The directory that holds the per-user trust list: the configured one,
    /// or the user's.
    pub(crate) fn trust_config_dir(&self) -> Option<PathBuf> {
        self.trust_config_dir
            .clone()
            .or_else(vlie_common::user_config_dir)
    }

    /// Capture the policy and configuration location for an owned trust probe.
    pub(crate) fn folder_trust_probe(&self) -> FolderTrustProbe {
        FolderTrustProbe {
            policy: self.client_trust,
            config_dir: self.trust_config_dir(),
            confined: vlie_common::filesystem::is_confined(),
        }
    }

    /// Whether `root` is trusted for build and extension execution.
    /// An explicit client policy overrides the user list.
    pub(crate) fn is_folder_trusted(&self, root: &Path) -> bool {
        self.folder_trust_probe().is_trusted(root)
    }

    /// Mark the write about to happen as an internal change, not a
    /// document edit, so the requests it cancels answer `ContentModified`.
    pub(crate) fn internal_change(&mut self) {
        self.workspace.internal_changes += 1;
    }

    /// Remember the source at `path`, which a close or a disk change just
    /// brought up to date, while indexing reads the workspace, so the scan's
    /// older read of it doesn't undo the change when it lands.
    pub(crate) fn synced_from_disk(&mut self, path: &Path) {
        if self.workspace.scanning_sources {
            self.workspace
                .synced_while_indexing
                .insert(Vfs::canonical_path(path));
        }
    }

    /// Override the [`vlie_vfs::Debouncer`] used to batch disk events from
    /// the native watcher and background scanner.
    pub fn set_disk_debouncer(&mut self, debouncer: vlie_vfs::Debouncer) {
        self.workspace.watch.set_debouncer(debouncer);
    }

    /// Override the interval between background scanner passes.
    pub fn set_scanner_interval(&mut self, interval: Duration) {
        self.workspace.watch.set_scanner_interval(interval);
    }

    /// Override how many background scanner passes run between discovery
    /// walks for newly created files (clamped to at least 1).
    pub fn set_scanner_walk_every_n_cycles(&mut self, cycles: u64) {
        self.workspace.watch.set_walk_every_n_cycles(cycles);
    }

    /// Run each background scanner pass when `trigger` asks, instead of on
    /// the scanner's interval, so a test controls when a pass runs.
    pub fn set_scan_trigger(&mut self, trigger: vlie_vfs::ScanTrigger) {
        self.workspace.watch.set_trigger(trigger);
    }

    /// Hold each source scan, once it has read the workspace, until `hold`
    /// is released, so a test changes the disk while a scan is in flight.
    pub fn set_scan_hold(&mut self, hold: ScanHold) {
        self.workspace.scan_hold = Some(hold);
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
        self.workspace.db.clone()
    }

    /// The open document at `path`, if the client has it open.
    pub fn open_document(&self, path: &std::path::Path) -> Option<&OpenDocument> {
        self.open.get(path)
    }

    /// The Salsa input of file `file`, if the workspace has it.
    pub fn source_file(&self, file: FileId) -> Option<SourceFile> {
        self.workspace.db.lookup_file(file)
    }

    /// Whether `file`'s module belongs to its owning workspace root's active
    /// working set (`REQ-9907`).
    ///
    /// Resolves the deepest owning workspace folder and the file's module
    /// outside tracked Salsa queries. Returns `true` when the owning root is
    /// unrestricted or when the file lies outside every indexed root.
    pub fn file_in_working_set(&self, file: FileId) -> bool {
        let path = self.workspace.vfs.file_path(file);
        let language = self.workspace.vfs.language(file);
        self.workspace
            .working_sets
            .contains_file(&self.workspace.db, file, path, language)
    }

    /// A [`UriMapper`] that a request can carry onto another thread.
    pub fn uri_mapper(&self) -> UriMapper {
        UriMapper {
            open: self
                .open
                .iter()
                .flat_map(|(path, doc)| {
                    self.workspace
                        .vfs
                        .ids_of(doc.file)
                        .into_iter()
                        .map(move |id| (id, path))
                })
                .fold(FxHashMap::default(), |mut open, (id, path)| {
                    open.entry(id).or_insert_with(|| path.clone());
                    open
                }),
            // This connection's own spelling of a folder comes before the
            // one another connection of the workspace gave it.
            roots: self
                .connection_roots
                .iter()
                .flatten()
                .chain(&self.roots)
                .map(|root| (Vfs::canonical_path(root), root.clone()))
                .collect(),
            library: crate::library::LibraryUris::new(
                crate::library::declares_content(self),
                self.library_root.clone(),
            ),
        }
    }

    fn initialize(
        &mut self,
        params: &InitializeParams,
    ) -> Result<InitializeResult, async_lsp::ResponseError> {
        let capabilities = serde_json::to_value(&params.capabilities).unwrap_or_default();
        self.client.filter().set_client(capabilities);
        self.editor_name = membership::editor_name(params);
        self.encoding = Encoding::negotiate(
            params
                .capabilities
                .general
                .as_ref()
                .and_then(|general| general.position_encodings.as_deref()),
        );
        self.roots = initialization_roots(params);
        self.connection_roots = Some(self.roots.clone());
        self.workspace.rebuilds.indexing();
        if let Err(refused) = self.publish_roots() {
            self.roots.clear();
            self.connection_roots = None;
            return Err(async_lsp::ResponseError::new(
                async_lsp::ErrorCode::REQUEST_FAILED,
                refused.to_string(),
            ));
        }
        self.delivery.configure(self.client.filter(), self.encoding);
        let options =
            crate::protocol::initialization::Options::read(params.initialization_options.as_ref());
        self.requested_jobs = options.jobs;
        self.client_trust = options.trust;
        let threads = crate::executor::analysis_scheduler()
            .map(|scheduler| scheduler.threads())
            .map_err(|e| async_lsp::ResponseError::new(async_lsp::ErrorCode::INTERNAL_ERROR, e))?;
        tracing::info!(threads, "analysis scheduler available");
        let progress = self.client.filter().negotiated().work_done_progress;
        self.window
            .configure(params.trace.as_ref(), options.telemetry, progress);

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
            workspace: Some(crate::workspace::options({
                let negotiated = self.client.filter().negotiated();
                !negotiated.apply_edit && negotiated.takes_resource_operation("create")
            })),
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
            .initialize(self.fixes, self.client.filter(), &mut capabilities);

        Ok(InitializeResult {
            capabilities,
            server_info: Some(ServerInfo {
                name: "vlie".to_owned(),
                version: Some(env!("CARGO_PKG_VERSION").to_owned()),
            }),
        })
    }

    /// Index the workspace roots, as cancellable work-done progress, once
    /// the client has the `initialize` result (REQ-8264, REQ-9826). A
    /// session without a root indexes too, because indexing is what raises
    /// the availability level and loads the platform its documents compile
    /// against.
    fn initialized(&mut self) {
        if self.release_notices
            && let Some(roots) = &self.connection_roots
        {
            self.release_notices = false;
            release_notice::start(self.client.clone(), roots.clone());
        }
        self.syncs.queue_first_syncs(self.roots.clone());
        crate::workspace::request_configuration(self);
        if self.workspace.started {
            self.level_reached();
            return;
        }
        self.workspace.started = true;
        self.workspace.leader = Some(self.connection_id);
        crate::idle::start(self);
        self.workspace.rebuilds.indexing();
        window::start_progress(self, "Indexing", Index);
    }

    pub(crate) fn open_files_parsed(&mut self) {
        if self.workspace.db.availability() == AvailabilityLevel::Lexical {
            self.workspace
                .db
                .set_availability(AvailabilityLevel::OpenFilesParsed);
            self.level_reached();
        }
    }

    fn level_reached(&mut self) {
        self.workspace
            .diagnostics
            .lock()
            .clear_if_availability_changed(self.workspace.db.availability());
        registration::level_reached(self);
        crate::refresh::request(self, crate::refresh::Cause::LevelReached);
    }

    fn schedule_open_diagnostics(&mut self) {
        let open: Vec<FileId> = self.open.values().map(|doc| doc.file).collect();
        if open.is_empty() {
            delivery::indexed_descriptors(self);
            return;
        }
        for file in open {
            delivery::document_changed(self, file);
        }
    }
}

/// Modern workspace folders take precedence over the legacy root fields.
#[expect(
    deprecated,
    reason = "initialize accepts the legacy rootUri and rootPath fields"
)]
fn initialization_roots(params: &InitializeParams) -> Vec<PathBuf> {
    match &params.workspace_folders_initialize_params.workspace_folders {
        Some(WorkspaceFolders::WorkspaceFolderList(folders)) => folders
            .iter()
            .filter_map(|folder| uri::to_path(&folder.uri))
            .collect(),
        Some(WorkspaceFolders::Null) => Vec::new(),
        None => {
            if let Some(root) = &params.root_uri {
                return uri::to_path(root).into_iter().collect();
            }
            match &params.root_path {
                Some(gen_lsp_types::RootPath::String(path))
                    if Path::new(path).is_absolute() && !path.contains('\0') =>
                {
                    vec![PathBuf::from(path)]
                }
                _ => Vec::new(),
            }
        }
    }
}

/// Register every handler on `router`.
pub fn register(router: &mut Router<ServerState>) {
    router.refuse_requests(crate::poison::refusal);
    router
        .event::<PeerChanged>(|state, changed| {
            if changed.level {
                state.level_reached();
            }
            delivery::files_changed(state);
            ControlFlow::Continue(())
        })
        .event::<RehomeWorkspace>(|state, _| {
            state.rehome_workspace();
            ControlFlow::Continue(())
        });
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
            if state.change_document_checked(&uri, DocumentChange::Edit, |state| {
                state.did_change(params)
            }) {
                crate::idle::edited(state);
            }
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
    crate::refactor_options::register(router);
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
        ServerState::new(Client::closed(filter))
    }
}

#[cfg(test)]
mod tests;
