// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finite check and query turns on an attached language server workspace.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use vlie_lsp::session::{CommandSnapshot, Isolation, SessionEndpoint, SessionError};
use vlie_salsa::{Db as _, VlieDatabase};
use vlie_vfs::Vfs;

use super::{CallCancellation, QueryError, QueryResult, WorkspaceSession, query_count};

impl WorkspaceSession {
    /// Check the revision chosen by the editor's writer on the command thread.
    pub(crate) fn check_editor(
        &self,
        request: crate::CheckRequest<'_>,
    ) -> Result<crate::CheckOutcome, crate::CheckError> {
        let editor = self.editor.as_ref().ok_or(SessionError::Closed)?;
        let stop = self.cancellation.clone().unwrap_or_default();
        let project_dir = Vfs::canonical_path(request.project_dir);
        let config_dir = request.project_dir.to_path_buf();
        let config_path = request.config_path.map(Path::to_path_buf);
        let root = project_dir.clone();
        // A text is never checked against an editor's buffers.
        let only = match request.scope {
            crate::CheckScope::File(path) => Some(Vfs::canonical_path(path)),
            crate::CheckScope::WorkingSet | crate::CheckScope::Text(_) => None,
        };
        let source = self.text_source;
        let floor = request.min_severity;
        let format = request.reporting.format;
        let refresh = editor
            .call(root.clone(), &stop, |state| state.prepare_command_refresh())?
            .read();
        let (snapshot, config, extension_report) = editor.call(
            root.clone(),
            &stop,
            move |state| -> Result<_, crate::CheckError> {
                let config = match config_path {
                    Some(path) => {
                        let explicit = vlie_project::load(&path)?;
                        let default = vlie_project::load_from(&config_dir)?;
                        if explicit != default {
                            return Err(SessionError::Configuration.into());
                        }
                        explicit
                    }
                    None => vlie_project::load_from(&config_dir)?,
                };
                state.apply_command_refresh(refresh)?;
                let report = state.validate_command_config(&root, &config)?;
                let snapshot = state.command_snapshot(source, floor, Isolation::Shared)?;
                Ok((snapshot, config, report))
            },
        )??;
        let CommandSnapshot {
            mut db,
            vfs,
            unsaved,
            single_root,
            mut warnings,
            mut revision,
            private,
        } = snapshot;
        let started = Instant::now();
        db.set_call(Some(stop.clone()));
        let (jobs, jobs_source) =
            vlie_analysis::resolve_jobs(request.jobs_flag, config.analysis.jobs);
        let diagnostics_config = db.diagnostics_config().ok_or(SessionError::Unavailable)?;
        let files = db
            .workspace()
            .map(|workspace| workspace.files(&db).to_vec())
            .unwrap_or_default();
        let candidates = if only.is_some() {
            files.clone()
        } else {
            crate::in_working_set(&db, &project_dir, &files)
        };
        let mut analyzed: Vec<_> = candidates
            .into_iter()
            .filter(|&id| {
                let path = vfs.file_path(id);
                only.as_ref().map_or_else(
                    || single_root || path.starts_with(&project_dir),
                    |only| path == only,
                )
            })
            .collect();
        if only.is_none()
            && diagnostics_config.min_severity(&db) == Some(vlie_common::Severity::Error)
            && !crate::promotes_non_error_to_error(&db, diagnostics_config)
            && let Some(build) = db.default_build()
        {
            analyzed.retain(|&id| build.builds(&db, id));
        }
        let text_sources = unsaved
            .iter()
            .filter(|path| single_root || path.starts_with(&project_dir))
            .map(|path| (crate::relativize(path, &project_dir), source))
            .collect();
        let work_before = vlie_analysis::counters::work_counts();
        let checks_before = crate::check_snapshot();
        let stats = crate::source_stats(&db, &analyzed);
        let decode_before = vlie_stubs::stub_decode_elapsed();
        let waves = crate::Waves {
            fixes: format == vlie::cli::OutputFormat::Json,
            size: crate::Waves::CHECK_SIZE,
            store: None,
            costs: None,
            files: &files,
            memo_budget: vlie_common::MemoBudget::Pool {
                threads: jobs.threads(),
                scale: config
                    .analysis
                    .memo_scale
                    .unwrap_or(vlie_common::config_defaults::MEMO_SCALE),
            },
            diet_trees: config.analysis.diet_trees,
            ceiling: crate::RebuildCeiling::CHECK,
            text: None,
        };
        let answer: Result<_, crate::CheckError> = stop.scoped(|| {
            if private {
                Ok(crate::collect_with_timings_sweeping(
                    &mut db,
                    &vfs,
                    &project_dir,
                    &analyzed,
                    diagnostics_config,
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
                    diagnostics_config,
                    jobs,
                    &waves,
                    |db, _, _| {
                        // The writer cannot sweep until this worker releases its snapshot.
                        drop(std::mem::replace(db, VlieDatabase::new()));
                        let (mut next, generation) =
                            next_wave(editor, &project_dir, &stop, revision)?;
                        revision = generation;
                        next.set_call(Some(stop.clone()));
                        *db = next;
                        db.diagnostics_config()
                            .ok_or(SessionError::Unavailable.into())
                    },
                )
            }
        });
        let (mut diagnostics, file_timings) = match answer {
            Err(crate::CheckError::Analysis(vlie_analysis::DriverError::Cancelled))
                if !stop.is_cancelled() =>
            {
                return Err(SessionError::RevisionChanged.into());
            }
            result => result?,
        };
        diagnostics.retain(|d| floor.is_none_or(|floor| d.severity <= floor));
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
                stub_decode: vlie_stubs::stub_decode_elapsed().saturating_sub(decode_before),
                jobs: jobs.threads(),
            },
            stats,
            file_timings,
            jobs,
            jobs_source,
            work: vlie_common::counters::delta(
                &work_before,
                &vlie_analysis::counters::work_counts(),
            ),
            checks: crate::checks_since(&checks_before),
            memos: None,
            warnings,
            skipped_extensions,
        })
    }

    pub(super) fn query_editor(
        &self,
        editor: &SessionEndpoint,
        root: &Path,
        operation: vlie::cli::QueryOperation,
        file: Option<&Path>,
        offset: Option<u32>,
    ) -> Result<QueryResult, QueryError> {
        let stop = self.cancellation.clone().unwrap_or_default();
        let config_dir = root.to_path_buf();
        let root = Vfs::canonical_path(root);
        let request_root = root.clone();
        let file = file.map(Vfs::canonical_path);
        let source = self.text_source;
        let refresh = editor
            .call(root.clone(), &stop, |state| state.prepare_command_refresh())?
            .read();
        let mut snapshot =
            editor.call(root.clone(), &stop, move |state| -> Result<_, QueryError> {
                let config = vlie_project::load_from(&config_dir)?;
                state.apply_command_refresh(refresh)?;
                let report = state.validate_command_config(&request_root, &config)?;
                crate::record_extension_report(report, &mut Vec::new(), &mut |_| {});
                Ok(state.command_snapshot(source, None, Isolation::Shared)?)
            })??;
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
fn next_wave(
    editor: &SessionEndpoint,
    root: &Path,
    stop: &Arc<CallCancellation>,
    revision: u64,
) -> Result<(VlieDatabase, u64), crate::CheckError> {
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

/// Catch command-worker cancellations at the snapshot boundary, where an
/// intervening editor write can invalidate any Salsa query.
pub(crate) fn snapshot_result<T, E: From<SessionError>>(
    stop: Option<&Arc<CallCancellation>>,
    work: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    // All command snapshots are owned by the closure and dropped on unwind.
    match vlie_common::isolation::catch(std::panic::AssertUnwindSafe(work)) {
        Ok(result) => result,
        Err(panic)
            if vlie_lsp::cancellation::is_cancellation(panic.as_ref())
                || vlie_common::cancellation::is_checkpoint(panic.as_ref()) =>
        {
            if stop.is_some_and(|stop| stop.is_cancelled()) {
                Err(SessionError::Cancelled.into())
            } else {
                Err(SessionError::RevisionChanged.into())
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
