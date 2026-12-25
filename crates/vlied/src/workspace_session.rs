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

    /// Evict old query memos from the retained database.
    pub fn compact(&mut self) {
        if let Some(loaded) = &mut self.loaded {
            loaded.db.gc_sweep();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use salsa::Database as _;

    #[test]
    fn cancellation_is_local_and_late_interrupts_do_not_cancel_the_next_call() {
        let first = vlie_salsa::VlieDatabase::new();
        let second = vlie_salsa::VlieDatabase::new();
        let call = CallCancellation::default();
        call.attach(&first);
        call.cancel();
        assert!(first.cancellation_token().is_cancelled());
        assert!(!second.cancellation_token().is_cancelled());
        assert!(call.finish());
        let completed = CallCancellation::default();
        completed.attach(&second);
        assert!(!completed.finish());
        completed.cancel();
        assert!(!second.cancellation_token().is_cancelled());
    }

    #[test]
    fn rename_preview_preserves_a_java_getter_read_as_a_kotlin_property() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let java = root.join("J.java");
        let text = "package p;\npublic class J { public String getName() { return \"\"; } }";
        std::fs::write(&java, text).unwrap();
        std::fs::write(
            root.join("F.kt"),
            "package q\nimport p.J\nfun f(j: J): String = j.name",
        )
        .unwrap();
        let offset = u32::try_from(text.find("getName").unwrap()).unwrap();
        let mut session = WorkspaceSession::default();
        for expected_warm in [false, true] {
            let QueryResult { count, warm } = session
                .query(
                    root,
                    vlie::cli::QueryOperation::Rename,
                    Some(&java),
                    Some(offset),
                )
                .unwrap();
            assert_eq!(count, 2);
            assert_eq!(warm, expected_warm);
            assert_eq!(std::fs::read_to_string(&java).unwrap(), text);
        }
    }

    #[test]
    fn processor_and_captured_class_arrivals_and_edits_invalidate_bootstrap() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let source = root.join("src");
        let processor = root.join("processors");
        let generated = root.join("output/Generated.class");
        std::fs::create_dir(&source).unwrap();
        std::fs::create_dir(root.join(".vlie")).unwrap();
        std::fs::write(source.join("A.java"), "class A {}").unwrap();
        let model = serde_json::json!({"version": 2, "modules": [{
            "id": ":app", "path": ".", "source_roots": [{"path": source, "kind": "source", "language": "java"}],
            "compiler": {"java_compiler_args": ["-processorpath", processor]}
        }]});
        std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
        let captured = serde_json::json!({"version": 1, "compilations": [{
            "module": ":app", "generated": [{"name": "Generated", "file": generated}]
        }]});
        std::fs::write(root.join(".vlie/captured.json"), captured.to_string()).unwrap();

        let mut session = WorkspaceSession::default();
        let warm = |session: &mut WorkspaceSession| {
            session
                .prepare(root, None, Some(1), None, &mut |_| {})
                .unwrap()
                .warm
        };
        assert!(!warm(&mut session));
        assert!(warm(&mut session));
        std::fs::create_dir(&processor).unwrap();
        std::fs::write(processor.join("Processor.class"), b"first").unwrap();
        assert!(!warm(&mut session));
        assert!(warm(&mut session));
        std::fs::write(processor.join("Processor.class"), b"other").unwrap();
        assert!(!warm(&mut session));
        assert!(warm(&mut session));

        std::fs::create_dir(generated.parent().unwrap()).unwrap();
        std::fs::write(&generated, b"first").unwrap();
        assert!(!warm(&mut session));
        assert!(warm(&mut session));
        let mtime = generated.metadata().unwrap().modified().unwrap();
        std::fs::write(&generated, b"other").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&generated)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(mtime))
            .unwrap();
        assert!(!warm(&mut session));
        assert!(warm(&mut session));
    }

    #[cfg(unix)]
    #[test]
    fn retargeted_source_root_rebuilds_the_session() {
        let project = tempfile::tempdir().unwrap();
        let sources = tempfile::tempdir().unwrap();
        let first = sources.path().join("first");
        let second = sources.path().join("second");
        std::fs::create_dir(&first).unwrap();
        std::fs::create_dir(&second).unwrap();
        std::fs::write(first.join("A.java"), "class A {}").unwrap();
        std::fs::write(second.join("B.java"), "class B {}").unwrap();
        let root = project.path();
        let link = root.join("src");
        std::os::unix::fs::symlink(&first, &link).unwrap();
        std::fs::create_dir(root.join(".vlie")).unwrap();
        let model = serde_json::json!({"version": 2, "modules": [{
            "id": ":app", "path": ".", "source_roots": [{"path": link, "kind": "source", "language": "java"}]
        }]});
        std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
        let mut session = WorkspaceSession::default();
        let prepared = session
            .prepare(root, None, Some(1), None, &mut |_| {})
            .unwrap();
        assert!(!prepared.warm);
        assert!(prepared.loaded.vfs.lookup(&first.join("A.java")).is_some());
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&second, &link).unwrap();
        let prepared = session
            .prepare(root, None, Some(1), None, &mut |_| {})
            .unwrap();
        assert!(!prepared.warm);
        assert!(prepared.loaded.vfs.lookup(&first.join("A.java")).is_none());
        assert!(prepared.loaded.vfs.lookup(&second.join("B.java")).is_some());
    }

    #[test]
    fn omitted_copy_changes_reconcile_without_a_watcher() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let first = root.join("first");
        let second = root.join("second");
        std::fs::create_dir(&first).unwrap();
        std::fs::create_dir(&second).unwrap();
        std::fs::write(first.join("A.java"), "class A {}").unwrap();
        let copy = second.join("A.java");
        std::fs::write(&copy, "class A {}").unwrap();
        let mut session = WorkspaceSession::default();
        let prepare = |session: &mut WorkspaceSession| {
            let prepared = session
                .prepare(root, None, Some(1), None, &mut |_| {})
                .unwrap();
            (prepared.warm, prepared.loaded.files_indexed.len())
        };
        assert_eq!(prepare(&mut session), (false, 1));
        assert_eq!(prepare(&mut session), (true, 1));
        let mtime = copy.metadata().unwrap().modified().unwrap();
        std::fs::write(&copy, "class B {}").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&copy)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(mtime))
            .unwrap();
        assert_eq!(prepare(&mut session), (true, 2));
        std::fs::write(&copy, "class A {}").unwrap();
        assert_eq!(prepare(&mut session), (true, 1));
        assert_eq!(prepare(&mut session), (true, 1));
    }

    #[test]
    fn warm_workspace_detects_disk_changes_without_watcher() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let java = root.join("A.java");
        std::fs::write(&java, "class A {}\n").unwrap();
        let mut session = WorkspaceSession::retained();
        let check = |session: &mut WorkspaceSession| {
            session
                .check(
                    crate::CheckRequest {
                        project_dir: root,
                        config_path: None,
                        jobs_flag: Some(1),
                        only: None,
                        min_severity: None,
                        reporting: crate::CheckReporting {
                            measure: crate::Measure::default(),
                            format: vlie::cli::OutputFormat::Text,
                        },
                    },
                    |_| {},
                )
                .unwrap()
        };
        assert!(!check(&mut session).timings.warm);
        session.watcher = None;
        let modified = java.metadata().unwrap().modified().unwrap();
        std::fs::write(&java, "class A { \n").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&java)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(modified))
            .unwrap();
        let changed = check(&mut session);
        assert!(changed.timings.warm);
        assert!(!changed.diagnostics.is_empty());
        std::fs::remove_file(java).unwrap();
        std::fs::write(root.join("B.kt"), "fun broken( {\n").unwrap();
        let changed = check(&mut session);
        assert!(changed.timings.warm);
        assert_eq!(changed.files_indexed, 1);
        assert!(!changed.diagnostics.is_empty());
    }

    #[test]
    fn warm_workspace_reloads_changed_extension_source_and_manifest() {
        // Isolate the per-user trust list from the developer and other tests.
        const CHILD_CONFIG: &str = "VLIE_TEST_EXTENSION_RELOAD_CONFIG";
        let Some(config_home) = std::env::var_os(CHILD_CONFIG) else {
            let config = tempfile::tempdir().unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    concat!(
                        "workspace_session::tests::",
                        "warm_workspace_reloads_changed_extension_source_and_manifest"
                    ),
                    "--color",
                    "never",
                ])
                .env(CHILD_CONFIG, config.path())
                .env("XDG_CONFIG_HOME", config.path())
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
            return;
        };
        let trust_config = PathBuf::from(config_home).join("vlie");
        assert_eq!(
            vlie_common::user_config_dir().as_deref(),
            Some(trust_config.as_path())
        );
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let extension = root.join(".vlie/extensions/local");
        std::fs::create_dir_all(&extension).unwrap();
        let manifest = extension.join("vlie-extension.toml");
        let entry = extension.join("main.star");
        std::fs::write(root.join("A.java"), "class A {}").unwrap();
        let manifest_text = "[extension]\nid = \"lombok\"\nversion = \"2.0.0\"\napi = \">=1.0, <2.0\"\nkinds = [\"plugin\"]\n[plugin]\nentry = \"main.star\"\n[enable]\nalways = true\n";
        std::fs::write(&manifest, manifest_text).unwrap();
        std::fs::write(
            &entry,
            "PLUGIN = plugin(annotations = [], members = lambda cls: [])\n",
        )
        .unwrap();
        let mut session = WorkspaceSession::retained();
        let check = |session: &mut WorkspaceSession| {
            session
                .check(
                    crate::CheckRequest {
                        project_dir: root,
                        config_path: None,
                        jobs_flag: Some(1),
                        only: None,
                        min_severity: None,
                        reporting: crate::CheckReporting {
                            measure: crate::Measure::default(),
                            format: vlie::cli::OutputFormat::Text,
                        },
                    },
                    |_| {},
                )
                .unwrap()
        };
        let extension_hash = |session: &WorkspaceSession| {
            session
                .loaded
                .as_ref()
                .unwrap()
                .db
                .active_extensions()
                .extensions
                .iter()
                .find(|extension| extension.id == "lombok")
                .map(|extension| extension.content_hash)
        };
        vlie_project::trust_workspace_in(root, Some(&trust_config)).unwrap();
        let initial = check(&mut session);
        assert!(!initial.timings.warm);
        assert!(initial.skipped_extensions.is_empty());
        assert!(
            initial
                .warnings
                .iter()
                .all(|warning| !warning.contains("wasn't loaded")),
            "{:?}",
            initial.warnings
        );
        let initial_hash = extension_hash(&session).unwrap();
        std::fs::write(&entry, "not_a_defined_function()\n").unwrap();
        let failed = check(&mut session);
        assert!(failed.timings.warm);
        assert!(
            failed
                .warnings
                .iter()
                .any(|warning| warning.contains("wasn't loaded"))
        );
        assert!(extension_hash(&session).is_none());
        std::fs::write(
            &entry,
            "PLUGIN = plugin(annotations = [], members = lambda cls: [])\n",
        )
        .unwrap();
        std::fs::write(&manifest, manifest_text.replace("2.0.0", "2.1.0")).unwrap();
        let repaired = check(&mut session);
        assert!(repaired.timings.warm);
        assert!(
            repaired
                .warnings
                .iter()
                .all(|warning| !warning.contains("wasn't loaded"))
        );
        let repaired_hash = extension_hash(&session).unwrap();
        assert_ne!(repaired_hash, initial_hash);
        std::fs::write(root.join(".vlie/extensions.lock"), "changed lock").unwrap();
        assert!(!check(&mut session).timings.warm);
        assert!(check(&mut session).timings.warm);
        assert_eq!(extension_hash(&session), Some(repaired_hash));
        assert!(vlie_project::revoke_workspace_in(root, Some(&trust_config)).unwrap());
        let revoked = check(&mut session);
        assert!(!revoked.timings.warm);
        assert_eq!(revoked.skipped_extensions, vec![extension]);
        assert_ne!(extension_hash(&session), Some(repaired_hash));
    }
}
