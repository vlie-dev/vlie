// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Workspace bootstrap, store hydration, classpath prefetch, and shared query warm-up.

pub(crate) mod config;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_common::{FileId, Severity};
use vlie_def::persist::CheckoutStore;
use vlie_salsa::{DiagnosticsConfig, VlieDatabase};
use vlie_vfs::Vfs;

pub(crate) use self::config::{
    BaselineLoad, CheckConfiguration, LoadConfigError, load_diagnostics_config,
    load_effective_baseline, record_classpath_warnings, record_extension_report,
    record_model_warning,
};
use crate::{CallCancellation, CheckError, SharingContext, SourceStats, Waves};

/// The declaration indexes persisted to and loaded from the workspace store.
pub(crate) fn declaration_indexes() -> [&'static dyn vlie_def::persist::StoredIndex; 2] {
    [
        vlie_def::persist::erased::<vlie_def::persist::ItemTreeIndex>(),
        vlie_def::persist::erased::<vlie_def::persist::TypeIndexPersist>(),
    ]
}

/// The source files `ids` name.
pub(crate) fn sources(db: &VlieDatabase, ids: &[FileId]) -> Vec<vlie_salsa::SourceFile> {
    ids.iter().filter_map(|&id| db.lookup_file(id)).collect()
}

#[cfg(test)]
thread_local! {
    static TEST_WORKSPACE_CACHE: tempfile::TempDir = tempfile::tempdir().expect("workspace test cache");
}

/// The workspace's persistent store, unless `VLIE_STORE=0` turns it off for
/// a measurement of the cold path.
pub fn open_store(project_root: &Path, model_fingerprint: u64) -> Option<Arc<CheckoutStore>> {
    if std::env::var("VLIE_STORE").as_deref() == Ok("0") {
        return None;
    }
    #[cfg(test)]
    let cache = TEST_WORKSPACE_CACHE.with(|cache| cache.path().to_path_buf());
    #[cfg(not(test))]
    let cache = vlie_common::user_cache_dir();
    vlie_def::persist::open_workspace_store_for_model_in(
        project_root,
        &cache,
        model_fingerprint,
        &vlie_service::workspace_indexes(),
    )
}

/// Background item-tree persistence handle that joins cleanly on drop so the
/// sibling workspace store finishes writing before daemon exit or reload.
#[derive(Default)]
pub(crate) struct PendingPersist(Option<std::thread::JoinHandle<()>>);

impl PendingPersist {
    pub(crate) fn join(&mut self) {
        if let Some(handle) = self.0.take()
            && handle.join().is_err()
        {
            tracing::warn!("background item-tree persistence thread panicked");
        }
    }

    pub(crate) fn set(&mut self, handle: Option<std::thread::JoinHandle<()>>) {
        self.join();
        self.0 = handle;
    }
}

impl Drop for PendingPersist {
    fn drop(&mut self) {
        self.join();
    }
}

/// A project bootstrapped and configured, with its shared queries warm.
pub(crate) struct Loaded {
    pub(crate) db: VlieDatabase,
    pub(crate) vfs: Vfs,
    pub(crate) project_root: PathBuf,
    pub(crate) model_fingerprint: u64,
    pub(crate) source_roots: Vec<PathBuf>,
    pub(crate) layout: vlie_workspace::SourceLayout,
    pub(crate) working_set: vlie_workspace::WorkingSet,
    pub(crate) missing_archives: Vec<PathBuf>,
    pub(crate) files_indexed: Vec<FileId>,
    /// Root-relative generated-source directories retained for sibling-base
    /// refreshes after post-bootstrap disk updates.
    pub(crate) generated_roots_rel: Vec<PathBuf>,
    /// True until the initial post-attach item-tree persistence has run.
    pub(crate) delta_attached: bool,
    pub(crate) config: DiagnosticsConfig,
    pub(crate) jobs: vlie_analysis::Jobs,
    pub(crate) jobs_source: vlie_analysis::JobsSource,
    /// The workspace store the item trees came from, and go back to.
    pub(crate) store: Option<Arc<CheckoutStore>>,
    /// Background item-tree persistence spawned after a large delta attach so
    /// the first answer does not wait on LMDB writes while still warming the
    /// sibling's store before daemon exit or the next check.
    pub(crate) pending_persist: PendingPersist,
    /// Toolchain and extension warnings collected during project load.
    pub(crate) warnings: Vec<String>,
    pub(crate) skipped_extensions: Vec<PathBuf>,
    /// The budgets of a script run.
    pub(crate) starlark: vlie_project::StarlarkSection,
    /// The memo caps the pool runs with, which a rebuilt database takes too.
    pub(crate) memo_budget: vlie_common::MemoBudget,
    /// The user's diet-tree cap (REQ-9897).
    pub(crate) diet_trees: Option<usize>,
    /// Cached `(jar_count, jar_bytes)` from classpath bootstrap, avoiding
    /// repeated `std::fs::metadata` syscalls per JAR on warm checks.
    pub(crate) jar_stats: (usize, u64),
    /// The classpath prefetch, still running. Whoever holds it decides whether
    /// to wait for it; dropping it cancels what it has not claimed yet.
    pub(crate) prefetch: Option<vlie_stubs::Prefetch>,
}

