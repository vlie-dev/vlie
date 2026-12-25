// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The analysis retained between commands for one canonical workspace.

mod scheduling;
pub(crate) use scheduling::saturate_batch;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use salsa::Setter as _;
pub use vlie_salsa::CallCancellation;

use vlie_common::Severity;
use vlie_salsa::Db as _;
use vlie_vfs::{ChangeKind, DiskReceiver, FileDurability, NativeWatcher, Vfs};

use crate::{LoadTimings, Loaded, load};

pub(crate) mod editor;

/// The state a workspace retains across CLI checks. A standalone check uses
/// the same state for one call.
#[derive(Default)]
pub struct WorkspaceSession {
    loaded: Option<Loaded>,
    pub(crate) editor: Option<Arc<vlie_lsp::session::SessionEndpoint>>,
    pub(crate) text_source: vlie_lsp::session::TextSource,
    settings: Option<vlie_workspace::BootstrapSettings>,
    watcher: Option<(NativeWatcher, DiskReceiver)>,
    retain_watcher: bool,
    archive_stamps: Vec<vlie_workspace::ArchiveStamp>,
    pub(crate) cancellation: Option<Arc<CallCancellation>>,
    pub(crate) probe: Option<vlie::cli::SessionProbe>,
}

/// A prepared session and the work spent making it current.
pub(crate) struct Prepared<'a> {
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
    Config(#[from] vlie_project::ConfigError),
    #[error("the query needs a source file")]
    MissingFile,
    #[error("the file is not indexed")]
    NotIndexed,
    #[error("the query needs a byte offset")]
    MissingOffset,
    #[error("no symbol at the offset")]
    NoSymbol,
    #[error("{0}")]
    Rename(vlie_service::RenameError),
    #[error(transparent)]
    Editor(#[from] vlie_lsp::session::SessionError),
}

impl WorkspaceSession {
    /// A daemon session registers source watchers. A default session uses
    /// exactly the same bootstrap and freshness logic without that resource.
    pub fn retained() -> Self {
        Self {
            retain_watcher: true,
            ..Self::default()
        }
    }

    /// Attach the CLI call to an editor's main loop when it serves this root.
    pub fn set_editor(&mut self, editor: Option<Arc<vlie_lsp::session::SessionEndpoint>>) {
        if editor.is_some() {
            self.loaded = None;
            self.settings = None;
            self.watcher = None;
            self.archive_stamps.clear();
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
            let result = loop {
                match editor::snapshot_result(self.cancellation.as_ref(), || {
                    self.query_editor(editor, root, operation, file, offset)
                }) {
                    Err(QueryError::Editor(error)) if error.can_retry() => {}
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
            self.prepare(root, None, None, None, &mut |warning| {
                tracing::warn!("{warning}");
            })?;
        let count = query_count(&loaded.db, &loaded.vfs, operation, file, offset)?;
        Ok(QueryResult {
            count,
            warm,
            text_sources,
        })
    }

    pub(crate) fn prepare(
        &mut self,
        root: &Path,
        config: Option<&Path>,
        jobs: Option<usize>,
        min_severity: Option<Severity>,
        on_warning: &mut dyn FnMut(&str),
    ) -> Result<Prepared<'_>, vlie_project::ConfigError> {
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
            // The scanner verifies every known file. Watcher events that
            // arrived meanwhile also request a read of their known paths;
            // validation checks the current disk state, even for an old
            // deletion event. Discovery handles newly created paths.
            let snapshot = loaded.vfs.snapshot_for_scanner();
            let mut events = vlie_vfs::scan_known_files(&snapshot);
            if let Some((_, receiver)) = &self.watcher {
                for _ in 0..vlie_vfs::DISK_EVENT_CHANNEL_CAPACITY {
                    let Ok(mut event) = receiver.try_recv_event() else {
                        break;
                    };
                    if let Some(file) = loaded.vfs.lookup(&event.path) {
                        event.path = loaded.vfs.file_path(file).to_path_buf();
                        event.kind = ChangeKind::Modified;
                        events.push(event);
                    }
                }
            }
            let (changes, snapshot) = if events.is_empty() {
                (vlie_workspace::ChangeSummary::default(), snapshot)
            } else {
                let validated = loaded
                    .vfs
                    .validate_disk_events(&events, |_| FileDurability::Medium);
                let changes = vlie_workspace::apply_disk_changes(
                    &mut loaded.db,
                    &loaded.vfs,
                    validated.changes,
                );
                (changes, loaded.vfs.snapshot_for_scanner())
            };
            if changes.needs_reconcile() || loaded.layout.discovery_changed(&snapshot) {
                let discovery = vlie_workspace::Discovery::from_snapshot(&settings.root, &snapshot);
                vlie_workspace::reconcile_membership(
                    &mut loaded.db,
                    &mut loaded.vfs,
                    &discovery,
                    &changes.arrived,
                );
                loaded.layout = discovery
                    .layout()
                    .expect("single-root discovery carries its layout")
                    .clone();
                loaded.files_indexed = loaded
                    .db
                    .workspace()
                    .map(|workspace| workspace.files(&loaded.db).to_vec())
                    .unwrap_or_default();
            }
            // Reload the validated extension sources and configuration. The
            // workspace only updates Salsa inputs whose values changed.
            loaded.warnings.retain(|warning| {
                !warning.starts_with("extension ")
                    && !warning.starts_with("Workspace extensions skipped until trusted:")
                    && warning != vlie_project::config::WORKSPACE_DAEMON_WARNING
            });
            let config = match config {
                Some(path) => vlie_project::load(path)?,
                None => vlie_project::load_from(root)?,
            };
            if config.daemon_ignored {
                loaded
                    .warnings
                    .push(vlie_project::config::WORKSPACE_DAEMON_WARNING.into());
            }
            let (resolved, source) = vlie_analysis::resolve_jobs(jobs, config.analysis.jobs);
            let budget = vlie_common::MemoBudget::Pool {
                threads: resolved.threads(),
                scale: config
                    .analysis
                    .memo_scale
                    .unwrap_or(vlie_common::config_defaults::MEMO_SCALE),
            };
            if loaded.jobs.threads() != resolved.threads() {
                crate::size_memos(
                    &mut loaded.db,
                    vlie_common::MemoBudget::Restore {
                        threads: resolved.threads(),
                        scale: config
                            .analysis
                            .memo_scale
                            .unwrap_or(vlie_common::config_defaults::MEMO_SCALE),
                    },
                    loaded.diet_trees,
                );
            }
            loaded.jobs = resolved;
            loaded.jobs_source = source;
            loaded.memo_budget = budget;
            // A rebuild between analysis waves replaces this input's handle.
            loaded.config = loaded
                .db
                .diagnostics_config()
                .expect("load and rebuild install diagnostics configuration");
            if loaded.config.min_severity(&loaded.db) != min_severity {
                loaded
                    .config
                    .set_min_severity(&mut loaded.db)
                    .to(min_severity);
            }
            for warning in &loaded.warnings {
                on_warning(warning);
            }
            let report = vlie_workspace::apply_extensions(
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
        let hashes = vlie_workspace::ArchiveStamp::before_load(&settings.root);
        let (loaded, timings) = load(root, config, jobs, min_severity, on_warning)?;
        if self.retain_watcher {
            let (sender, receiver) = vlie_vfs::disk_channel(vlie_vfs::DISK_EVENT_CHANNEL_CAPACITY);
            let reader = loaded.vfs.disk_reader();
            self.watcher = NativeWatcher::forwarding(sender, move |path| reader.concerns(path)).ok().map(|mut watcher| {
                for root in &loaded.source_roots {
                    if let Err(error) = watcher.watch(root) {
                        tracing::debug!(path = %root.display(), %error, "cannot watch workspace source root");
                    }
                }
                (watcher, receiver)
            });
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
            vlie_service::workspace_symbols(db, "", &vlie_service::SearchScope::Workspace).len()
        }
        vlie::cli::QueryOperation::References => {
            let (source, offset) = position()?;
            let symbol = vlie_service::symbol_at(db, source, offset).ok_or(QueryError::NoSymbol)?;
            vlie_service::find_references(db, &symbol, true).len()
        }
        vlie::cli::QueryOperation::Rename => {
            let (source, offset) = position()?;
            // Keep getter/setter prefixes and the original naming style.
            let (_, name) =
                vlie_service::prepare_rename(db, source, offset).map_err(QueryError::Rename)?;
            let replacement = format!("{name}VlieBenchmark");
            let transaction = vlie_service::rename(db, source, offset, &replacement)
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

    /// Indexed file count without walking memo tables.
    pub fn file_count(&self) -> usize {
        self.loaded
            .as_ref()
            .map_or(0, |loaded| loaded.files_indexed.len())
    }

    /// Lower bound of retained memo bytes.
    pub fn memo_bytes(&mut self) -> usize {
        self.loaded
            .as_mut()
            .map_or(0, |loaded| vlie_salsa::memo_usage(&mut loaded.db).bytes)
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
            let (vlie_common::MemoBudget::Pool { threads, scale }
            | vlie_common::MemoBudget::Restore { threads, scale }) = loaded.memo_budget
            else {
                return;
            };
            vlie_lsp::idle::flush_memos(
                &mut loaded.db,
                vlie_common::MemoBudget::Restore { threads, scale },
                loaded.diet_trees,
            );
        }
    }

    /// Drop the database and the watcher. The session keeps its root and the
    /// identities of its project model and configuration, and the next call
    /// loads it again from disk, the workspace store and the stub cache.
    pub fn hibernate(&mut self) {
        self.loaded = None;
        self.watcher = None;
        self.archive_stamps = Vec::new();
    }

    /// Evict old query memos from the retained database.
    pub fn compact(&mut self) {
        if let Some(loaded) = &mut self.loaded {
            loaded.db.gc_sweep();
        }
    }
}

#[cfg(test)]
mod tests;
