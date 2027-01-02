// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The server's state and its handlers.
//!
//! Notifications and main-loop events mutate the database; requests read
//! from snapshots or run disk-only work without a snapshot (REQ-1305).
//! The capabilities in the `initialize` result are exactly the ones the
//! server answers (REQ-9813), and each feature
//! decision adds its own as it lands.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::FileId;
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_vfs::Vfs;

pub use self::handlers::{edit_context, register_core, shown_of};
pub use self::indexing::Index;
use crate::bridge::Client;
use crate::delivery;
use crate::guard::Update;
use crate::position::Encoding;
use crate::window;
use crate::workspace::EditorSettings;
use vlie_lsp_delivery::Delivery;
use vlie_lsp_delivery::window::{Progress, Window};
use vlie_lsp_editor_state::document_text::{file_language, language_of};
use vlie_lsp_editor_state::working_set::WorkingSets;
use vlie_lsp_protocol::registration::Registrations;
pub use vlie_lsp_protocol::uri_mapper::{OpenDocument, UriMapper};
use vlie_lsp_workspace_indexing::{
    DiskSourceScanner, PublishedRoot, SourceScanner, WorkspaceSharing,
};

mod handlers;
pub mod indexing;
pub mod membership;
pub mod project_config;
mod release_notice;
mod reload;
mod teardown;