/// How much more weight a byte of classpath archive carries than a byte of
/// analyzed source when deciding whether to wait for the classpath prefetch.
///
/// Decoding costs roughly this many times more per byte than analysis, so
/// analysis hides the decode of an archive only when the source it analyzes is
/// at least `1 / PREFETCH_ARCHIVE_WEIGHT` of the archive bytes. The two scale
/// with the worker count alike, so it cancels out of the comparison.
pub(crate) const PREFETCH_ARCHIVE_WEIGHT: u64 = 8;

/// What the check waits for before it starts analyzing.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum PrefetchPolicy {
    /// Wait for the classpath prefetch: the decode is a small share of the
    /// run and waiting attributes it to the classpath rather than analysis.
    Join,
    /// Let the prefetch run beside analysis, which asks for the archives it
    /// needs.
    Background,
}

impl PrefetchPolicy {
    /// Join only when the analyzed source plainly dominates the classpath.
    ///
    /// Archive count says nothing about decode cost (it spans 380x per jar),
    /// so this compares bytes: `analyzed_bytes` of source against
    /// `classpath_bytes` of archives, weighted by [`PREFETCH_ARCHIVE_WEIGHT`].
    /// A single-file check never joins, and neither does a check with no
    /// classpath bytes, which has nothing to wait for.
    pub(crate) fn decide(single_file: bool, analyzed_bytes: u64, classpath_bytes: u64) -> Self {
        let covers = analyzed_bytes.saturating_mul(PREFETCH_ARCHIVE_WEIGHT) >= classpath_bytes;
        if single_file || classpath_bytes == 0 || !covers {
            Self::Background
        } else {
            Self::Join
        }
    }
}

/// Run `analyze` once `prefetch` is joined, or beside it, as `policy` says,
/// and return how long the join waited, if there was one.
///
/// Dropping a [`vlie_stubs::Prefetch`] cancels its queue, so an unjoined one
/// is held until `analyze` returns and only then dropped.
pub(crate) fn analyze_beside_prefetch<T>(
    prefetch: Option<vlie_stubs::Prefetch>,
    policy: PrefetchPolicy,
    analyze: impl FnOnce() -> T,
) -> (T, Option<std::time::Duration>) {
    match prefetch {
        Some(prefetch) if policy == PrefetchPolicy::Join => {
            let waiting = std::time::Instant::now();
            prefetch.join();
            let waited = waiting.elapsed();
            (analyze(), Some(waited))
        }
        running => {
            let out = analyze();
            drop(running);
            (out, None)
        }
    }
}

/// Size every LRU-bounded query for `budget`, with the user's diet-tree cap
/// `diet_trees` over the pool-derived one, because it is the user's memory
/// bound for closed files (REQ-9897).
pub(crate) fn size_memos(
    db: &mut VlieDatabase,
    budget: vlie_common::MemoBudget,
    diet_trees: Option<usize>,
) {
    vlie_analysis::set_memo_capacity(db, budget);
    if let Some(trees) = diet_trees {
        vlie_parser::queries::set_diet_capacity(db, trees);
    }
}

