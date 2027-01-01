// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The analysis retained between commands for one canonical workspace.

mod scheduling;
pub use scheduling::saturate_batch;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;
use rustc_hash::FxHashSet;
use salsa::Setter as _;
pub use vlie_salsa::CallCancellation;

use vlie_diagnostics::Severity;
use vlie_salsa::Db as _;
use vlie_vfs::{ChangeKind, DiskReceiver, FileDurability, NativeWatcher, Vfs};

use crate::{LoadTimings, Loaded, Sources, load_with_sharing};

pub mod editor;
mod script;
pub use script::{EditorRun, RunSource, run_script_with_editor};

#[cfg(feature = "test-utils")]
thread_local! {
    pub static HOOK_CANONICALIZATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Lookup callback finding a warm sibling base snapshot in `partition` whose
/// root differs from `root`.
pub type SiblingLookup = dyn Fn(vlie_workspace::InternerPartition, &Path) -> Option<Arc<vlie_workspace_git::SiblingBase>>
    + Send
    + Sync;

/// Publication callback recording (or clearing on `None`) a session's disk-only
/// sibling base snapshot.
pub type SiblingPublisher = dyn Fn(Option<Arc<vlie_workspace_git::SiblingBase>>) + Send + Sync;

/// Daemon-provided content interner and sibling coordination hooks for one
/// workspace session.
#[derive(Clone)]
pub struct SharingContext {
    /// Daemon-wide content-addressed interner.
    pub interner: Arc<vlie_workspace::ContentInterner>,
    /// Tenant partition key for this session.
    pub tenant: vlie_workspace::TenantId,
    /// Find a warm sibling worktree in the same `(TenantId, RepoGroupId)`.
    pub find_sibling: Arc<SiblingLookup>,
    /// Publish or clear this session's disk-only base snapshot.
    pub publish_sibling: Arc<SiblingPublisher>,
}

struct AsyncWatcher {
    cancelled: Arc<AtomicBool>,
    ready: Arc<Mutex<Option<(NativeWatcher, DiskReceiver)>>>,
}

impl AsyncWatcher {
    fn spawn(reader: vlie_vfs::DiskReader, roots: Vec<PathBuf>) -> Self {
        let cancelled = Arc::new(AtomicBool::new(false));
        let ready = Arc::new(Mutex::new(None));
        let cancel_flag = Arc::clone(&cancelled);
        let ready_slot = Arc::clone(&ready);
        let started = std::thread::Builder::new()
            .name("vlie-watch-init".to_owned())
            .spawn(move || {
                if cancel_flag.load(Ordering::Acquire) {
                    return;
                }
                let (sender, receiver) =
                    vlie_vfs::disk_channel(vlie_vfs::DISK_EVENT_CHANNEL_CAPACITY);
                let mut watcher =
                    match NativeWatcher::forwarding(sender, move |path| reader.concerns(path)) {
                        Ok(watcher) => watcher,
                        Err(error) => {
                            tracing::warn!(%error, "cannot initialize the workspace watcher; \
                             calls verify disk state by scanning");
                            return;
                        }
                    };
                for root in &roots {
                    if cancel_flag.load(Ordering::Acquire) {
                        return;
                    }
                    if let Err(error) = watcher.watch(root) {
                        tracing::debug!(
                            path = %root.display(),
                            %error,
                            "cannot watch workspace source root"
                        );
                    }
                }
                let mut ready = ready_slot.lock();
                if !cancel_flag.load(Ordering::Acquire) {
                    *ready = Some((watcher, receiver));
                }
            });
        if let Err(error) = started {
            tracing::warn!(%error, "cannot start the workspace watcher; \
                 calls verify disk state by scanning");
        }
        Self { cancelled, ready }
    }

    fn drain_known(&self, vfs: &Vfs, events: &mut Vec<vlie_vfs::RawFileEvent>) {
        let guard = self.ready.lock();
        if let Some((_, receiver)) = guard.as_ref() {
            for _ in 0..vlie_vfs::DISK_EVENT_CHANNEL_CAPACITY {
                let Ok(mut event) = receiver.try_recv_event() else {
                    break;
                };
                if let Some(file) = vfs.lookup(&event.path) {
                    event.path = vfs.file_path(file).to_path_buf();
                    event.kind = ChangeKind::Modified;
                    events.push(event);
                }
            }
        }
    }
}

impl Drop for AsyncWatcher {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        *self.ready.lock() = None;
    }
}

