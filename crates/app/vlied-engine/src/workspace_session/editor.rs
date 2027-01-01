// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finite check and query turns on an attached language server workspace.

use std::cell::RefCell;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use vlie_lsp::session::{CommandSnapshot, Isolation, SessionEndpoint, SessionError};
use vlie_lsp_scheduling::gates::GateMark;
use vlie_salsa::{Db as _, VlieDatabase};
use vlie_vfs::Vfs;

use super::{CallCancellation, QueryError, QueryResult, WorkspaceSession, query_count};

#[cfg(feature = "test-utils")]
thread_local! {
    static COMMAND_CONFIG_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(feature = "test-utils")]
pub fn take_command_config_reads() -> usize {
    COMMAND_CONFIG_READS.with(|count| count.replace(0))
}

fn read_command_config(
    root: &Path,
    path: Option<&Path>,
) -> Result<vlie_sync_dispatch::Config, vlie_sync_dispatch::ConfigError> {
    #[cfg(feature = "test-utils")]
    COMMAND_CONFIG_READS.with(|count| count.set(count.get() + 1));
    match path {
        Some(path) => vlie_sync_dispatch::load(path),
        None => vlie_sync_dispatch::load_from(root),
    }
}

impl WorkspaceSession {
    /// Check the revision chosen by the editor's writer on the command thread.
    pub fn check_editor(
        &self,
        request: crate::CheckRequest<'_>,
        reads: &Reads,
    ) -> Result<crate::CheckOutcome, crate::CheckError> {
        let editor = self.editor.as_ref().ok_or(SessionError::Closed)?;
        let stop = self.cancellation.clone().unwrap_or_default();
        let project_dir = Vfs::canonical_path(request.project_dir);
        let config_dir = request.project_dir.to_path_buf();
        let config_path = request.config_path;
        let source = self.text_source;
        let floor = request.min_severity;
        let format = request.reporting.format;
        let refresh = editor
            .call(project_dir.clone(), &stop, |state| {
                state.prepare_command_refresh()
            })?
            .read();
        let config = match config_path {
            Some(path) => {
                let explicit = read_command_config(&config_dir, Some(path))?;
                let default = read_command_config(&config_dir, None)?;
                if !vlie_workspace::same_settings(&explicit, &default) {
                    return Err(SessionError::Configuration.into());
                }
                explicit
            }
            None => read_command_config(&config_dir, None)?,
        };
        let (snapshot, config, extension_report) = editor.call(
            project_dir.clone(),
            &stop,
            move |state| -> Result<_, crate::CheckError> {
                state.apply_command_refresh(refresh)?;
                let report = state.validate_command_config(&config_dir, &config)?;
                let snapshot = state.command_snapshot(source, floor, Isolation::Shared)?;
                Ok((snapshot, config, report))
            },
        )??;
        let CommandSnapshot {
            mut db,
            vfs,
            layout: _,
            unsaved,
            open_buffers: _,
            single_root,
            mut warnings,
            revision,
            private,
            gate,
        } = snapshot;
        reads.snapshot(gate);
        let started = Instant::now();
        db.set_call(Some(stop.clone()));
        let (jobs, jobs_source) =
            vlie_analysis::resolve_jobs(request.jobs_flag, config.analysis.jobs);
        let files = db
            .workspace()
            .map(|workspace| workspace.files(&db).to_vec())
            .unwrap_or_default();
        let root_files: Vec<_> = files
            .iter()
            .copied()
            .filter(|&id| single_root || vfs.file_path(id).starts_with(&project_dir))
            .collect();
        let working_set = crate::working_set_of(&project_dir);
        let (analyzed, scope_report) = crate::scope::select_targets(
            &db,
            &vfs,
            &project_dir,
            &root_files,
            db.diagnostics_config().ok_or(SessionError::Unavailable)?,
            &working_set,
            request.scope,
        );
        let text_sources = unsaved
            .iter()
            .filter(|path| single_root || path.starts_with(&project_dir))
            .map(|path| (crate::relativize(path, &project_dir), source))
            .collect();
        let work_before = vlie_analysis::counters::work_counts();
        let checks_before = crate::check_snapshot();
        let mut stats = crate::load::source_stats_with(&db, &analyzed, None, false);
        let decode_before = vlie_library_index::stub_decode_elapsed();
        let waves = crate::Waves {
            formats: vlie_sync_dispatch::FormatConfigs::new(request.config_path)?,
            actions: vlied_edit_commands::diagnostic_actions::for_format(format),
            size: crate::Waves::CHECK_SIZE,
            store: None,
            costs: None,
            files: &files,
            memo_budget: vlie_core::MemoBudget::Pool {
                threads: jobs.threads(),
                scale: config
                    .analysis
                    .memo_scale
                    .unwrap_or(vlie_core::config_defaults::MEMO_SCALE),
            },
            diet_trees: config.analysis.diet_trees,
            ceiling: crate::RebuildCeiling::CHECK,
            text: None,
            working_set: &working_set,
        };
        let answer: Result<_, crate::CheckError> = stop.scoped(|| {
            if request.reporting.strict {
                crate::strict::validate_files(&db, &vfs, &project_dir, &analyzed)?;
            }
            if private.is_some() {
                Ok(crate::collect_with_timings_sweeping(
                    &mut db,
                    &vfs,
                    &project_dir,
                    &analyzed,
                    jobs,
                    &waves,
                )?)
            } else {
                crate::collect_with_waves(
                    &mut db,
                    crate::WaveInput {
                        vfs: &vfs,
                        project_root: &project_dir,
                        file_ids: &analyzed,
                    },
                    jobs,
                    &waves,
                    |db, _| {
                        // The writer cannot sweep until this worker releases its snapshot.
                        drop(std::mem::replace(db, VlieDatabase::new()));
                        let (mut next, gate) = next_wave(editor, &project_dir, &stop, revision)?;
                        reads.snapshot(gate);
                        next.set_call(Some(stop.clone()));
                        *db = next;
                        db.diagnostics_config()
                            .map(|_| ())
                            .ok_or(SessionError::Unavailable.into())
                    },
                )
            }
        });
        let (mut diagnostics, file_timings) = match answer {
            Err(crate::CheckError::Analysis(vlie_analysis::DriverError::Cancelled))
                if !stop.is_cancelled() =>
            {
                return Err(reads.cancellation().into());
            }
            result => result?,
        };
        stats.lines = file_timings.iter().map(|t| t.lines).sum();
        diagnostics.retain(|d| floor.is_none_or(|floor| d.severity <= floor));
        warnings.extend(
            config
                .lint
                .unknown_group_warnings()
                .into_iter()
                .chain(config.starlark.unknown_key_warnings()),
        );
        let resolved_config_path = request
            .config_path
            .map(Path::to_path_buf)
            .or_else(|| vlie_sync_dispatch::find_config_file(request.project_dir));
        let baseline = crate::load_effective_baseline(
            request.project_dir,
            resolved_config_path.as_deref(),
            &config,
            self.baseline_load(),
        )?;
        let skipped_extensions =
            crate::record_extension_report(extension_report, &mut warnings, &mut |_| {});
        Ok(crate::CheckOutcome {
            files_indexed: files.len(),
            diagnostics,
            text_sources,
            timings: crate::CheckTimings {
                warm: true,
                workspace_bootstrap: Default::default(),
                classpath_bootstrap: Default::default(),
                shared_warmup: Default::default(),
                classpath_prefetch: Default::default(),
                classpath_prefetch_joined: false,
                analysis: started.elapsed(),
                stub_decode: vlie_library_index::stub_decode_elapsed()
                    .saturating_sub(decode_before),
                jobs: jobs.threads(),
            },
            stats,
            file_timings,
            jobs,
            jobs_source,
            work: vlie_runtime::counters::delta(
                &work_before,
                &vlie_analysis::counters::work_counts(),
            ),
            checks: crate::checks_since(&checks_before),
            memos: None,
            warnings,
            skipped_extensions,
            scope_report,
            baseline,
        })
    }