/// How long each step of [`load`] took.
#[derive(Default)]
pub(crate) struct LoadTimings {
    pub(crate) workspace_bootstrap: std::time::Duration,
    pub(crate) classpath_bootstrap: std::time::Duration,
    pub(crate) shared_warmup: std::time::Duration,
}

/// Sharing metadata produced by [`load_with_sharing`] when a daemon interner
/// is active.
pub(crate) struct LoadedSharing {
    pub(crate) repo_group: vlie_workspace::RepoGroupId,
    pub(crate) sibling_base: Arc<vlie_workspace::SiblingBase>,
    pub(crate) retention: vlie_workspace::SessionRetention,
    pub(crate) delta_files: Option<usize>,
}

/// Options controlling `.vlie.toml`, worker count, severity floor, and
/// baseline loading for a workspace load.
#[derive(Clone, Default)]
pub(crate) struct LoadOptions<'a> {
    pub(crate) config_path: Option<&'a Path>,
    pub(crate) jobs_flag: Option<usize>,
    pub(crate) min_severity: Option<Severity>,
    pub(crate) baseline_load: BaselineLoad,
}

/// Which source files a load reads.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Sources {
    /// Every source file of the project.
    Project,
    /// None: only the classpath and configuration are loaded.
    Unread,
}

/// Bootstrap a workspace and classpath at `project_dir`, load its
/// configuration (ignoring `[lint].baseline`), and warm the workspace-wide
/// queries, so analysis can start.
pub(crate) fn load(
    project_dir: &Path,
    config_path: Option<&Path>,
    jobs_flag: Option<usize>,
    min_severity: Option<Severity>,
    on_warning: &mut dyn FnMut(&str),
) -> Result<(Loaded, LoadTimings), vlie_project::ConfigError> {
    load_with_baseline(
        project_dir,
        config_path,
        jobs_flag,
        min_severity,
        BaselineLoad::Ignore,
        on_warning,
    )
    .map_err(|error| match error {
        LoadConfigError::Config(error) => error,
        LoadConfigError::Baseline(error) => {
            unreachable!("BaselineLoad::Ignore never loads a baseline: {error}")
        }
    })
}

/// [`load`], also loading or overriding `[lint].baseline` according to
/// `baseline_load`.
pub(crate) fn load_with_baseline(
    project_dir: &Path,
    config_path: Option<&Path>,
    jobs_flag: Option<usize>,
    min_severity: Option<Severity>,
    baseline_load: BaselineLoad,
    on_warning: &mut dyn FnMut(&str),
) -> Result<(Loaded, LoadTimings), LoadConfigError> {
    let (loaded, timings, _) = load_with_sharing_and_cancellation(
        project_dir,
        LoadOptions {
            config_path,
            jobs_flag,
            min_severity,
            baseline_load,
        },
        Sources::Project,
        None,
        None,
        on_warning,
    )?;
    Ok((loaded, timings))
}

/// [`load`], optionally sharing unchanged texts, item trees, and word filters
/// with sibling worktrees in the same `(TenantId, RepoGroupId)`.
pub(crate) fn load_with_sharing(
    project_dir: &Path,
    options: LoadOptions<'_>,
    sources_read: Sources,
    sharing: Option<&SharingContext>,
    on_warning: &mut dyn FnMut(&str),
) -> Result<(Loaded, LoadTimings, Option<LoadedSharing>), LoadConfigError> {
    load_with_sharing_and_cancellation(
        project_dir,
        options,
        sources_read,
        sharing,
        None,
        on_warning,
    )
}