/// The state a workspace retains across CLI checks. A standalone check uses
/// the same state for one call.
#[derive(Default)]
pub struct WorkspaceSession {
    loaded: Option<Loaded>,
    pub editor: Option<Arc<vlie_lsp::session::SessionEndpoint>>,
    pub text_source: vlie_lsp::session::TextSource,
    settings: Option<vlie_workspace::BootstrapSettings>,
    watcher: Option<AsyncWatcher>,
    retain_watcher: bool,
    archive_stamps: Vec<vlie_workspace::ArchiveStamp>,
    sharing: Option<SharingContext>,
    retention: Option<vlie_workspace::SessionRetention>,
    repo_group: Option<vlie_workspace::RepoGroupId>,
    delta_files: Option<usize>,
    pub cancellation: Option<Arc<CallCancellation>>,
    pub probe: Option<vlie::cli::SessionProbe>,
    pub baseline_override: Option<Arc<vlie_workspace::Baseline>>,
}

/// A prepared session and the work spent making it current.
pub struct Prepared<'a> {
    pub loaded: &'a mut Loaded,
    pub timings: LoadTimings,
    pub warm: bool,
}

/// The size of a service query's answer and whether it reused the session.
pub struct QueryResult {
    pub count: usize,
    pub warm: bool,
    /// The text source for each file with unsaved editor text.
    pub text_sources: Vec<(PathBuf, vlie_lsp::session::TextSource)>,
}