    pub(super) fn query_editor(
        &self,
        editor: &SessionEndpoint,
        root: &Path,
        operation: vlie::cli::QueryOperation,
        file: Option<&Path>,
        offset: Option<u32>,
        reads: &Reads,
    ) -> Result<QueryResult, QueryError> {
        let stop = self.cancellation.clone().unwrap_or_default();
        let config_dir = root.to_path_buf();
        let root = Vfs::canonical_path(root);
        let file = file.map(Vfs::canonical_path);
        let source = self.text_source;
        let refresh = editor
            .call(root.clone(), &stop, |state| state.prepare_command_refresh())?
            .read();
        let config = read_command_config(&config_dir, None)?;
        let mut snapshot =
            editor.call(root.clone(), &stop, move |state| -> Result<_, QueryError> {
                state.apply_command_refresh(refresh)?;
                let report = state.validate_command_config(&config_dir, &config)?;
                crate::record_extension_report(report, &mut Vec::new(), &mut |_| {});
                Ok(state.command_snapshot(source, None, Isolation::Shared)?)
            })??;
        reads.snapshot(snapshot.gate.clone());
        snapshot.db.set_call(Some(stop.clone()));
        let count = stop.scoped(|| {
            query_count(
                &snapshot.db,
                &snapshot.vfs,
                operation,
                file.as_deref(),
                offset,
            )
        })?;
        let text_sources = snapshot
            .unsaved
            .iter()
            .filter(|path| snapshot.single_root || path.starts_with(&root))
            .map(|path| (path.clone(), source))
            .collect();
        Ok(QueryResult {
            count,
            warm: true,
            text_sources,
        })
    }
}