fn load_with_sharing_and_cancellation(
    project_dir: &Path,
    options: LoadOptions<'_>,
    sources_read: Sources,
    sharing: Option<&SharingContext>,
    cancellation: Option<Arc<CallCancellation>>,
    on_warning: &mut dyn FnMut(&str),
) -> Result<(Loaded, LoadTimings, Option<LoadedSharing>), LoadConfigError> {
    let LoadOptions {
        config_path,
        jobs_flag,
        min_severity,
        baseline_load,
    } = options;
    let mut db = VlieDatabase::new();
    if let Some(call) = cancellation {
        db.set_call(Some(call));
    }
    let mut vfs = Vfs::new();
    // Canonicalized to match how the VFS stores each indexed file's path
    // (`bootstrap_workspace`), so relativizing against it (REQ-3217) strips
    // the whole prefix rather than leaving a `../` trail from a relative
    // `project_dir` that disagrees with the canonical form.
    let project_root = Vfs::canonical_path(project_dir);

    let started = std::time::Instant::now();
    // A load that reads no source has none to share with or take from a sibling.
    let sharing = sharing.filter(|_| sources_read == Sources::Project);
    let (report, loaded_sharing, uncached_files) = if let Some(sharing) = sharing {
        let repo_group = vlie_workspace::repo_group_id(&project_root);
        let partition = vlie_workspace::InternerPartition::new(sharing.tenant, repo_group);
        let attached = match (sharing.find_sibling)(partition, &project_root) {
            Some(base) => vlie_workspace::attach_sibling_workspace(
                &mut db,
                &mut vfs,
                &base,
                &project_root,
                &sharing.interner,
                partition,
            ),
            None => vlie_workspace::bootstrap_workspace_interned(
                &mut db,
                &mut vfs,
                &project_root,
                &sharing.interner,
                partition,
            ),
        };
        let state = LoadedSharing {
            repo_group,
            sibling_base: attached.sibling_base,
            retention: attached.retention,
            delta_files: attached.delta_files,
        };
        (
            attached.bootstrap,
            Some(state),
            Some(attached.uncached_files),
        )
    } else {
        let bootstrap = match sources_read {
            Sources::Project => vlie_workspace::bootstrap_workspace,
            Sources::Unread => vlie_workspace::bootstrap_without_sources,
        };
        (bootstrap(&mut db, &mut vfs, &project_root), None, None)
    };
    let delta_attached = loaded_sharing
        .as_ref()
        .is_some_and(|state| state.delta_files.is_some());
    let generated_roots_rel = loaded_sharing
        .as_ref()
        .map(|state| state.sibling_base.generated_roots_rel().to_vec())
        .unwrap_or_default();
    let mut warnings = Vec::new();
    record_model_warning(&report, &mut warnings, on_warning);
    // A warm store gives each unchanged file its item tree without a parse
    // (REQ-9895); the results are the same either way (REQ-8304). When a
    // sibling already supplied in-memory item trees via the interner, probe
    // only files whose shared entry lacks a cached item tree.
    let store = match sources_read {
        Sources::Project => open_store(&project_root, report.model_fingerprint),
        Sources::Unread => None,
    };
    if let Some(store) = &store {
        let indexed = sources(&db, &report.files_indexed);
        let indexes = declaration_indexes();
        // Before the probe, so no sibling reclaims what this run is about to
        // read, and a cancelled run has recorded its files too.
        store.hold_files(&db, &indexed);
        let uncached = match &uncached_files {
            Some(ids) => sources(&db, ids),
            None => indexed,
        };
        if !uncached.is_empty() {
            vlie_def::persist::load(&mut db, store, &uncached, &indexes);
        }
    }
    let workspace_bootstrap = started.elapsed();
    let (loaded, timings) = finish_load(
        db,
        vfs,
        LoadContext {
            project_dir,
            project_root,
            config_path,
            jobs_flag,
            min_severity,
            baseline_load,
        },
        LoadBootstrap {
            report,
            warnings,
            workspace_bootstrap,
            store,
            generated_roots_rel,
            delta_attached,
            uncached_files,
        },
        on_warning,
    )?;
    Ok((loaded, timings, loaded_sharing))
}

/// Request-level configuration for [`finish_load`].
struct LoadContext<'a> {
    project_dir: &'a Path,
    project_root: PathBuf,
    config_path: Option<&'a Path>,
    jobs_flag: Option<usize>,
    min_severity: Option<Severity>,
    baseline_load: BaselineLoad,
}