/// Why a service query could not produce an answer.
#[derive(Debug, thiserror::Error)]
pub enum QueryError {
    #[error(transparent)]
    Config(#[from] vlie_sync_dispatch::ConfigError),
    #[error("the query needs a source file")]
    MissingFile,
    #[error("the file is not indexed")]
    NotIndexed,
    #[error("the query needs a byte offset")]
    MissingOffset,
    #[error("no symbol at the offset")]
    NoSymbol,
    #[error("{0}")]
    Rename(vlie_ide_rename::RenameError),
    #[error(transparent)]
    Editor(#[from] vlie_lsp::session::SessionError),
}

impl WorkspaceSession {
    /// A daemon session registers source watchers. A default session uses
    /// exactly the same bootstrap and freshness logic without that resource.
    pub fn retained() -> Self {
        let mut session = Self::default();
        session.retain_watcher = true;
        session
    }

    /// A daemon session wired into the daemon's content-addressed interner and
    /// sibling worktree registry.
    pub fn retained_with_sharing(sharing: SharingContext) -> Self {
        let mut session = Self::default();
        session.retain_watcher = true;
        session.sharing = Some(sharing);
        session
    }

    /// Discard any loaded database, watcher, and interner references while
    /// preserving this session's daemon sharing hooks.
    pub fn reset_retained(&mut self) {
        self.hibernate();
        self.settings = None;
        self.cancellation = None;
        self.probe = None;
    }

    /// Release all interner references held by this session and prune dead
    /// entries from its partition.
    fn release_interned(&mut self) {
        if let Some(sharing) = &self.sharing {
            (sharing.publish_sibling)(None);
        }
        let partition = self.retention.take().map(|retention| retention.partition());
        self.delta_files = None;
        if let (Some(sharing), Some(partition)) = (&self.sharing, partition) {
            sharing.interner.prune(partition);
        }
    }

    /// Set an explicit CLI `--baseline` override for checks on this session.
    pub fn set_baseline_override(&mut self, baseline: Option<Arc<vlie_workspace::Baseline>>) {
        self.baseline_override = baseline;
    }

    pub fn baseline_load(&self) -> crate::BaselineLoad {
        match &self.baseline_override {
            Some(baseline) => crate::BaselineLoad::Override(Arc::clone(baseline)),
            None => crate::BaselineLoad::Configured,
        }
    }

    /// Attach the CLI call to an editor's main loop when it serves this root.
    /// Ending the attachment also releases any temporary disk fallback.
    pub fn set_editor(&mut self, editor: Option<Arc<vlie_lsp::session::SessionEndpoint>>) {
        if editor.is_some() || (self.editor.is_some() && self.is_loaded()) {
            self.hibernate();
            self.settings = None;
        }
        self.editor = editor;
    }

    /// Select the text the finite check uses.
    pub fn set_text_source(&mut self, source: vlie_lsp::session::TextSource) {
        self.text_source = source;
    }

    /// Associate the current daemon call with its own cancellation token.
    pub fn set_cancellation(&mut self, cancellation: Option<Arc<CallCancellation>>) {
        if let Some(loaded) = &mut self.loaded {
            loaded.db.set_call(cancellation.clone());
        }
        self.cancellation = cancellation;
    }

    /// Install a one-call probe of the retained check boundary.
    pub fn set_probe(&mut self, probe: Option<vlie::cli::SessionProbe>) {
        self.probe = probe;
    }

    /// Capture earlier disk texts for hook paths before refreshing the retained
    /// workspace. Event-supplied buffers take precedence, then retained texts,
    /// then the changed-file baseline from Git.
    pub fn hook_before_buffers(
        &self,
        project_root: &Path,
        paths: &[PathBuf],
        supplied: &[(PathBuf, Arc<str>)],
    ) -> Vec<(PathBuf, Arc<str>)> {
        let canonical = |path: &Path| {
            #[cfg(feature = "test-utils")]
            HOOK_CANONICALIZATIONS.with(|count| count.set(count.get() + 1));
            Vfs::canonical_path(path)
        };
        let mut buffers: Vec<_> = supplied
            .iter()
            .map(|(path, text)| (canonical(path), Arc::clone(text)))
            .collect();
        let mut seen: FxHashSet<_> = buffers.iter().map(|(path, _)| path.clone()).collect();
        let root = Vfs::canonical_path(project_root);
        let loaded = self
            .loaded
            .as_ref()
            .filter(|loaded| loaded.project_root == root);
        let mut missing = FxHashSet::default();
        for path in paths {
            let path = canonical(path);
            if !seen.insert(path.clone()) {
                continue;
            }
            if let Some(loaded) = loaded
                && let Some(id) = loaded.vfs.lookup(&path)
                && !loaded.vfs.has_overlay(id)
                && let Some(file) = loaded.db.lookup_file(id)
            {
                let text = file.content(&loaded.db);
                if !loaded.vfs.disk_reader().read(&path)
                    .is_ok_and(|disk| matches!(disk, vlie_vfs::DiskRead::Loaded { content, .. } if content == *text))
                {
                    buffers.push((path, Arc::clone(text)));
                    continue;
                }
            }
            missing.insert(path);
        }
        if !missing.is_empty()
            && let Some(from_git) = crate::scope::hook_baseline_buffers(project_root, &missing)
        {
            buffers.extend(from_git);
        }
        buffers
    }

    /// Capture disk-backed texts from the retained workspace when it matches
    /// `project_root`, so a read-only ref overlay can share unchanged files
    /// without re-reading them from disk or touching editor overlays.
    pub fn working_tree_snapshot(
        &self,
        project_root: &Path,
    ) -> Option<vlie_workspace::WorkingTreeSnapshot> {
        let loaded = self.loaded.as_ref()?;
        let canonical = project_root
            .canonicalize()
            .unwrap_or_else(|_| project_root.to_path_buf());
        if loaded.project_root != canonical {
            return None;
        }
        Some(vlie_workspace::WorkingTreeSnapshot::from_workspace(
            &loaded.db,
            &loaded.vfs,
        ))
    }

    /// Run one read-only service query with the same disk freshness and
    /// analysis state as a check. The benchmark reports its result count.
    ///
    /// # Errors
    /// Returns an error when the workspace or requested symbol cannot be read.
    pub fn query(
        &mut self,
        root: &Path,
        operation: vlie::cli::QueryOperation,
        file: Option<&Path>,
        offset: Option<u32>,
    ) -> Result<QueryResult, QueryError> {
        let mut text_sources = Vec::new();
        if let Some(editor) = &self.editor {
            let mut restarts = editor::Restarts::default();
            let result = loop {
                match editor::snapshot_result(self.cancellation.as_ref(), |reads| {
                    self.query_editor(editor, root, operation, file, offset, reads)
                }) {
                    Err(QueryError::Editor(error)) if restarts.allow(&error) => {}
                    result => break result,
                }
            };
            match result {
                Err(QueryError::Editor(error)) if error.can_fallback() => {
                    let root = Vfs::canonical_path(root);
                    text_sources = editor
                        .unsaved_paths()
                        .into_iter()
                        .filter(|path| path.starts_with(&root))
                        .map(|path| (path, vlie_lsp::session::TextSource::Disk))
                        .collect();
                }
                result => return result,
            }
        }
        let Prepared { loaded, warm, .. } =
            self.prepare(root, None, None, None, Sources::Project, &mut |warning| {
                tracing::warn!("{warning}");
            })?;
        let count = query_count(&loaded.db, &loaded.vfs, operation, file, offset)?;
        Ok(QueryResult {
            count,
            warm,
            text_sources,
        })
    }

    pub fn prepare(
        &mut self,
        root: &Path,
        config: Option<&Path>,
        jobs: Option<usize>,
        min_severity: Option<Severity>,
        sources: Sources,
        on_warning: &mut dyn FnMut(&str),
    ) -> Result<Prepared<'_>, vlie_sync_dispatch::ConfigError> {
        self.prepare_with_baseline(
            root,
            crate::LoadOptions {
                config_path: config,
                jobs_flag: jobs,
                min_severity,
                baseline_load: crate::BaselineLoad::Ignore,
            },
            sources,
            on_warning,
        )
        .map_err(|error| match error {
            crate::LoadConfigError::Config(error) => error,
            crate::LoadConfigError::Baseline(error) => {
                unreachable!("BaselineLoad::Ignore never loads a baseline: {error}")
            }
        })
    }

    pub fn prepare_with_baseline(
        &mut self,
        root: &Path,
        options: crate::LoadOptions<'_>,
        sources: Sources,
        on_warning: &mut dyn FnMut(&str),
    ) -> Result<Prepared<'_>, crate::LoadConfigError> {
        let crate::LoadOptions {
            config_path: config,
            jobs_flag: jobs,
            min_severity,
            baseline_load,
        } = options;
        let started = std::time::Instant::now();
        let settings = vlie_workspace::BootstrapSettings::read(root, config);
        if self.settings.as_ref() == Some(&settings)
            && self
                .loaded
                .as_ref()
                .is_some_and(|loaded| loaded.layout.roots_match())
            && self
                .archive_stamps
                .iter()
                .all(vlie_workspace::ArchiveStamp::is_current)
        {
            let loaded = self
                .loaded
                .as_mut()
                .expect("settings are recorded only after a successful load");
            loaded.pending_persist.join();
            // The scanner verifies every known file. Watcher events that
            // arrived meanwhile also request a read of their known paths;
            // validation checks the current disk state, even for an old
            // deletion event. Discovery handles newly created paths.
            let snapshot = loaded.vfs.snapshot_for_scanner();
            let vlie_vfs::KnownFileScan {
                mut events,
                mut unread,
            } = vlie_vfs::scan_known_files_with_errors(&snapshot);
            if let Some(watcher) = &self.watcher {
                watcher.drain_known(&loaded.vfs, &mut events);
            }
            let (changes, snapshot) = if events.is_empty() {
                (vlie_workspace::ChangeSummary::default(), snapshot)
            } else {
                let validated = loaded
                    .vfs
                    .validate_disk_events(&events, |_| FileDurability::Medium);
                unread.extend(validated.unread);
                let changes = vlie_workspace::apply_disk_changes(
                    &mut loaded.db,
                    &loaded.vfs,
                    validated.changes,
                );
                (changes, loaded.vfs.snapshot_for_scanner())
            };
            let mut disk_updated = !events.is_empty();
            if changes.needs_reconcile() || loaded.layout.discovery_changed(&snapshot) {
                let discovery = vlie_workspace::Discovery::from_snapshot(&settings.root, &snapshot);
                let reconciled = vlie_workspace::reconcile_membership(
                    &mut loaded.db,
                    &mut loaded.vfs,
                    &discovery,
                    &changes.arrived,
                );
                unread.extend(reconciled.unread);
                loaded.layout = discovery.into_layout();
                loaded.files_indexed = loaded
                    .db
                    .workspace()
                    .map(|workspace| workspace.files(&loaded.db).to_vec())
                    .unwrap_or_default();
                disk_updated = true;
            }
            loaded.layout.record_unread(unread);
            if disk_updated
                && let Some(sharing) = &self.sharing
                && let Some(group) = self.repo_group
            {
                let partition = vlie_workspace::InternerPartition::new(sharing.tenant, group);
                let keepers = loaded
                    .db
                    .workspace()
                    .map(|workspace| workspace.copy_keepers(&loaded.db).clone())
                    .unwrap_or_default();
                let (base, retention) = vlie_workspace_git::refresh_sibling_base(
                    &mut loaded.db,
                    &loaded.vfs,
                    vlie_workspace_git::RefreshSiblingBaseArgs {
                        root: &loaded.project_root,
                        model_fingerprint: loaded.model_fingerprint,
                        files_indexed: &loaded.files_indexed,
                        copy_keepers: &keepers,
                        generated_roots_rel: loaded.generated_roots_rel.clone(),
                        interner: &sharing.interner,
                        partition,
                    },
                );
                self.retention = Some(retention);
                (sharing.publish_sibling)(base);
                sharing.interner.prune(partition);
            }
            // Reload the validated extension sources and configuration. The
            // workspace only updates Salsa inputs whose values changed.
            loaded.warnings.retain(|warning| {
                !warning.starts_with("extension ")
                    && !warning.starts_with("Workspace extensions skipped until trusted:")
                    && warning != vlie_sync_dispatch::config::WORKSPACE_DAEMON_WARNING
            });
            let resolved_config_path = config
                .map(Path::to_path_buf)
                .or_else(|| vlie_sync_dispatch::find_config_file(root));
            let config = match &resolved_config_path {
                Some(path) => vlie_sync_dispatch::load(path)?,
                None => vlie_sync_dispatch::Config::default(),
            };
            let effective_baseline = crate::load_effective_baseline(
                root,
                resolved_config_path.as_deref(),
                &config,
                baseline_load,
            )?;
            if config.daemon_ignored {
                loaded
                    .warnings
                    .push(vlie_sync_dispatch::config::WORKSPACE_DAEMON_WARNING.into());
            }
            let (resolved, source) = vlie_analysis::resolve_jobs(jobs, config.analysis.jobs);
            let budget = vlie_core::MemoBudget::Pool {
                threads: resolved.threads(),
                scale: config
                    .analysis
                    .memo_scale
                    .unwrap_or(vlie_core::config_defaults::MEMO_SCALE),
            };
            if loaded.jobs.threads() != resolved.threads() {
                crate::size_memos(
                    &mut loaded.db,
                    vlie_core::MemoBudget::Restore {
                        threads: resolved.threads(),
                        scale: config
                            .analysis
                            .memo_scale
                            .unwrap_or(vlie_core::config_defaults::MEMO_SCALE),
                    },
                    loaded.diet_trees,
                );
            }
            loaded.jobs = resolved;
            loaded.jobs_source = source;
            loaded.memo_budget = budget;
            let diagnostics = crate::installed_diagnostics_config(&loaded.db);
            if diagnostics.min_severity(&loaded.db) != min_severity {
                diagnostics
                    .set_min_severity(&mut loaded.db)
                    .to(min_severity);
            }
            if diagnostics.baseline(&loaded.db) != effective_baseline {
                diagnostics
                    .set_baseline(&mut loaded.db)
                    .to(effective_baseline);
            }
            for warning in &loaded.warnings {
                on_warning(warning);
            }
            vlie_workspace::apply_refactor_options(&mut loaded.db, &config);
            let report = vlie_workspace_extensions::apply_extensions(
                &mut loaded.db,
                &config,
                root,
                settings.trusted.into(),
            );
            loaded.skipped_extensions =
                crate::record_extension_report(report, &mut loaded.warnings, on_warning);
            return Ok(Prepared {
                loaded,
                timings: LoadTimings {
                    workspace_bootstrap: started.elapsed(),
                    ..Default::default()
                },
                warm: true,
            });
        }
        // Release the previous workspace's resources even if the cold load fails.
        self.hibernate();
        self.settings = None;
        let hashes = vlie_workspace::ArchiveStamp::before_load(&settings.root);
        let (loaded, timings, shared_state) = load_with_sharing(
            root,
            crate::LoadOptions {
                config_path: config,
                jobs_flag: jobs,
                min_severity,
                baseline_load,
            },
            sources,
            self.sharing.as_ref(),
            on_warning,
        )?;
        if let Some(shared_state) = shared_state {
            self.repo_group = Some(shared_state.repo_group);
            self.delta_files = shared_state.delta_files;
            self.retention = Some(shared_state.retention);
            if let Some(sharing) = &self.sharing {
                (sharing.publish_sibling)(shared_state.sibling_base);
            }
        }
        if self.retain_watcher {
            self.watcher = Some(AsyncWatcher::spawn(
                loaded.vfs.disk_reader(),
                loaded.source_roots.clone(),
            ));
        }
        self.archive_stamps =
            vlie_workspace::ArchiveStamp::of(&loaded.db, &loaded.missing_archives, hashes);
        self.settings = Some(settings);
        Ok(Prepared {
            loaded: self.loaded.insert(loaded),
            timings,
            warm: false,
        })
    }
}