/// Mutable analysis inputs and workspace-scoped background state. A session
/// lends this data to a connection for one serialized handler turn.
pub struct WorkspaceData {
    /// Shared Salsa analysis database of the workspace.
    pub db: VlieDatabase,
    /// Virtual filesystem and connection overlay store.
    pub vfs: Vfs,
    /// The daemon memory link for this shared workspace.
    pub host: Option<Arc<vlie_lsp_memory::host_link::HostLink>>,
    /// Daemon content interner and sibling coordination hooks, when hosted.
    pub sharing: Option<WorkspaceSharing>,
    /// Per-folder interner retentions kept alive while this workspace holds them.
    pub retentions: Vec<vlie_workspace::SessionRetention>,
    /// Roots for which this workspace published a disk-only sibling base.
    pub published_roots: Vec<PublishedRoot>,
    /// The source roots indexing found under every folder.
    pub source_roots: Vec<PathBuf>,
    /// Model and classpath warnings retained for finite workspace calls.
    pub workspace_warnings: Vec<String>,
    /// How indexing found the folders' modules claim a source file, so a
    /// file created later belongs to every compilation that compiles it.
    pub layout: vlie_workspace::SourceLayout,
    /// Per-workspace-root working-set selections in workspace-folder order.
    pub working_sets: WorkingSets,
    /// Local watch sources and the generation they report under.
    pub watch: vlie_lsp_watch::session_watch::Watch,
    /// Discovery and directory reads waiting on the disk.
    pub membership: vlie_lsp_disk_changes::Membership,
    /// The background usage collection's stores (ADR-0452).
    pub usages: vlie_lsp_usage_collection::Collector,
    /// Retained per-file diagnostic reports shared across workspace pulls
    /// and connections, invalidated on database writes without holding the
    /// lock across Salsa queries.
    pub diagnostics: Arc<parking_lot::Mutex<vlie_ide_diagnostic_reports::DiagnosticCache>>,
    /// How many internal changes, such as a project reload, a file changed
    /// on disk or new usage counts, the database has taken. A request an
    /// edit cancelled reruns, and one an internal change cancelled answers
    /// `ContentModified` (ADR-0457, REQ-9817).
    pub internal_changes: u64,
    /// How many main-loop writes the database has taken, counted by
    /// [`ServerState::before_db_mutation`], so a request deferred for a
    /// `PriorityLayer` permit can tell whether any write, which would have
    /// cancelled it had it been running, landed while it waited (REQ-1300).
    pub db_mutations: u64,
    /// The background jobs' generations (ADR-0457).
    pub jobs: vlie_lsp_scheduling::jobs::Jobs,
    /// The snapshots handed to analysis threads, which a write past 16 live
    /// snapshots drops while no thread has claimed them (REQ-8796).
    pub snapshots: vlie_lsp_scheduling::snapshots::SnapshotGuard,
    /// The reloads that renumbered the files, and the runs that wait for
    /// the workspace index being built (REQ-9865).
    pub rebuilds: vlie_lsp_execution::deferred::Rebuilds<ServerState>,
    /// The progress of the indexing in flight. A reload or a later indexing
    /// cancels and ends it, so the client never keeps the bar of a scan the
    /// server won't install.
    pub indexing: Option<Progress>,
    /// Whether a source scan can still install reads older than disk notifications.
    pub scanning_sources: bool,
    /// Port scanning workspace sources and checkout stores off the writer loop.
    pub(crate) source_scanner: Arc<dyn SourceScanner>,
    /// The source paths a close or a disk change brought up to date while
    /// the indexing in flight read the workspace. Its reads are older, so
    /// installing them would undo those changes, and each path is read
    /// again once the scan lands (REQ-8799, REQ-8800).
    pub synced_while_indexing: FxHashSet<PathBuf>,
    /// Per-folder model freshness state and diagnostic anchors.
    pub staleness: vlie_lsp_build_state::staleness::Staleness,
    /// Port evaluating each workspace folder's build-model freshness on disk.
    pub(crate) model_check: Arc<dyn vlie_lsp_build_state::staleness::ModelCheck>,
    /// Build-input observations and deduplicated sync prompt history.
    pub build_prompts: vlie_lsp_build_state::prompts::BuildPrompts,
    /// The `.vlie.toml` configuration of each workspace folder in root order.
    /// The first also supplies language versions, extensions and analysis settings.
    pub project_configs: Vec<(PathBuf, vlie_sync_dispatch::Config)>,
    /// The resolved `[lint].baseline` path of each workspace folder in root order.
    pub baseline_paths: Vec<Option<PathBuf>>,
    /// Where memory reclamation stands (ADR-0871).
    pub idle: vlie_lsp_memory::Idle,
    /// The background warming of the installed classpath's archive indexes.
    /// Demand lookups stay authoritative; this only decides whether one
    /// blocks. Replaced with each installed classpath and cancelled by a
    /// reload, a shutdown or the session's end.
    pub classpath_prefetch: vlie_library_index::Prefetch,
    /// Whether `initialized` has started initial workspace indexing.
    pub started: bool,
    /// Bootstrap fingerprints captured when each folder's scan ran.
    pub fingerprints: Vec<vlie_workspace::BootstrapFingerprint>,
    /// Connection-owned open editor buffers across attached clients.
    pub overlays: vlie_lsp_editor_state::overlays::Overlays,
    /// Attached client connections sharing this workspace.
    pub clients: FxHashMap<u64, WorkspaceClient>,
    /// Monotonic counter incremented when client membership or folders change.
    pub clients_generation: u64,
    leader: Option<u64>,
    roots: Vec<PathBuf>,
    /// Changes to the union of attached folders across connections.
    pub root_generation: u64,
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
            watch: Default::default(),
            membership: Default::default(),
            usages: Default::default(),
            diagnostics: Arc::new(parking_lot::Mutex::new(
                vlie_ide_diagnostic_reports::DiagnosticCache::new(),
            )),
            internal_changes: 0,
            db_mutations: 0,
            jobs: vlie_lsp_scheduling::jobs::Jobs::default(),
            snapshots: vlie_lsp_scheduling::snapshots::SnapshotGuard::default(),
            rebuilds: Default::default(),
            indexing: None,
            scanning_sources: false,
            source_scanner: Arc::new(DiskSourceScanner),
            synced_while_indexing: FxHashSet::default(),
            staleness: vlie_lsp_build_state::staleness::Staleness::default(),
            model_check: Arc::new(vlie_lsp_build_state::staleness::DiskModelCheck),
            build_prompts: Default::default(),
            project_configs: Vec::new(),
            baseline_paths: Vec::new(),
            idle: vlie_lsp_memory::Idle::default(),
            classpath_prefetch: vlie_library_index::Prefetch::default(),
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

/// One editor connection attached to a shared workspace.
pub struct WorkspaceClient {
    pub(crate) client: Client,
    roots: Vec<PathBuf>,
    /// The editor, as [`membership::editor_name`] names it.
    editor: Arc<str>,
}

struct PeerChanged {
    level: bool,
}

struct RehomeWorkspace;

/// Owned inputs to a trust decision. Capturing or comparing these values
/// touches no filesystem; probing a root may read the user trust list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderTrustProbe {
    policy: vlie_sync_dispatch::TrustPolicy,
    config_dir: Option<PathBuf>,
    confined: bool,
}