/// Inputs produced by workspace bootstrap before shared classpath, config, and
/// warm-up initialization in [`finish_load`].
struct LoadBootstrap {
    report: vlie_workspace::BootstrapReport,
    warnings: Vec<String>,
    workspace_bootstrap: std::time::Duration,
    store: Option<Arc<CheckoutStore>>,
    generated_roots_rel: Vec<PathBuf>,
    delta_attached: bool,
    uncached_files: Option<Vec<FileId>>,
}

/// Shared post-bootstrap initialization for [`load_with_sharing`] and
/// [`load_ref_overlay`]: classpath wiring, `.vlie.toml` configuration, memo
/// sizing, archive prefetch, and shared query warm-up.
fn finish_load(
    mut db: VlieDatabase,
    vfs: Vfs,
    context: LoadContext<'_>,
    bootstrap: LoadBootstrap,
    on_warning: &mut dyn FnMut(&str),
) -> Result<(Loaded, LoadTimings), LoadConfigError> {
    let LoadContext {
        project_dir,
        project_root,
        config_path,
        jobs_flag,
        min_severity,
        baseline_load,
    } = context;
    let LoadBootstrap {
        report,
        mut warnings,
        workspace_bootstrap,
        store,
        generated_roots_rel,
        delta_attached,
        uncached_files,
    } = bootstrap;

    let started = std::time::Instant::now();
    let scanned = vlie_workspace::bootstrap_classpath(&mut db, &project_root);
    let classpath_bootstrap = started.elapsed();
    let jar_stats = classpath_jar_stats(&db);
    record_classpath_warnings(&scanned, &mut warnings, on_warning);
    let missing_archives = scanned
        .iter()
        .filter_map(|warning| match warning {
            vlie_workspace::ClasspathWarning::UnresolvedArchive(
                vlie_project::UnresolvedArchive::NotFound { path }
                | vlie_project::UnresolvedArchive::Unreadable { path, .. },
            ) => Some(path.clone()),
            _ => None,
        })
        .collect();

    let CheckConfiguration {
        diagnostics: config,
        analysis: analysis_settings,
        starlark,
        skipped_extensions,
    } = load_diagnostics_config(
        &mut db,
        project_dir,
        config_path,
        min_severity,
        baseline_load,
        &mut warnings,
        on_warning,
    )?;
    let (jobs, jobs_source) = vlie_analysis::resolve_jobs(jobs_flag, analysis_settings.jobs);
    let (threads, scale) = (
        jobs.threads(),
        analysis_settings
            .memo_scale
            .unwrap_or(vlie_common::config_defaults::MEMO_SCALE),
    );
    let memo_budget = vlie_common::MemoBudget::Pool { threads, scale };
    size_memos(&mut db, memo_budget, analysis_settings.diet_trees);

    let prefetch = db.classpath().map(|classpath| {
        let archives = classpath.jars(&db).to_vec();
        vlie_stubs::prefetch_archives(archives, jobs.threads())
    });

    // Warm the workspace-wide shared queries before anything is measured or
    // scheduled.
    let started = std::time::Instant::now();
    if delta_attached {
        // Unchanged files already hold their ItemTrees in the daemon interner;
        // parse only the delta files before warming shared queries.
        if let Some(ids) = &uncached_files {
            for &id in ids {
                vlie_common::cancellation::checkpoint();
                if let Some(file) = db.lookup_file(id) {
                    vlie_def::queries::item_tree(&db, file);
                }
            }
        }
    } else {
        let (full_waves, _) = report.files_indexed.as_chunks::<{ Waves::CHECK_SIZE.get() }>();
        for wave in full_waves {
            let mut parsed_any = false;
            for &id in wave {
                vlie_common::cancellation::checkpoint();
                if let Some(file) = db.lookup_file(id) {
                    if !has_cached_item_tree(&db, file) {
                        parsed_any = true;
                    }
                    vlie_def::queries::item_tree(&db, file);
                }
            }
            if parsed_any {
                sweep_wave(&mut db);
            }
        }
    }
    warm_shared_queries(&mut db);
    if delta_attached {
        vlie_common::memory::purge();
    }
    let shared_warmup = started.elapsed();

    Ok((
        Loaded {
            db,
            vfs,
            project_root,
            model_fingerprint: report.model_fingerprint,
            source_roots: report.source_roots,
            layout: report.layout,
            working_set: report.working_set,
            missing_archives,
            files_indexed: report.files_indexed,
            generated_roots_rel,
            delta_attached,
            config,
            jobs,
            jobs_source,
            store,
            pending_persist: PendingPersist::default(),
            warnings,
            skipped_extensions,
            starlark,
            memo_budget,
            diet_trees: analysis_settings.diet_trees,
            jar_stats,
            prefetch,
        },
        LoadTimings {
            workspace_bootstrap,
            classpath_bootstrap,
            shared_warmup,
        },
    ))
}