fn query_count(
    db: &vlie_salsa::VlieDatabase,
    vfs: &Vfs,
    operation: vlie::cli::QueryOperation,
    file: Option<&Path>,
    offset: Option<u32>,
) -> Result<usize, QueryError> {
    let position = || {
        let file = file.ok_or(QueryError::MissingFile)?;
        let id = vfs.lookup(file).ok_or(QueryError::NotIndexed)?;
        if !db
            .workspace()
            .is_some_and(|workspace| workspace.files(db).contains(&id))
        {
            return Err(QueryError::NotIndexed);
        }
        let source = db.lookup_file(id).ok_or(QueryError::NotIndexed)?;
        let offset = rowan::TextSize::from(offset.ok_or(QueryError::MissingOffset)?);
        Ok::<_, QueryError>((source, offset))
    };
    let count = match operation {
        vlie::cli::QueryOperation::Symbols => {
            vlie_ide_symbol_search::workspace_symbols::workspace_symbols(
                db,
                "",
                &vlie_ide_symbol_queries::SearchScope::Workspace,
            )
            .len()
        }
        vlie::cli::QueryOperation::References => {
            let (source, offset) = position()?;
            let symbol = vlie_ide_symbol_queries::symbol_at(db, source, offset)
                .ok_or(QueryError::NoSymbol)?;
            vlie_ide_symbol_queries::find_references(db, &symbol, true).len()
        }
        vlie::cli::QueryOperation::Rename => {
            let (source, offset) = position()?;
            // Keep getter/setter prefixes and the original naming style.
            let (_, name) =
                vlie_ide_rename::prepare_rename(db, source, offset).map_err(QueryError::Rename)?;
            let replacement = format!("{name}VlieBenchmark");
            let transaction = vlie_ide_rename::rename(db, source, offset, &replacement)
                .map_err(QueryError::Rename)?;
            transaction
                .file_edits
                .iter()
                .map(|file| file.edits.len())
                .sum()
        }
    };
    Ok(count)
}

