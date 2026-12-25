// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The analysis retained between commands for one canonical workspace.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use salsa::Setter as _;
pub use vlie_salsa::CallCancellation;

use vlie_common::Severity;
use vlie_salsa::Db as _;
use vlie_vfs::{ChangeKind, DiskReceiver, FileDurability, NativeWatcher, Vfs};

use crate::{LoadTimings, Loaded, load};

/// The state a workspace retains across CLI checks. A standalone check uses
/// the same state for one call.
#[derive(Default)]
pub struct WorkspaceSession {
    loaded: Option<Loaded>,
    settings: Option<Settings>,
    watcher: Option<(NativeWatcher, DiskReceiver)>,
    retain_watcher: bool,
    archive_stamps: Vec<ArchiveStamp>,
    pub(crate) cancellation: Option<Arc<CallCancellation>>,
    pub(crate) probe: Option<vlie::cli::SessionProbe>,
}

#[derive(PartialEq, Eq)]
struct ArchiveStamp {
    path: PathBuf,
    hash: Option<[u8; 16]>,
}

impl ArchiveStamp {
    fn hash(path: &Path) -> Option<[u8; 16]> {
        vlie_project::compute_jar_hash(path).ok()
    }

    /// Keep the content identities used to construct the database inputs.
    /// Missing entries are inputs too, including a processor or generated
    /// class that arrives without a new project model.
    fn before_load(root: &Path) -> rustc_hash::FxHashMap<PathBuf, Option<[u8; 16]>> {
        let mut paths = rustc_hash::FxHashSet::default();
        if let Ok(Some(model)) = vlie_project::load_project_config(root) {
            paths.extend(
                model
                    .jar_pool
                    .iter()
                    .chain(model.modules.iter().flat_map(|module| &module.dependencies))
                    .map(|dep| PathBuf::from(&dep.path)),
            );
            paths.extend(
                model
                    .modules
                    .iter()
                    .flat_map(|module| module.effective_compilations())
                    .flat_map(|compilation| compilation.other_outputs.into_iter())
                    .filter(|output| !output.analyzed_from_source())
                    .map(|output| PathBuf::from(output.path)),
            );
        }
        let mut hashes: rustc_hash::FxHashMap<_, _> = paths
            .into_iter()
            .map(|path| {
                let hash = Self::hash(&path);
                (path, hash)
            })
            .collect();
        if let Some(captured) = vlie_project::sync::capture::load_captured(root) {
            for class in captured
                .compilations
                .iter()
                .flat_map(|compilation| &compilation.generated)
            {
                let file = PathBuf::from(&class.file);
                let class_path = format!("{}.class", class.name.replace('.', "/"));
                if class
                    .name
                    .split('.')
                    .try_fold(file.as_path(), |path, _| path.parent())
                    .is_some_and(|root| root.join(class_path) == file)
                {
                    // The generated-class input supplies the actual hash
                    // when bootstrap reads the class successfully.
                    hashes.entry(file).or_insert(None);
                }
            }
        }
        hashes
    }

    fn of(
        loaded: &Loaded,
        mut hashes: rustc_hash::FxHashMap<PathBuf, Option<[u8; 16]>>,
    ) -> Vec<Self> {
        let db = &loaded.db;
        for path in &loaded.missing_archives {
            hashes.insert(path.clone(), None);
        }
        if let Some(classpath) = db.classpath() {
            for jar in classpath.jars(db).iter() {
                hashes.insert(jar.path.clone(), Some(jar.hash));
            }
        }
        if let Some(options) = db.compiler_options() {
            for path in options
                .by_module(db)
                .values()
                .chain(options.by_compilation(db).values())
                .chain(std::iter::once(options.default(db)))
                .flat_map(|javac| javac.processor_path.iter().flatten())
            {
                hashes.entry(path.clone()).or_insert(None);
            }
            for jar in options.processor_archives(db).iter() {
                hashes.insert(jar.path.clone(), Some(jar.hash));
            }
        }
        if let Some(captured) = db.external_diagnostics() {
            for class in captured.generated_classes(db).iter() {
                hashes.insert(
                    class.root.path.join(class.class_path.as_str()),
                    Some(class.root.hash),
                );
            }
        }
        hashes
            .into_iter()
            .map(|(path, hash)| Self { path, hash })
            .collect()
    }
}

/// Inputs whose change requires a new bootstrap (source root placement,
/// classpath, trust or command configuration).
#[derive(PartialEq, Eq)]
struct Settings {
    root: PathBuf,
    root_created: Option<std::time::SystemTime>,
    model: Result<vlie_common::ContentHash, std::io::ErrorKind>,
    conventions: Option<vlie_project::ConventionModel>,
    config: Option<ConfigInput>,
    captured: Result<vlie_common::ContentHash, std::io::ErrorKind>,
    extension_lock: Result<vlie_common::ContentHash, std::io::ErrorKind>,
    trusted: bool,
}

#[derive(PartialEq, Eq)]
struct ConfigInput {
    path: PathBuf,
    contents: Result<vlie_common::ContentHash, std::io::ErrorKind>,
}

impl Settings {
    fn read(root: &Path, config: Option<&Path>) -> Self {
        let config = config
            .map(Path::to_path_buf)
            .or_else(|| vlie_project::config::find_config_file(root));
        let root = Vfs::canonical_path(root);
        let read = |path: &Path| {
            std::fs::read(path)
                .map(|bytes| vlie_common::ContentHash::of_bytes(&bytes))
                .map_err(|error| error.kind())
        };
        let model = read(&root.join(".vlie/project.json"));
        let conventions = if model.is_err() {
            vlie_project::detect_project(&root)
        } else {
            None
        };
        Self {
            root_created: root.metadata().and_then(|metadata| metadata.created()).ok(),
            model,
            conventions,
            captured: read(&root.join(".vlie/captured.json")),
            extension_lock: read(&root.join(".vlie/extensions.lock")),
            trusted: vlie_project::is_workspace_trusted(&root),
            config: config.map(|path| {
                let contents = read(&path);
                ConfigInput {
                    path: Vfs::canonical_path(&path),
                    contents,
                }
            }),
            root,
        }
    }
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
        let Prepared { loaded, warm, .. } = self.prepare(root, None, None, None, &mut |_| {})?;
        let db = &loaded.db;
        let position = || {
            let file = file.ok_or(QueryError::MissingFile)?;
            let id = loaded.vfs.lookup(file).ok_or(QueryError::NotIndexed)?;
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
                let symbol =
                    vlie_service::symbol_at(db, source, offset).ok_or(QueryError::NoSymbol)?;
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
        Ok(QueryResult { count, warm })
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
        let settings = Settings::read(root, config);
        if self.settings.as_ref() == Some(&settings)
            && self
                .loaded
                .as_ref()
                .is_some_and(|loaded| loaded.layout.roots_match())
            && self
                .archive_stamps
                .iter()
                .all(|archive| archive.hash == ArchiveStamp::hash(&archive.path))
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
            });
            let config = match config {
                Some(path) => vlie_project::load(path)?,
                None => vlie_project::load_from(root)?,
            };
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
        let hashes = ArchiveStamp::before_load(&settings.root);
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
        self.archive_stamps = ArchiveStamp::of(&loaded, hashes);
        self.settings = Some(settings);
        Ok(Prepared {
            loaded: self.loaded.insert(loaded),
            timings,
            warm: false,
        })
    }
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
