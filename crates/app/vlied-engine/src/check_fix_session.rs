// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie check --fix` (`SPC-0750`, `SPC-0370`, `REQ-8881`, `REQ-8882`,
//! `REQ-8883`): apply safe quickfix code actions to a fixpoint over in-memory overlays,
//! preview as a unified diff under `--dry-run`, or write atomically through
//! `vlie-workspace`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use vlie_core::FileId;
use vlie_ide_code_actions::code_actions::{FixpointOptions, FixpointTarget, run_fixpoint};
use vlie_sync_dispatch::FormatConfigs;
use vlie_vfs::Vfs;
use vlie_workspace_writes::write::{FileReplacement, WriteBatch, WriteOptions};

use crate::{
    CheckError, CheckOutcome, CheckReporting, CheckRequest, CheckScope, CheckTimings, Loaded,
    PrefetchPolicy, RebuildCeiling, Sources, Waves, WorkspaceSession, analyze_beside_prefetch,
    check_snapshot, checks_since, collect_with_timings_sweeping, installed_diagnostics_config,
    relativize, workspace_session,
};

use vlied_edit_commands::check_fix::{
    CheckFixError, CheckFixOptions, CheckFixOutcome, analyzed_fixpoint_view, compile_globs,
};

impl WorkspaceSession {
    /// Run `vlie check --fix` against this workspace session (`REQ-8881`,
    /// `REQ-8882`, `REQ-8883`).
    ///
    /// Always operates on saved disk files; when an editor session is attached
    /// with unsaved buffers under `project_dir`, those paths are recorded with
    /// `TextSource::Disk` provenance. Trial overlays stay in an independent draft,
    /// discarded on `--dry-run`, error, cancellation, or unwind.
    ///
    /// # Errors
    ///
    /// Returns [`CheckFixError::InvalidGlob`] on malformed `--include`/`--exclude`
    /// globs, [`CheckFixError::Check`] on configuration or analysis failure, or
    /// [`CheckFixError::Write`] if the atomic disk write is refused or fails.
    pub fn check_fix(
        &mut self,
        request: CheckRequest<'_>,
        options: CheckFixOptions<'_>,
        mut on_warning: impl FnMut(&str),
    ) -> Result<CheckFixOutcome, CheckFixError> {
        let include_set = compile_globs(options.include)?;
        let exclude_set = compile_globs(options.exclude)?;

        let CheckRequest {
            project_dir,
            config_path,
            jobs_flag,
            scope,
            min_severity,
            reporting,
        } = request;

        // Modifying checks always read and write saved disk files; record disk
        // provenance for any unsaved editor buffers in this workspace.
        let editor_disk_sources: Vec<(PathBuf, vlie_lsp_protocol::text_source::TextSource)> =
            if let Some(editor) = &self.editor {
                let root = Vfs::canonical_path(project_dir);
                editor
                    .unsaved_paths()
                    .into_iter()
                    .filter(|path| path.starts_with(&root))
                    .map(|path| {
                        (
                            relativize(&path, &root),
                            vlie_lsp_protocol::text_source::TextSource::Disk,
                        )
                    })
                    .collect()
            } else {
                Vec::new()
            };

        let CheckReporting {
            measure,
            format,
            strict,
        } = reporting;
        let work_before = vlie_analysis::counters::work_counts();
        let checks_before = check_snapshot();
        let cancellation = self.cancellation.clone();

        let workspace_session::Prepared {
            loaded,
            timings: load_timings,
            warm,
        } = self.prepare_with_baseline(
            project_dir,
            crate::LoadOptions {
                config_path,
                jobs_flag,
                min_severity,
                baseline_load: self.baseline_load(),
            },
            Sources::Project,
            &mut on_warning,
        )?;

        crate::ensure_complete_sources(&loaded.layout)?;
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

        let decode_before = vlie_library_index::stub_decode_elapsed();
        let started = std::time::Instant::now();
        let (analyzed, scope_report) = match scope {
            CheckScope::Text(_) => (Vec::new(), None),
            other => crate::scope::select_targets(
                db,
                vfs,
                project_dir,
                files_indexed,
                installed_diagnostics_config(db),
                working_set,
                other,
            ),
        };
        if strict {
            crate::strict::validate_files(db, vfs, project_root, &analyzed)?;
        }
        let selecting = started.elapsed();
        let stats = crate::load::source_stats_with(db, &analyzed, Some(jar_stats), true);
        let policy = PrefetchPolicy::decide(
            !matches!(scope, CheckScope::WorkingSet),
            stats.bytes as u64,
            stats.jar_bytes,
        );

        // Group compilation views by their native path, sorting first by the
        // logical path for deterministic diff order. A literal backslash or
        // a lossy spelling must never merge distinct physical files.
        let mut by_logical: BTreeMap<_, Vec<FileId>> = BTreeMap::new();
        for &id in &analyzed {
            let abs = vfs.file_path(id);
            let rel = relativize(abs, project_root);
            by_logical
                .entry((vlie_core::logical_path(&rel), rel))
                .or_default()
                .push(id);
        }

        let formats = FormatConfigs::new(config_path)?;
        let mut fix_targets: Vec<FixpointTarget> = Vec::new();
        for ((_, relative), views) in &by_logical {
            if !options.include.is_empty() && !include_set.is_match(relative) {
                continue;
            }
            if !options.exclude.is_empty() && exclude_set.is_match(relative) {
                continue;
            }
            let Some(&first_id) = views.first() else {
                continue;
            };
            let Some(sf0) = db.lookup_file(first_id) else {
                continue;
            };
            let abs = vfs.file_path(first_id);
            let format_opts = vlied_format::options_or_default(&formats, abs, sf0.language(db));
            fix_targets.push(FixpointTarget {
                views: views.clone(),
                format: format_opts,
            });
        }

        let costs = store.as_ref().and_then(|store| {
            crate::StoreCosts::new(store.shared().clone())
                .inspect_err(|e| tracing::warn!("measured costs unavailable: {e}"))
                .ok()
        });

        // A trial edit owns its Salsa storage. A check with no edits reads
        // and reports from the warm workspace instead.
        let (fix_run, waited) = analyze_beside_prefetch(prefetch, policy, || {
            let analysis_started = std::time::Instant::now();
            if cancellation
                .as_ref()
                .is_some_and(|cancellation| cancellation.is_cancelled())
            {
                return (
                    Err(CheckError::Analysis(vlie_analysis::DriverError::Cancelled)),
                    analysis_started.elapsed(),
                );
            }
            let work = vlie_runtime::isolation::catch(std::panic::AssertUnwindSafe(|| {
                let mut draft = None;
                let fixpoint = run_fixpoint(
                    db,
                    &mut draft,
                    &fix_targets,
                    &FixpointOptions::default(),
                    analyzed_fixpoint_view,
                );

                let waves = Waves {
                    formats: formats.clone(),
                    actions: if options.dry_run {
                        None
                    } else {
                        vlied_edit_commands::diagnostic_actions::for_format(format)
                    },
                    size: Waves::CHECK_SIZE,
                    store: store.as_ref(),
                    costs: costs.as_ref(),
                    files: files_indexed,
                    memo_budget,
                    diet_trees,
                    ceiling: RebuildCeiling::CHECK,
                    text: None,
                    working_set,
                };
                let report_db = draft
                    .as_mut()
                    .map_or(&mut *db, |draft| draft.database_mut());
                let validated = if strict {
                    crate::strict::validate_files(report_db, vfs, project_root, &analyzed)
                } else {
                    Ok(())
                };
                let collected = validated.and_then(|()| {
                    collect_with_timings_sweeping(
                        report_db,
                        vfs,
                        project_root,
                        &analyzed,
                        jobs,
                        &waves,
                    )
                    .map_err(CheckError::from)
                });
                (fixpoint, collected)
            }));
            let outcome = match work {
                Ok((fixpoint, Ok(collected))) => Ok((fixpoint, collected)),
                Ok((_, Err(err))) => Err(err),
                Err(panic)
                    if vlie_lsp_protocol::cancellation::is_cancellation(panic.as_ref())
                        || vlie_runtime::cancellation::is_checkpoint(panic.as_ref()) =>
                {
                    Err(CheckError::Analysis(vlie_analysis::DriverError::Cancelled))
                }
                Err(panic) => std::panic::resume_unwind(panic),
            };
            (outcome, analysis_started.elapsed())
        });

        let (fix_result, analyzing) = fix_run;

        if cancellation
            .as_ref()
            .is_some_and(|cancellation| cancellation.is_cancelled())
        {
            return Err(vlie_analysis::DriverError::Cancelled.into());
        }

        let (fixpoint, (diagnostics, file_timings)) = match fix_result {
            Ok(result) => result,
            Err(err) => {
                return Err(err.into());
            }
        };

        let mut diff = String::new();
        if options.dry_run {
            for fixed in &fixpoint.changed_files {
                let abs = vfs.file_path(fixed.file);
                let rel = relativize(abs, project_root);
                let label = rel.to_string_lossy();
                vlied_format::write_unified_diff(
                    &mut diff,
                    &label,
                    &fixed.original_text,
                    &fixed.final_text,
                );
            }
        } else if !fixpoint.changed_files.is_empty() {
            let reader = vfs.disk_reader();
            let replacements = fixpoint
                .changed_files
                .iter()
                .map(|fixed| {
                    let path = PathBuf::from(vfs.file_path(fixed.file));
                    let encoding = reader.encoding_for(&path);
                    FileReplacement {
                        path,
                        expected_hash: fixed.original_hash,
                        new_text: fixed.final_text.to_string(),
                        encoding,
                    }
                })
                .collect();
            let batch = WriteBatch {
                replacements,
                ..WriteBatch::default()
            };
            let write_opts = WriteOptions {
                allow_dirty: options.allow_dirty,
                trust_config_dir: None,
            };
            crate::transaction::write_batch(project_root, &batch, &write_opts)
                .map_err(CheckFixError::Write)?;
            // Publish only the source text committed by the disk writer.
            let changes: Vec<_> = fixpoint
                .changed_files
                .iter()
                .flat_map(|fixed| {
                    vfs.ids_of(fixed.file).into_iter().map(|id| {
                        vlie_salsa::VfsChange::modify(
                            id,
                            fixed.final_text.clone(),
                            salsa::Durability::LOW,
                        )
                    })
                })
                .collect();
            vlie_salsa::apply_vfs_changes(db, &changes);
        }

        let analysis = selecting + analyzing;
        let stub_decode = vlie_library_index::stub_decode_elapsed().saturating_sub(decode_before);
        *delta_attached = false;
        vlie_library_index::flush_stub_cache();
        if was_delta_attached {
            db.gc_sweep();
            vlie_runtime::memory::purge();
        }

        let work =
            vlie_runtime::counters::delta(&work_before, &vlie_analysis::counters::work_counts());
        let checks = checks_since(&checks_before);
        let memos = measure.memos.then(|| vlie_salsa::memo_usage(db));

        Ok(CheckFixOutcome {
            check: CheckOutcome {
                files_indexed: files_indexed.len(),
                diagnostics,
                text_sources: editor_disk_sources,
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
            },
            fixed_count: fixpoint.fixed_count,
            files_changed: fixpoint.changed_files.len(),
            diff,
        })
    }
}