impl WorkspaceSession {
    /// Whether a workspace has been initialized.
    pub fn is_loaded(&self) -> bool {
        self.loaded.is_some()
    }

    /// The cancellation signal of the current watcher.
    #[cfg(feature = "test-utils")]
    pub fn test_watcher_cancellation(&self) -> Option<Arc<AtomicBool>> {
        self.watcher.as_ref().map(|watcher| watcher.cancelled.clone())
    }

    /// Force the disk-change fallback without a watcher.
    #[cfg(feature = "test-utils")]
    pub fn test_remove_watcher(&mut self) {
        self.watcher = None;
    }

    /// Whether there are still stamps from a prior archive scan.
    #[cfg(feature = "test-utils")]
    pub fn test_archive_stamps_empty(&self) -> bool {
        self.archive_stamps.is_empty()
    }

    /// Current loaded workspace, if the session has one.
    pub fn loaded(&self) -> Option<&Loaded> {
        self.loaded.as_ref()
    }

    /// Indexed file count without walking memo tables.
    pub fn file_count(&self) -> usize {
        self.loaded
            .as_ref()
            .map_or(0, |loaded| loaded.files_indexed.len())
    }

    /// Lower bound of retained memo bytes.
    pub fn memo_bytes(&mut self) -> usize {
        self.loaded.as_mut().map_or(0, |loaded| {
            loaded.pending_persist.join();
            vlie_salsa::memo_usage(&mut loaded.db).bytes
        })
    }