/// Load a second, read-only workspace view for Git ref `reference`, sharing
/// unchanged working-tree texts when `working_tree` is available and never
/// opening or writing the persistent store.
pub(crate) fn load_ref_overlay(
    project_dir: &Path,
    options: LoadOptions<'_>,
    reference: &str,
    working_tree: Option<&vlie_workspace::WorkingTreeSnapshot>,
    cancellation: Option<Arc<CallCancellation>>,
    on_warning: &mut dyn FnMut(&str),
) -> Result<(Loaded, LoadTimings), CheckError> {
    let LoadOptions {
        config_path,
        jobs_flag,
        min_severity,
        baseline_load,
    } = options;
    let mut db = VlieDatabase::new();
    if let Some(call) = cancellation {
        db.set_call(Some(call));
    }
    let mut vfs = Vfs::new();
    let project_root = Vfs::canonical_path(project_dir);

    let started = std::time::Instant::now();
    let overlay = vlie_workspace::bootstrap_ref_overlay(
        &mut db,
        &mut vfs,
        &project_root,
        reference,
        working_tree,
    )?;
    let report = overlay.bootstrap;
    let mut warnings = Vec::new();
    record_model_warning(&report, &mut warnings, on_warning);
    let workspace_bootstrap = started.elapsed();

    finish_load(
        db,
        vfs,
        LoadContext {
            project_dir,
            project_root,
            config_path,
            jobs_flag,
            min_severity,
            baseline_load,
        },
        LoadBootstrap {
            report,
            warnings,
            workspace_bootstrap,
            // Ref overlays never write the store's path-sensitive tables.
            store: None,
            generated_roots_rel: Vec::new(),
            delta_attached: false,
            uncached_files: None,
        },
        on_warning,
    )
    .map_err(CheckError::from)
}

/// Run a workspace load closure under `call`, converting cancellation unwinds
/// into [`vlie_analysis::DriverError::Cancelled`] and detaching `call` from
/// the returned database once loading completes.
pub(crate) fn run_cancellable_load(
    call: &Arc<CallCancellation>,
    load_fn: impl FnOnce() -> Result<(Loaded, LoadTimings), CheckError>,
) -> Result<(Loaded, LoadTimings), CheckError> {
    // The database is owned inside the closure and dropped on unwind; any
    // warning callback only observes warnings emitted prior to cancellation.
    let loaded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        call.scoped(|| {
            vlie_common::cancellation::checkpoint();
            load_fn()
        })
    }));
    let (mut loaded, timings) = match loaded {
        Ok(result) => result?,
        Err(payload) if call.is_cancelled() && is_interruption(payload.as_ref()) => {
            return Err(vlie_analysis::DriverError::Cancelled.into());
        }
        Err(payload) => std::panic::resume_unwind(payload),
    };
    loaded.db.set_call(None);
    if call.finish() {
        return Err(vlie_analysis::DriverError::Cancelled.into());
    }
    Ok((loaded, timings))
}

/// [`load_ref_overlay`] for `call`, given up with
/// [`vlie_analysis::DriverError::Cancelled`] once `call` is cancelled.
pub(crate) fn load_ref_overlay_until(
    call: &Arc<CallCancellation>,
    project_dir: &Path,
    config_path: Option<&Path>,
    reference: &str,
    on_warning: &mut dyn FnMut(&str),
) -> Result<Loaded, CheckError> {
    let (loaded, _) = run_cancellable_load(call, || {
        load_ref_overlay(
            project_dir,
            LoadOptions {
                config_path,
                jobs_flag: None,
                min_severity: None,
                baseline_load: BaselineLoad::Ignore,
            },
            reference,
            None,
            Some(Arc::clone(call)),
            on_warning,
        )
    })?;
    Ok(loaded)
}

