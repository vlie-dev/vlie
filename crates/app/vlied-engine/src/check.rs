// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Single-pass and session-backed `vlie check` entry points, timings, and
//! working-set selection.

mod metrics;
mod working_set;

use std::io::{BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie::cli::OutputFormat;
use vlie_core::FileId;
use vlie_diagnostics::Severity;
use vlie_runtime::counters::WorkCount;
use vlie_vfs::Vfs;

pub use self::metrics::{CheckTimings, FileTiming, Measure, SourceStats};
pub use self::metrics::{check_snapshot, checks_since};
pub use self::working_set::{
    in_working_set, in_working_set_with, working_set_for_check, working_set_of,
};

/// Whether diagnostic collection computes quickfix code actions for `format` (`SPC-0760`).
pub fn computes_fixes(format: OutputFormat) -> bool {
    matches!(
        format,
        OutputFormat::Text | OutputFormat::Json | OutputFormat::Agent
    )
}

use crate::load::{
    LoadOptions, LoadTimings, Loaded, PrefetchPolicy, Sources, analyze_beside_prefetch,
    declaration_indexes, installed_diagnostics_config, load_ref_overlay, run_cancellable_load,
    source_stats_with, sources,
};
use crate::waves::{RebuildCeiling, Waves, collect_with_timings_sweeping};
use crate::{
    CallCancellation, CheckScope, CheckScopeReport, FileDiagnostic, Surroundings, WorkspaceSession,
    relativize, scope, strict, workspace_session,
};

/// Why a check did not produce an answer.
///
/// Distinct from a clean run: a failed check analyzed nothing it can vouch for.
#[derive(Debug, thiserror::Error)]
pub enum CheckError {
    /// A strict check found structural violations.
    #[error("structural violations:\n{0}")]
    Structural(String),
    /// Source discovery could not establish the contents of the workspace.
    #[error("could not read workspace source or directory: {0}")]
    IncompleteSources(PathBuf),
    /// A proposed source overlay could not be validated or read.
    #[error(transparent)]
    Overlay(#[from] std::io::Error),
    /// `.vlie.toml` or the project model could not be loaded.
    #[error(transparent)]
    Config(#[from] vlie_sync_dispatch::ConfigError),
    /// The configured baseline file could not be opened or decoded.
    #[error(transparent)]
    Baseline(#[from] vlie_workspace::BaselineError),
    /// Analysis was canceled before every file was checked.
    #[error(transparent)]
    Analysis(#[from] vlie_analysis::DriverError),
    /// A finite call could not read the editor workspace.
    #[error(transparent)]
    Editor(#[from] vlie_lsp::session::SessionError),
    /// A Git ref overlay could not be opened or was refused.
    #[error(transparent)]
    Git(#[from] vlie_workspace_git::GitFallback),
}

/// Result of a single-pass `vlie check` run.
pub struct CheckOutcome {
    /// Number of source files interned into the Salsa workspace.
    pub files_indexed: usize,
    /// All diagnostics produced, grouped by file.
    pub diagnostics: Vec<FileDiagnostic>,
    /// The text source of files with unsaved editor buffers.
    pub text_sources: Vec<(PathBuf, vlie_lsp::session::TextSource)>,
    /// Per-phase wall-clock breakdown of the run.
    pub timings: CheckTimings,
    /// Size of the analyzed source.
    pub stats: SourceStats,
    /// What each analyzed file cost, in the order the files were given: the
    /// waves run in cost order, and this follows the caller's.
    pub file_timings: Vec<FileTiming>,
    /// Worker count the run used.
    pub jobs: vlie_analysis::Jobs,
    /// Which surface decided [`Self::jobs`]. Reported so a slow CI run explains
    /// itself from its own log rather than from a re-run.
    pub jobs_source: vlie_analysis::JobsSource,
    /// The work each phase counted over the whole run, as project totals
    /// (REQ-3912).
    pub work: Vec<WorkCount>,
    /// How many times each diagnostic's check ran over the whole run, for
    /// every descriptor whose check ran at least once (REQ-3916).
    pub checks: Vec<(vlie_diagnostics::DiagnosticKind, u64)>,
    /// What Salsa's memos hold once analysis ends, when the caller asked for
    /// it (REQ-3914).
    pub memos: Option<vlie_salsa::MemoUsage>,
    /// Toolchain, dependency-archive and extension warnings recorded while
    /// loading the project.
    pub warnings: Vec<String>,
    /// Workspace extension directories skipped because trust is absent.
    pub skipped_extensions: Vec<PathBuf>,
    /// What a scoped check selected, or why it fell back to the whole workspace.
    pub scope_report: Option<CheckScopeReport>,
    /// Effective baseline matcher from `--baseline` or `[lint].baseline`.
    pub baseline: Option<Arc<vlie_workspace::Baseline>>,
}

/// Measurements and diagnostic output requested for a scoped check.
#[derive(Copy, Clone, Debug)]
pub struct CheckReporting {
    /// Validate structural invariants before semantic analysis.
    pub strict: bool,
    /// Measurements to collect during the check.
    pub measure: Measure,
    /// The format the caller will use for diagnostics.
    pub format: OutputFormat,
}

/// Inputs of a check issued against a retained or throwaway workspace.
#[derive(Copy, Clone, Debug)]
pub struct CheckRequest<'a> {
    /// Workspace root named by the caller.
    pub project_dir: &'a Path,
    /// Explicit configuration path, when supplied.
    pub config_path: Option<&'a Path>,
    /// Explicit worker count, when supplied.
    pub jobs_flag: Option<usize>,
    /// The files to analyze.
    pub scope: CheckScope<'a>,
    /// Least severe diagnostic to report.
    pub min_severity: Option<Severity>,
    /// Measurements and output format requested by the caller.
    pub reporting: CheckReporting,
}

/// Bootstraps a Salsa workspace at `project_dir` and runs the full diagnostic
/// catalog (every pipeline stage, via [`vlie_analysis::all_diagnostics`]) over
/// every indexed file.
///
/// `config_path` is an explicit `.vlie.toml` location (`--config`); `None`
/// searches upward from `project_dir`.
///
/// # Errors
///
/// Returns `Err` if `.vlie.toml` is present but malformed or has an invalid
/// `[lint.*]`/`[project.*]` value, source discovery cannot read a file or
/// directory, or analysis is canceled before every file is checked.
pub fn run_check(
    project_dir: &Path,
    config_path: Option<&Path>,
    jobs_flag: Option<usize>,
) -> Result<CheckOutcome, CheckError> {
    run_check_scoped(
        project_dir,
        config_path,
        jobs_flag,
        None,
        None,
        Measure::default(),
        |warning| tracing::warn!("{warning}"),
    )
}

/// [`run_check`], optionally analyzing a single file instead of the project.
///
/// `only` names one source file to analyze. The workspace is still indexed in
/// full — that is what makes the file's dependency cone resolvable, and it is
/// what an editor does on open — but analysis runs for that file alone.
///
/// `min_severity` is the least severe level reported. `Severity` orders
/// most-severe-first, so `Error` keeps only errors and `Hint` keeps
/// everything. It is part of the configuration each stage reads, so a check
/// whose diagnostic falls below it doesn't run (REQ-3915).
///
/// `measure` names the figures to take beyond the diagnostics. Each classpath
/// or extension warning discovered while loading the project is delivered
/// immediately to `on_warning` (so a later configuration error never drops it,
/// REQ-8661) and also returned in [`CheckOutcome::warnings`].
///
/// # Errors
///
/// As [`run_check`]. A `only` path that matches no indexed file analyzes
/// nothing and reports zero diagnostics rather than failing: the file may
/// legitimately be excluded from the workspace, and that is a finding, not an
/// error.
pub fn run_check_scoped(
    project_dir: &Path,
    config_path: Option<&Path>,
    jobs_flag: Option<usize>,
    only: Option<&Path>,
    min_severity: Option<vlie_diagnostics::Severity>,
    measure: Measure,
    on_warning: impl FnMut(&str),
) -> Result<CheckOutcome, CheckError> {
    run_check_for_output(
        project_dir,
        config_path,
        jobs_flag,
        only.map_or(CheckScope::WorkingSet, CheckScope::File),
        min_severity,
        CheckReporting {
            strict: false,
            measure,
            format: OutputFormat::Text,
        },
        on_warning,
    )
}

/// Runs a scoped check, resolving quickfix code actions for `text`, `json`, and `agent`
/// consumers (`SPC-0760`).
///
/// # Errors
/// Returns the same errors as [`run_check_scoped`].
pub fn run_check_for_output(
    project_dir: &Path,
    config_path: Option<&Path>,
    jobs_flag: Option<usize>,
    scope: CheckScope<'_>,
    min_severity: Option<vlie_diagnostics::Severity>,
    reporting: CheckReporting,
    on_warning: impl FnMut(&str),
) -> Result<CheckOutcome, CheckError> {
    WorkspaceSession::default().check(
        CheckRequest {
            project_dir,
            config_path,
            jobs_flag,
            scope,
            min_severity,
            reporting,
        },
        on_warning,
    )
}

impl WorkspaceSession {
    /// Check dependent paths with only the edited files restored to their
    /// earlier contents.
    pub fn check_hook_baseline(
        &self,
        request: CheckRequest<'_>,
        before: &[(PathBuf, Arc<str>)],
    ) -> Option<CheckOutcome> {
        self.check_overlays(request, before, |_| {})
            .inspect_err(|error| {
                tracing::debug!(error = %error, "hook baseline check failed; skipping baseline diff");
            })
            .ok()
    }

    /// Check a Git ref through a read-only overlay without mutating the
    /// working tree, retained session state, editor overlays, or the store's
    /// path-sensitive tables.
    ///
    /// # Errors
    /// Returns a Git refusal/failure, configuration error, or analysis error.
    pub fn check_base(
        &self,
        request: CheckRequest<'_>,
        reference: &str,
        mut on_warning: impl FnMut(&str),
    ) -> Result<CheckOutcome, CheckError> {
        let CheckRequest {
            project_dir,
            config_path,
            jobs_flag,
            scope,
            min_severity,
            reporting,
        } = request;
        let work_before = vlie_analysis::counters::work_counts();
        let checks_before = check_snapshot();
        let working_tree = self.working_tree_snapshot(project_dir);
        let load_options = LoadOptions {
            config_path,
            jobs_flag,
            min_severity,
            baseline_load: self.baseline_load(),
        };
        let (mut loaded, load_timings) = if let Some(call) = &self.cancellation {
            run_cancellable_load(call, || {
                load_ref_overlay(
                    project_dir,
                    load_options.clone(),
                    reference,
                    working_tree.as_ref(),
                    &mut on_warning,
                )
            })?
        } else {
            load_ref_overlay(
                project_dir,
                load_options,
                reference,
                working_tree.as_ref(),
                &mut on_warning,
            )?
        };
        loaded.db.set_call(self.cancellation.clone());
        run_loaded_check(
            &mut loaded,
            LoadedCheckContext {
                project_dir,
                config_path,
                scope,
                reporting,
                load_timings: &load_timings,
                warm: false,
                cancellation: self.cancellation.as_ref(),
                work_before: &work_before,
                checks_before: &checks_before,
                fallback_sources: Vec::new(),
                selected: None,
            },
        )
    }

    /// Check a workspace using the analysis already held by this session.
    ///
    /// # Errors
    /// Returns a source discovery, configuration or analysis error as
    /// [`run_check_for_output`] does.
    pub fn check(
        &mut self,
        request: CheckRequest<'_>,
        on_warning: impl FnMut(&str),
    ) -> Result<CheckOutcome, CheckError> {
        if !matches!(request.scope, CheckScope::Text(_)) {
            return self.check_scope(request, on_warning);
        }
        // A database that holds the text is used for this check alone: a
        // session of its own leaves this one's warm analysis as it was, also
        // when the check unwinds.
        let mut session = Self::default();
        session.cancellation.clone_from(&self.cancellation);
        session.probe = self.probe.take();
        session
            .baseline_override
            .clone_from(&self.baseline_override);
        session.check_scope(request, on_warning)
    }

    fn check_scope(
        &mut self,
        request: CheckRequest<'_>,
        mut on_warning: impl FnMut(&str),
    ) -> Result<CheckOutcome, CheckError> {
        let mut fallback_sources = Vec::new();
        if let Some(editor) = &self.editor {
            let mut restarts = workspace_session::editor::Restarts::default();
            let result = loop {
                match workspace_session::editor::snapshot_result(
                    self.cancellation.as_ref(),
                    |reads| self.check_editor(request, reads),
                ) {
                    Err(CheckError::Editor(error)) if restarts.allow(&error) => {}
                    result => break result,
                }
            };
            match result {
                Ok(outcome) => {
                    for warning in &outcome.warnings {
                        on_warning(warning);
                    }
                    return Ok(outcome);
                }
                Err(CheckError::Editor(error)) if error.can_fallback() => {
                    let root = Vfs::canonical_path(request.project_dir);
                    fallback_sources = editor
                        .unsaved_paths()
                        .into_iter()
                        .filter(|path| path.starts_with(&root))
                        .map(|path| {
                            (
                                relativize(&path, &root),
                                vlie_lsp::session::TextSource::Disk,
                            )
                        })
                        .collect();
                }
                Err(error) => return Err(error),
            }
        }
        let CheckRequest {
            project_dir,
            config_path,
            jobs_flag,
            scope,
            min_severity,
            reporting,
        } = request;
        let sources_read = match scope {
            CheckScope::Text(text) if text.surroundings == Surroundings::Alone => Sources::Unread,
            _ => Sources::Project,
        };
        let work_before = vlie_analysis::counters::work_counts();
        let checks_before = check_snapshot();
        let cancellation = self.cancellation.clone();
        let probe = self.probe.take();
        let workspace_session::Prepared {
            loaded,
            timings: load_timings,
            warm,
        } = self.prepare_with_baseline(
            project_dir,
            LoadOptions {
                config_path,
                jobs_flag,
                min_severity,
                baseline_load: self.baseline_load(),
            },
            sources_read,
            &mut on_warning,
        )?;
        match probe {
            Some(vlie::cli::SessionProbe::Panic) => panic!("injected workspace check panic"),
            Some(vlie::cli::SessionProbe::Wait) => {
                on_warning("session probe entered");
                loop {
                    vlie_runtime::cancellation::checkpoint();
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            }
            Some(vlie::cli::SessionProbe::Drain) => {
                on_warning("session probe entered");
                let release = project_dir.join(".vlie-probe-release");
                while !release.is_file() {
                    vlie_runtime::cancellation::checkpoint();
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            }
            Some(vlie::cli::SessionProbe::Saturate) => {
                workspace_session::saturate_batch(
                    project_dir,
                    loaded.jobs,
                    cancellation.as_ref(),
                    &mut on_warning,
                );
            }
            None => {}
        }
        run_loaded_check(
            loaded,
            LoadedCheckContext {
                project_dir,
                config_path,
                scope,
                reporting,
                load_timings: &load_timings,
                warm,
                cancellation: cancellation.as_ref(),
                work_before: &work_before,
                checks_before: &checks_before,
                fallback_sources,
                selected: None,
            },
        )
    }
}

/// Shared execution inputs for [`run_loaded_check`].
pub struct LoadedCheckContext<'a> {
    pub project_dir: &'a Path,
    pub config_path: Option<&'a Path>,
    pub scope: CheckScope<'a>,
    pub reporting: CheckReporting,
    pub load_timings: &'a LoadTimings,
    pub warm: bool,
    pub cancellation: Option<&'a Arc<CallCancellation>>,
    pub work_before: &'a [WorkCount],
    pub checks_before: &'a [u64],
    pub fallback_sources: Vec<(PathBuf, vlie_lsp::session::TextSource)>,
    pub selected: Option<Vec<FileId>>,
}

pub fn ensure_complete_sources(layout: &vlie_workspace::SourceLayout) -> Result<(), CheckError> {
    match layout.unread_paths().next() {
        Some(path) => Err(CheckError::IncompleteSources(path.to_path_buf())),
        None => Ok(()),
    }
}

/// Writes owned source-range type observations from the workspace database
/// used for the diagnostic run. The ordinary check never calls this unless
/// the conformance oracle requests the separate output.
pub fn write_oracle_type_records(
    db: &vlie_salsa::VlieDatabase,
    vfs: &Vfs,
    analyzed: &[FileId],
    path: &Path,
) -> std::io::Result<()> {
    let mut writer = BufWriter::new(std::fs::File::create(path)?);
    let records = analyzed
        .iter()
        .filter_map(|&id| {
            let source = db.lookup_file(id)?;
            Some(vlie_inference_bodies::type_records::collect_file(
                db,
                source,
                vfs.file_path(id).display().to_string(),
                source.content(db).as_ref(),
            ))
        })
        .flatten();
    write_type_records(&mut writer, records)?;
    writer.flush()
}

/// Write a stream of type records as a JSON array.
pub fn write_type_records(
    writer: impl std::io::Write,
    records: impl Iterator<Item = vlie_core::type_record::TypeRecord>,
) -> std::io::Result<()> {
    use serde::ser::{SerializeSeq as _, Serializer as _};

    let mut serializer = serde_json::Serializer::new(writer);
    let mut sequence = serializer
        .serialize_seq(None)
        .map_err(std::io::Error::other)?;
    for record in records {
        sequence
            .serialize_element(&record)
            .map_err(std::io::Error::other)?;
    }
    sequence.end().map_err(std::io::Error::other)
}

pub fn run_loaded_check(
    loaded: &mut Loaded,
    context: LoadedCheckContext<'_>,
) -> Result<CheckOutcome, CheckError> {
    ensure_complete_sources(&loaded.layout)?;
    let LoadedCheckContext {
        project_dir,
        config_path,
        scope,
        reporting,
        load_timings,
        warm,
        cancellation,
        work_before,
        checks_before,
        fallback_sources,
        selected,
    } = context;
    let CheckReporting {
        measure,
        format,
        strict,
    } = reporting;
    let Loaded {
        db,
        vfs,
        project_root,
        working_set,
        files_indexed,
        delta_attached,
        jobs,
        jobs_source,
        store,
        pending_persist,
        warnings,
        skipped_extensions,
        memo_budget,
        diet_trees,
        jar_stats,
        prefetch,
        ..
    } = loaded;
    pending_persist.join();
    let (was_delta_attached, jobs, jobs_source, memo_budget, diet_trees, jar_stats) = (
        *delta_attached,
        *jobs,
        *jobs_source,
        *memo_budget,
        *diet_trees,
        *jar_stats,
    );
    let prefetch = prefetch.take();

    // Read the decode counter across the analysis phase rather than from
    // process start: the classpath bootstrap may already have decoded (jar
    // hashing, JDK detection), and that time belongs to its own phase.
    let decode_before = vlie_library_index::stub_decode_elapsed();
    let started = std::time::Instant::now();
    // Scoping happens here rather than at indexing: the whole workspace must be
    // interned for the opened file's imports to resolve at all.
    let (analyzed, scope_report): (Vec<FileId>, Option<CheckScopeReport>) =
        if let Some(selected) = selected {
            (selected, None)
        } else {
            match scope {
                // Added after the load, so the workspace store never records it.
                CheckScope::Text(text) => (
                    vlie_workspace::add_text_file(
                        db,
                        vfs,
                        &text.path,
                        text.language,
                        Arc::clone(&text.content),
                    )
                    .into_iter()
                    .collect(),
                    None,
                ),
                other => scope::select_targets(
                    db,
                    vfs,
                    project_dir,
                    files_indexed,
                    installed_diagnostics_config(db),
                    working_set,
                    other,
                ),
            }
        };
    if strict {
        strict::validate_files(db, vfs, project_root, &analyzed)?;
    }
    let costs = store.as_ref().and_then(|store| {
        crate::StoreCosts::new(store.shared().clone())
            .inspect_err(|e| tracing::warn!("measured costs unavailable: {e}"))
            .ok()
    });
    let selecting = started.elapsed();
    // Defer line counting to `file_timings` so each file's text is scanned for
    // newlines once rather than twice, and reuse the cached classpath JAR stats.
    let mut stats = source_stats_with(db, &analyzed, Some(jar_stats), false);
    let policy = PrefetchPolicy::decide(
        !matches!(scope, CheckScope::WorkingSet),
        stats.bytes as u64,
        stats.jar_bytes,
    );
    let waves = Waves {
        formats: vlie_sync_dispatch::FormatConfigs::new(config_path)?,
        fixes: computes_fixes(format),
        size: Waves::CHECK_SIZE,
        store: store.as_ref(),
        costs: costs.as_ref(),
        files: files_indexed,
        memo_budget,
        diet_trees,
        ceiling: RebuildCeiling::CHECK,
        text: match scope {
            CheckScope::Text(_) => analyzed.first().copied(),
            _ => None,
        },
        working_set,
    };
    let (analyzed_run, waited) = analyze_beside_prefetch(prefetch, policy, || {
        let started = std::time::Instant::now();
        collect_with_timings_sweeping(db, vfs, project_root, &analyzed, jobs, &waves)
            .map(|(diagnostics, file_timings)| (diagnostics, file_timings, started.elapsed()))
    });
    if cancellation.is_some_and(|cancellation| cancellation.is_cancelled()) {
        return Err(vlie_analysis::DriverError::Cancelled.into());
    }
    let (diagnostics, file_timings, analyzing) = analyzed_run?;
    // The conformance oracle requests type records from the same resolved
    // project and files. Keep this tooling-only output separate from the
    // ordinary diagnostic stream and avoid collecting it in regular checks.
    if let Some(path) = std::env::var_os("VLIE_ORACLE_TYPE_RECORDS") {
        write_oracle_type_records(db, vfs, &analyzed, Path::new(&path))?;
    }
    stats.lines = file_timings.iter().map(|t| t.lines).sum();
    let analysis = selecting + analyzing;
    let stub_decode = vlie_library_index::stub_decode_elapsed().saturating_sub(decode_before);
    let indexes = declaration_indexes();
    if let Some(store) = store.as_ref() {
        if was_delta_attached && files_indexed.len() > Waves::CHECK_SIZE.get() {
            let db_snapshot = db.clone();
            let store_clone = Arc::clone(store);
            let ids = files_indexed.clone();
            match std::thread::Builder::new()
                .name("vlie-persist".to_owned())
                .spawn(move || {
                    let indexes = declaration_indexes();
                    let files = sources(&db_snapshot, &ids);
                    if let Err(e) = vlie_item_tree::persist::persist(
                        &db_snapshot,
                        &store_clone,
                        &files,
                        &indexes,
                    ) {
                        tracing::warn!("could not persist the file indexes: {e}");
                    }
                    store_clone.hold_files(&db_snapshot, &files);
                    store_clone.reclaim_if_due();
                }) {
                Ok(handle) => pending_persist.set(Some(handle)),
                Err(error) => {
                    tracing::warn!(
                        error = %error,
                        "could not spawn background persistence thread; persisting synchronously"
                    );
                    let files = sources(db, files_indexed);
                    if let Err(e) = vlie_item_tree::persist::persist(db, store, &files, &indexes) {
                        tracing::warn!("could not persist the file indexes: {e}");
                    }
                    store.hold_files(db, &files);
                    store.reclaim_if_due();
                }
            }
        } else {
            let files = sources(db, files_indexed);
            if let Err(e) = vlie_item_tree::persist::persist(db, store, &files, &indexes) {
                tracing::warn!("could not persist the file indexes: {e}");
            }
            // An edit since the load changed what the files hold.
            store.hold_files(db, &files);
            store.reclaim_if_due();
        }
    }
    *delta_attached = false;
    // The next check reads the stubs this one parsed (REQ-3114).
    vlie_library_index::flush_stub_cache();
    if was_delta_attached {
        db.gc_sweep();
        vlie_runtime::memory::purge();
    }

    let work = vlie_runtime::counters::delta(work_before, &vlie_analysis::counters::work_counts());
    let checks = checks_since(checks_before);
    let memos = measure.memos.then(|| vlie_salsa::memo_usage(db));

    Ok(CheckOutcome {
        files_indexed: files_indexed.len(),
        diagnostics,
        text_sources: fallback_sources,
        timings: CheckTimings {
            warm,
            workspace_bootstrap: load_timings.workspace_bootstrap,
            classpath_bootstrap: load_timings.classpath_bootstrap,
            analysis,
            stub_decode,
            shared_warmup: load_timings.shared_warmup,
            classpath_prefetch: waited.unwrap_or_default(),
            classpath_prefetch_joined: waited.is_some(),
            jobs: jobs.threads(),
        },
        jobs,
        jobs_source,
        stats,
        file_timings,
        work,
        checks,
        memos,
        warnings: warnings.clone(),
        skipped_extensions: skipped_extensions.clone(),
        scope_report,
        baseline: installed_diagnostics_config(db).baseline(db),
    })
}