impl FolderTrustProbe {
    /// Whether this policy and the current trust list authorize the root.
    pub fn is_trusted(&self, root: &Path) -> bool {
        if self.confined {
            return false;
        }
        match self.policy {
            vlie_sync_dispatch::TrustPolicy::ClientTrusted => true,
            vlie_sync_dispatch::TrustPolicy::ClientUntrusted => false,
            vlie_sync_dispatch::TrustPolicy::UserList => {
                vlie_sync_dispatch::is_workspace_trusted_in(root, self.config_dir.as_deref())
            }
        }
    }
}

/// Everything the handlers share.
pub struct ServerState {
    /// Shared workspace state lent to this connection during a turn.
    pub workspace: WorkspaceData,
    /// Unique numeric identifier of this editor connection.
    pub connection_id: u64,
    /// The editor at the other end, for messages that name this session.
    editor_name: Arc<str>,
    /// Workspace roots explicitly owned by this connection.
    pub connection_roots: Option<Vec<PathBuf>>,
    /// Last `WorkspaceData::clients_generation` synchronized for this connection.
    pub synced_clients_generation: Option<u64>,
    /// Last `Rebuilds::reloads` synchronized into `self.open`.
    pub synced_reloads: Option<u64>,
    /// Changes to this connection's folder attachments invalidate disk work.
    pub folder_generation: u64,
    /// Outgoing LSP client bridge for this connection.
    pub client: Client,
    pub(crate) release_notices: bool,
    /// The workspace folders, in the order the client gave them.
    pub roots: Vec<PathBuf>,
    /// The providers code actions come from.
    pub fixes: vlie_ide_code_actions::code_actions::CodeActionRegistry,
    /// Daemon endpoint publishing workspace folder attachments.
    pub session_endpoint: Option<Arc<crate::session::SessionEndpoint>>,
    /// The editor settings in force (ADR-0445).
    pub settings: EditorSettings,
    /// Workspace trust signaled by the client's `initializationOptions.trusted`
    /// (`UserList` when omitted, falling back to `trust.toml`).
    pub client_trust: vlie_sync_dispatch::TrustPolicy,
    /// Optional per-user config directory override for `trust.toml` lookups,
    /// allowing integration tests to isolate per-user trust without mutating
    /// process-global environment variables.
    pub trust_config_dir: Option<PathBuf>,
    pub(crate) workspace_cache_dir: PathBuf,
    /// Negotiated LSP position encoding for this connection.
    pub encoding: Encoding,
    /// Documents currently held open by this connection, keyed by path.
    pub open: FxHashMap<PathBuf, OpenDocument>,
    /// Diagnostic delivery mode, debounce, and publication tracking.
    pub delivery: Delivery,
    /// Dynamic capability registration tracking for this connection.
    pub registrations: Registrations,
    /// Window progress, condition notice, trace, and telemetry state.
    pub window: Window,
    /// The last semantic tokens sent for each document.
    pub semantic: vlie_lsp_protocol::semantic_cache::SemanticCache,
    /// The completion request in flight per document, which a newer one
    /// for the same document supersedes (REQ-1355).
    pub completions: vlie_lsp_scheduling::superseding::Superseding,
    /// The symbols accepted from completion lists in this session, which
    /// boost them in later lists. Held outside Salsa, so accepting writes
    /// no input (REQ-1348).
    pub recency: crate::recency::Recency,
    /// The `vlie-lib` documents the client fetched (ADR-0448).
    pub library: vlie_lsp_editor_state::library_documents::Served,
    /// Where library documents are extracted for a client that fetches no
    /// content; a document under it is a library's, never workspace source
    /// (ADR-0458).
    pub library_root: PathBuf,
    /// The background budget `PriorityLayer` sizes, which background
    /// requests, snapshot jobs and the workers of their diagnostics batches
    /// share so the interactive capacity it leaves free holds for all of
    /// them (REQ-1300); `None` runs every job at once and every diagnostics
    /// batch serially, as a state without the layer in front does.
    pub background: Option<vlie_lsp_scheduling::priority::Budget>,
    /// How many times the editor settings were requested; only the answer to
    /// the latest request applies.
    pub configuration_requests: u64,
    /// Whether the initial configuration change registration awaits a reply.
    pub configuration_registration_pending: bool,
    /// The build syncs in flight, one per folder.
    pub syncs: vlie_lsp_build_state::sync::Syncs,
    /// The documents whose text an unfinished change left unknown.
    pub poisoned: vlie_lsp_editor_state::poison::Poisoned,
    /// The refreshes waiting to go out (ADR-0461).
    pub refresh: vlie_lsp_delivery::refresh::Refresh,
    /// The `[format]` tables of the nearest `.vlie.toml` of each file, read
    /// on demand: formatting answers before indexing ends and for files
    /// outside the first folder.
    pub format_configs: vlie_lsp_editor_state::format_configs::WorkspaceFormats,
    /// Set by the `shutdown` request, after which no warming or idle
    /// reclamation starts.
    pub shutting_down: bool,
    /// The client's `jobs` initialization option, which outranks every other
    /// source of the job count.
    pub requested_jobs: Option<usize>,
    /// Guard preventing duplicate or re-entrant file-creation edits.
    pub file_ops: crate::workspace::FileOpsGuard,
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
        let format_configs =
            vlie_lsp_editor_state::format_configs::WorkspaceFormats::new(client.clone());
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
            client_trust: vlie_sync_dispatch::TrustPolicy::UserList,
            trust_config_dir: None,
            workspace_cache_dir: vlie_core::user_cache_dir(),
            encoding: Encoding::Utf16,
            open: FxHashMap::default(),
            delivery: Delivery::default(),
            registrations: Registrations::default(),
            window,
            semantic: vlie_lsp_protocol::semantic_cache::SemanticCache::default(),
            completions: vlie_lsp_scheduling::superseding::Superseding::default(),
            recency: crate::recency::Recency::default(),
            library: vlie_lsp_editor_state::library_documents::Served::default(),
            library_root: vlie_lsp_editor_state::library_documents::extracted_root(),
            background: None,
            configuration_requests: 0,
            configuration_registration_pending: false,
            syncs: vlie_lsp_build_state::sync::Syncs::default(),
            poisoned: vlie_lsp_editor_state::poison::Poisoned::default(),
            refresh: Default::default(),
            format_configs,
            shutting_down: false,
            requested_jobs: None,
            file_ops: crate::workspace::FileOpsGuard::default(),
        }
    }

    /// Configure an explicit workspace index cache base before indexing.
    pub fn set_workspace_cache_dir(&mut self, cache: PathBuf) {
        self.workspace_cache_dir = cache;
    }

    /// Replace the port that reads and hashes build files during freshness checks.
    pub fn set_model_check(
        &mut self,
        model_check: Arc<dyn vlie_lsp_build_state::staleness::ModelCheck>,
    ) {
        self.workspace.model_check = model_check;
    }

    /// Offer and compute code actions with `codeActions` instead of the built-in
    /// providers.
    pub fn set_code_action_registry(
        &mut self,
        fixes: vlie_ide_code_actions::code_actions::CodeActionRegistry,
    ) {
        self.fixes = fixes;
    }

    /// Configure the directory used for per-user trust lookups.
    pub fn set_trust_config_dir(&mut self, trust_config_dir: Option<PathBuf>) {
        self.trust_config_dir = trust_config_dir;
    }

    /// The directory that holds the per-user trust list: the configured one,
    /// or the user's.
    pub fn trust_config_dir(&self) -> Option<PathBuf> {
        self.trust_config_dir
            .clone()
            .or_else(vlie_core::user_config_dir)
    }

    /// Capture the policy and configuration location for an owned trust probe.
    pub fn folder_trust_probe(&self) -> FolderTrustProbe {
        FolderTrustProbe {
            policy: self.client_trust,
            config_dir: self.trust_config_dir(),
            confined: vlie_runtime::filesystem::is_confined(),
        }
    }

    /// Whether `root` is trusted for build and extension execution.
    /// An explicit client policy overrides the user list.
    pub fn is_folder_trusted(&self, root: &Path) -> bool {
        self.folder_trust_probe().is_trusted(root)
    }

    /// Mark the write about to happen as an internal change, not a
    /// document edit, so the requests it cancels answer `ContentModified`.
    pub fn internal_change(&mut self) {
        self.workspace.internal_changes += 1;
    }

    /// Remember the source at `path`, which a close or a disk change just
    /// brought up to date, while indexing reads the workspace, so the scan's
    /// older read of it doesn't undo the change when it lands.
    pub fn synced_from_disk(&mut self, path: &Path) {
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

    /// Override the [`SourceScanner`] port used for background workspace
    /// source scans.
    pub fn set_source_scanner(&mut self, scanner: Arc<dyn SourceScanner>) {
        self.workspace.source_scanner = scanner;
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
        let open = self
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
            });
        // This connection's own spelling of a folder comes before the
        // one another connection of the workspace gave it.
        let roots = self
            .connection_roots
            .iter()
            .flatten()
            .chain(&self.roots)
            .map(|root| (Vfs::canonical_path(root), root.clone()))
            .collect();
        UriMapper::new(
            open,
            roots,
            vlie_lsp_editor_state::library_documents::library_uris(
                self.client.filter().negotiated().text_document_content,
                self.library_root.clone(),
            ),
            Vfs::canonical_path,
        )
    }

    pub(super) fn initialize(
        &mut self,
        params: &gen_lsp_types::InitializeParams,
    ) -> Result<gen_lsp_types::InitializeResult, async_lsp::ResponseError> {
        use gen_lsp_types::{
            InitializeResult, Save, ServerCapabilities, ServerInfo, TextDocumentSync,
            TextDocumentSyncKind, TextDocumentSyncOptions,
        };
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
        let threads = vlie_lsp_scheduling::execution::analysis_scheduler()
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
            execute_command_provider: Some(crate::protocol::execute_command_options()),
            experimental: Some(crate::protocol::experimental()),
            ..ServerCapabilities::default()
        };
        if let Some(workspace) = capabilities.workspace.as_mut()
            && self.client.filter().negotiated().text_document_content
        {
            workspace.text_document_content = Some(gen_lsp_types::TextDocumentContent::Options(
                gen_lsp_types::TextDocumentContentOptions {
                    schemes: vec![crate::uri::LIBRARY_SCHEME.to_owned()],
                },
            ));
        }
        // Every feature above `Lexical` is advertised here or registered at
        // its level, as the client's dynamic registration decides (ADR-0432).
        let kinds: Vec<_> = self
            .fixes
            .offered_kinds()
            .into_iter()
            .map(vlie_ide_edit::code_action_api::CodeActionKind::as_str)
            .collect();
        self.registrations
            .initialize(&kinds, self.client.filter(), &mut capabilities);

        Ok(InitializeResult {
            capabilities,
            server_info: Some(ServerInfo {
                name: "vlie".to_owned(),
                version: Some(env!("CARGO_PKG_VERSION").to_owned()),
            }),
        })
    }
}

/// Modern workspace folders take precedence over the legacy root fields.
#[expect(
    deprecated,
    reason = "initialize accepts the legacy rootUri and rootPath fields"
)]
fn initialization_roots(params: &gen_lsp_types::InitializeParams) -> Vec<PathBuf> {
    match &params.workspace_folders_initialize_params.workspace_folders {
        Some(gen_lsp_types::WorkspaceFolders::WorkspaceFolderList(folders)) => folders
            .iter()
            .filter_map(|folder| crate::uri::to_path(&folder.uri))
            .collect(),
        Some(gen_lsp_types::WorkspaceFolders::Null) => Vec::new(),
        None => {
            if let Some(root) = &params.root_uri {
                return crate::uri::to_path(root).into_iter().collect();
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