    /// Whether the session gave up its database and watcher, and keeps only
    /// what it recorded to load them again.
    pub fn is_hibernated(&self) -> bool {
        self.loaded.is_none() && self.settings.is_some()
    }

    /// Drop every memo the database can compute again, as an idle language
    /// server does, and return the freed pages.
    pub fn sweep_memos(&mut self) {
        if let Some(loaded) = &mut self.loaded {
            loaded.pending_persist.join();
            let (vlie_core::MemoBudget::Pool { threads, scale }
            | vlie_core::MemoBudget::Restore { threads, scale }) = loaded.memo_budget
            else {
                return;
            };
            vlie_lsp::idle::flush_memos(
                &mut loaded.db,
                vlie_core::MemoBudget::Restore { threads, scale },
                loaded.diet_trees,
            );
        }
    }

    /// Delta size (`added + modified + deleted`) recorded when this session
    /// attached to a warm sibling, or `None` for a cold load.
    pub fn delta_files(&self) -> Option<usize> {
        self.delta_files
    }

    /// Drop the database and the watcher. The session keeps its root and the
    /// identities of its project model and configuration, and the next call
    /// loads it again from disk, the workspace store and the stub cache.
    pub fn hibernate(&mut self) {
        self.loaded = None;
        self.watcher = None;
        self.archive_stamps = Vec::new();
        self.release_interned();
    }

    /// Evict old query memos from the retained database.
    pub fn compact(&mut self) {
        if let Some(loaded) = &mut self.loaded {
            loaded.pending_persist.join();
            loaded.db.gc_sweep();
        }
    }
}

impl Drop for WorkspaceSession {
    fn drop(&mut self) {
        self.hibernate();
    }
}