/// [`load`] for `call`, given up with [`vlie_analysis::DriverError::Cancelled`]
/// once `call` is cancelled.
///
/// An interrupted load unwinds from a query or a checkpoint and drops its
/// database, so nothing sees it half warm. Any other panic goes on.
pub(crate) fn load_until(
    call: &Arc<CallCancellation>,
    project_dir: &Path,
    config_path: Option<&Path>,
    on_warning: &mut dyn FnMut(&str),
) -> Result<Loaded, CheckError> {
    let (loaded, _) = run_cancellable_load(call, || {
        let (loaded, timings, _) = load_with_sharing_and_cancellation(
            project_dir,
            LoadOptions {
                config_path,
                jobs_flag: None,
                min_severity: None,
                baseline_load: BaselineLoad::Ignore,
            },
            Sources::Project,
            None,
            Some(Arc::clone(call)),
            on_warning,
        )?;
        Ok((loaded, timings))
    })?;
    Ok(loaded)
}

fn has_cached_item_tree(db: &VlieDatabase, file: vlie_salsa::SourceFile) -> bool {
    let hash = file.content_hash(db);
    let language = file.language(db);
    file.shared(db)
        .and_then(|shared| shared.matching(hash, language).cloned())
        .is_some_and(|artifacts| artifacts.item_tree().is_some())
}

/// Whether an unwind is how a cancelled call leaves its work.
pub(crate) fn is_interruption(payload: &(dyn std::any::Any + Send)) -> bool {
    payload.is::<salsa::Cancelled>() || vlie_common::cancellation::is_checkpoint(payload)
}

/// Evict LRU entries and release the free pages of the completed wave.
pub(crate) fn sweep_wave(db: &mut VlieDatabase) {
    db.gc_sweep();
    vlie_common::memory::purge();
}

/// Force the workspace-wide queries every file's analysis reads, then drop
/// the syntax trees extracting the item trees left behind (REQ-9897).
pub(crate) fn warm_shared_queries(db: &mut VlieDatabase) {
    vlie_common::cancellation::checkpoint();
    vlie_analysis::warm_shared_queries(db);
    db.gc_sweep();
}

/// Count classpath jars and their total on-disk bytes for `db`.
pub(crate) fn classpath_jar_stats(db: &VlieDatabase) -> (usize, u64) {
    let Some(classpath) = db.classpath() else {
        return (0, 0);
    };
    let jars = classpath.jars(db);
    let jar_bytes = jars
        .iter()
        .filter_map(|j| std::fs::metadata(&j.path).ok())
        .map(|m| m.len())
        .sum();
    (jars.len(), jar_bytes)
}

/// Count files, bytes, and classpath jar stats for `file_ids`, optionally
/// reusing cached `(jars, jar_bytes)` and deferring line counting to
/// wave timings when `count_lines` is `false`.
pub(crate) fn source_stats_with(
    db: &VlieDatabase,
    file_ids: &[FileId],
    cached_jars: Option<(usize, u64)>,
    count_lines: bool,
) -> SourceStats {
    let mut stats = SourceStats::default();
    for &file_id in file_ids {
        let Some(sf) = db.lookup_file(file_id) else {
            continue;
        };
        let text = sf.content(db);
        stats.files += 1;
        stats.bytes += text.len();
        if count_lines {
            stats.lines += text.lines().count();
        }
    }
    let (jars, jar_bytes) = cached_jars.unwrap_or_else(|| classpath_jar_stats(db));
    stats.jars = jars;
    stats.jar_bytes = jar_bytes;
    stats
}

/// Count files, lines, and bytes across every interned file, plus the
/// classpath jars registered for the run.
pub(crate) fn source_stats(db: &VlieDatabase, file_ids: &[FileId]) -> SourceStats {
    source_stats_with(db, file_ids, None, true)
}