/// Wait outside the writer while interactive snapshots finish. A change to
/// the revision causes the caller to rerun rather than merge answers across revisions.
pub fn next_wave(
    editor: &SessionEndpoint,
    root: &Path,
    stop: &Arc<CallCancellation>,
    revision: u64,
) -> Result<(VlieDatabase, GateMark), crate::CheckError> {
    loop {
        match editor.call(root.to_path_buf(), stop, move |state| {
            state.command_wave(revision)
        })? {
            Err(SessionError::Busy) if !stop.is_cancelled() => {
                std::thread::sleep(Duration::from_millis(5));
            }
            result => return Ok(result?),
        }
    }
}

/// The snapshot a finite call reads, which names what cancelled it.
#[derive(Default)]
pub struct Reads(RefCell<Option<GateMark>>);

impl Reads {
    /// The call reads the snapshot `mark` came with from here on.
    pub fn snapshot(&self, mark: GateMark) {
        self.0.replace(Some(mark));
    }

    fn cancellation(&self) -> SessionError {
        self.0.borrow().as_ref().map_or(
            SessionError::RevisionChanged,
            SessionError::revision_cancellation,
        )
    }
}

/// How a finite call goes on once a write cancels its snapshot.
#[derive(Default)]
pub struct Restarts {
    after_turn: bool,
}

impl Restarts {
    /// Whether the call that ended with `error` starts again: after every
    /// change of the workspace, and after one write turn of a script. A
    /// second turn ends it, and `error` names the semantic gate or the staged
    /// read.
    pub fn allow(&mut self, error: &SessionError) -> bool {
        if matches!(error, SessionError::Gate | SessionError::StagedRead) {
            !std::mem::replace(&mut self.after_turn, true)
        } else {
            error.can_retry()
        }
    }
}

/// Catch command-worker cancellations at the snapshot boundary, where an
/// intervening editor write can invalidate any Salsa query.
pub fn snapshot_result<T, E: From<SessionError>>(
    stop: Option<&Arc<CallCancellation>>,
    work: impl FnOnce(&Reads) -> Result<T, E>,
) -> Result<T, E> {
    let reads = Reads::default();
    // All command snapshots are owned by the closure and dropped on unwind.
    match vlie_runtime::isolation::catch(std::panic::AssertUnwindSafe(|| work(&reads))) {
        Ok(result) => result,
        Err(panic)
            if vlie_lsp::cancellation::is_cancellation(panic.as_ref())
                || vlie_runtime::cancellation::is_checkpoint(panic.as_ref()) =>
        {
            if stop.is_some_and(|stop| stop.is_cancelled()) {
                Err(SessionError::Cancelled.into())
            } else {
                Err(reads.cancellation().into())
            }
        }
        Err(panic) => {
            let message = panic
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| panic.downcast_ref::<&str>().copied())
                .unwrap_or("unknown panic payload");
            tracing::warn!(%message, "command analysis panicked");
            Err(SessionError::Failed.into())
        }
    }
}
