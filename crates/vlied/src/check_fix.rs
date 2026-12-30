// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie check --fix` (`SPC-0750`, `SPC-0370`, `REQ-8881`, `REQ-8882`,
//! `REQ-8883`): apply safe quick fixes to a fixpoint over in-memory overlays,
//! preview as a unified diff under `--dry-run`, or write atomically through
//! `vlie-workspace`.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::PathBuf;
use std::sync::Arc;

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use vlie::cli::OutputFormat;
use vlie_common::{FileId, Severity};
use vlie_project::FormatConfigs;
use vlie_service::diagnostics::reported_severity;
use vlie_service::fixes::{
    AnalyzedDiagnostics, FixpointOptions, FixpointTarget, run_fixpoint, set_overlay,
};
use vlie_vfs::Vfs;
use vlie_workspace::write::{FileReplacement, WriteBatch, WriteError, WriteOptions};

use crate::{
    CheckError, CheckOutcome, CheckReporting, CheckRequest, CheckScope, CheckTimings, Loaded,
    PrefetchPolicy, RebuildCeiling, Sources, Waves, WorkspaceSession, analyze_beside_prefetch,
    check_snapshot, checks_since, collect_with_timings_sweeping, fmt as fmt_cli,
    installed_diagnostics_config, relativize, workspace_session,
};

/// Options controlling `vlie check --fix`.
#[derive(Copy, Clone, Debug)]
pub struct CheckFixOptions<'a> {
    /// Preview edits as a unified diff without writing files; exit 1 when any
    /// fix would apply.
    pub dry_run: bool,
    /// Workspace-relative include globs (empty means all target files).
    pub include: &'a [String],
    /// Workspace-relative exclude globs.
    pub exclude: &'a [String],
    /// Allow writing to files with uncommitted changes or outside version control.
    pub allow_dirty: bool,
}

/// Outcome of [`WorkspaceSession::check_fix`].
pub struct CheckFixOutcome {
    /// Remaining diagnostics and check metadata after the fixpoint loop.
    pub check: CheckOutcome,
    /// Total number of diagnostics resolved across all fixpoint passes.
    pub fixed_count: usize,
    /// Number of files modified (or that would be modified under `--dry-run`).
    pub files_changed: usize,
    /// Unified diff of proposed edits when `dry_run` is true (empty otherwise).
    pub diff: String,
}

/// Rendered stdout payload, omitted-diagnostic notice, and exit status for
/// `vlie check --fix`.
pub struct RenderedFixOutput {
    /// Text to write to stdout or `--output`.
    pub payload: String,
    /// Optional stderr notice when `--limit` cut remaining diagnostics.
    pub omitted: Option<crate::output::limit::Omitted>,
    /// Whether the command should exit `1`.
    pub failed: bool,
}

/// Format the stderr summary line for `vlie check --fix` (`REQ-8883`).
#[must_use]
pub fn summary_line(dry_run: bool, fixed_count: usize, remaining_count: usize) -> String {
    if dry_run {
        format!("Would fix {fixed_count} diagnostic(s), {remaining_count} remaining.")
    } else {
        format!("Fixed {fixed_count} diagnostic(s), {remaining_count} remaining.")
    }
}

/// Render stdout payload and compute exit status for `vlie check --fix`.
#[expect(
    clippy::too_many_arguments,
    reason = "shares the exact formatting parameters of render_check"
)]
pub fn render_fix_output(
    outcome: &mut CheckOutcome,
    fixed_count: usize,
    diff: String,
    dry_run: bool,
    threshold: Severity,
    limit: Option<std::num::NonZeroUsize>,
    format: OutputFormat,
    color: bool,
    project_dir: Option<&std::path::Path>,
) -> RenderedFixOutput {
    let remaining_fails = outcome.diagnostics.iter().any(|d| d.severity <= threshold);
    if dry_run {
        return RenderedFixOutput {
            payload: diff,
            omitted: None,
            failed: remaining_fails || fixed_count > 0,
        };
    }
    if outcome.diagnostics.is_empty()
        && outcome.skipped_extensions.is_empty()
        && outcome.text_sources.is_empty()
    {
        return RenderedFixOutput {
            payload: String::new(),
            omitted: None,
            failed: false,
        };
    }
    let omitted = crate::output::limit::cut(&mut outcome.diagnostics, limit);
    let payload = crate::output::render_check_in_project(
        format,
        &outcome.diagnostics,
        color,
        vlie::version(),
        &outcome.skipped_extensions,
        &outcome.text_sources,
        project_dir,
    );
    RenderedFixOutput {
        payload,
        omitted,
        failed: remaining_fails,
    }
}

/// Errors returned by [`WorkspaceSession::check_fix`].
#[derive(Debug, thiserror::Error)]
pub enum CheckFixError {
    /// Underlying check or configuration failure.
    #[error(transparent)]
    Check(#[from] CheckError),
    /// Invalid `--include` or `--exclude` glob pattern.
    #[error("invalid glob pattern '{pattern}': {source}")]
    InvalidGlob {
        /// The offending glob string.
        pattern: String,
        /// Underlying globset parse error.
        #[source]
        source: globset::Error,
    },
    /// Shared atomic writer refused or failed to write changed files.
    #[error(transparent)]
    Write(#[from] WriteError),
}

impl From<vlie_project::ConfigError> for CheckFixError {
    fn from(err: vlie_project::ConfigError) -> Self {
        Self::Check(CheckError::Config(err))
    }
}

impl From<vlie_analysis::DriverError> for CheckFixError {
    fn from(err: vlie_analysis::DriverError) -> Self {
        Self::Check(err.into())
    }
}

impl From<crate::LoadConfigError> for CheckFixError {
    fn from(err: crate::LoadConfigError) -> Self {
        Self::Check(err.into())
    }
}

fn compile_globs(patterns: &[String]) -> Result<GlobSet, CheckFixError> {
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        let glob = GlobBuilder::new(pattern)
            .literal_separator(true)
            .build()
            .map_err(|source| CheckFixError::InvalidGlob {
                pattern: pattern.clone(),
                source,
            })?;
        builder.add(glob);
    }
    builder
        .build()
        .map_err(|source| CheckFixError::InvalidGlob {
            pattern: patterns.join(", "),
            source,
        })
}

impl WorkspaceSession {
    /// Run `vlie check --fix` against this workspace session (`REQ-8881`,
    /// `REQ-8882`, `REQ-8883`).
    ///
    /// Always operates on saved disk files; when an editor session is attached
    /// with unsaved buffers under `project_dir`, those paths are recorded with
    /// `TextSource::Disk` provenance. Restores all in-memory overlays in the
    /// retained session on `--dry-run`, error, cancellation, or unwind.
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
        let editor_disk_sources: Vec<(PathBuf, vlie_lsp::session::TextSource)> =
            if let Some(editor) = &self.editor {
                let root = Vfs::canonical_path(project_dir);
                editor
                    .unsaved_paths()
                    .into_iter()
                    .filter(|path| path.starts_with(&root))
                    .map(|path| {
                        (
                            relativize(&path, &root),
                            vlie_lsp::session::TextSource::Disk,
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

        let decode_before = vlie_stubs::stub_decode_elapsed();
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

        // Group analyzed views by logical VFS file, sorted by relative path
        // for deterministic processing and diff ordering.
        let mut by_logical: BTreeMap<String, Vec<FileId>> = BTreeMap::new();
        for &id in &analyzed {
            let abs = vfs.file_path(id);
            let rel = relativize(abs, project_root);
            let norm = rel.to_string_lossy().replace('\\', "/");
            by_logical.entry(norm).or_default().push(id);
        }

        let formats = FormatConfigs::new(config_path)?;
        let mut fix_targets: Vec<FixpointTarget> = Vec::new();
        let mut originals: Vec<(Vec<FileId>, Arc<str>)> = Vec::new();
        for (norm_rel, views) in &by_logical {
            if !options.include.is_empty() && !include_set.is_match(norm_rel) {
                continue;
            }
            if !options.exclude.is_empty() && exclude_set.is_match(norm_rel) {
                continue;
            }
            let Some(&first_id) = views.first() else {
                continue;
            };
            let Some(sf0) = db.lookup_file(first_id) else {
                continue;
            };
            let abs = vfs.file_path(first_id);
            let format_opts = fmt_cli::options_or_default(&formats, abs, sf0.language(db));
            originals.push((views.clone(), sf0.content(db).clone()));
            fix_targets.push(FixpointTarget {
                views: views.clone(),
                format: format_opts,
            });
        }

        let costs = store.as_ref().and_then(|store| {
            vlie_analysis::StoreCosts::new(store.shared().clone())
                .inspect_err(|e| tracing::warn!("measured costs unavailable: {e}"))
                .ok()
        });

        // Wrap overlay mutation and collection in catch_unwind so cancellation
        // or any unexpected panic restores every modified overlay in a retained
        // WorkspaceSession before unwinding.
        let run_result = catch_unwind(AssertUnwindSafe(|| {
            analyze_beside_prefetch(prefetch, policy, || {
                let analysis_started = std::time::Instant::now();
                let fixpoint = run_fixpoint(
                    db,
                    &fix_targets,
                    &FixpointOptions::default(),
                    |db, file_id| {
                        let Some(sf) = db.lookup_file(file_id) else {
                            return AnalyzedDiagnostics::default();
                        };
                        let report = vlie_analysis::compute_file_diagnostics(
                            db,
                            sf,
                            vlie_salsa::AvailabilityLevel::FullSemantic,
                        );
                        let origin = vlie_salsa::source_origin(db, file_id);
                        let config = installed_diagnostics_config(db).for_file(db, file_id);
                        let diagnostics = report
                            .diagnostics
                            .iter()
                            .filter_map(|d| {
                                let base = vlie_salsa::diagnostic_level(db, file_id, d.kind);
                                let sev =
                                    reported_severity(db, Some(&config), d.kind, base, origin)?;
                                Some((d.clone(), sev))
                            })
                            .collect();
                        AnalyzedDiagnostics {
                            diagnostics,
                            partial: report.partial,
                        }
                    },
                );

                let waves = Waves {
                    formats: formats.clone(),
                    fixes: !options.dry_run && crate::check::computes_fixes(format),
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
                let validated = if strict {
                    crate::strict::validate_files(db, vfs, project_root, &analyzed)
                } else {
                    Ok(())
                };
                let collected = validated.and_then(|()| {
                    collect_with_timings_sweeping(db, vfs, project_root, &analyzed, jobs, &waves)
                        .map_err(CheckError::from)
                });
                (fixpoint, collected, analysis_started.elapsed())
            })
        }));

        let (fix_run, waited) = match run_result {
            Ok(pair) => pair,
            Err(payload) => {
                restore_originals(db, &originals);
                resume_unwind(payload);
            }
        };

        let (fixpoint, collected, analyzing) = fix_run;

        if cancellation
            .as_ref()
            .is_some_and(|cancellation| cancellation.is_cancelled())
        {
            restore_originals(db, &originals);
            return Err(vlie_analysis::DriverError::Cancelled.into());
        }

        let (diagnostics, file_timings) = match collected {
            Ok(result) => result,
            Err(err) => {
                restore_originals(db, &originals);
                return Err(err.into());
            }
        };

        let mut diff = String::new();
        if options.dry_run {
            for fixed in &fixpoint.changed_files {
                let abs = vfs.file_path(fixed.file);
                let rel = relativize(abs, project_root);
                let label = rel.to_string_lossy();
                fmt_cli::write_unified_diff(
                    &mut diff,
                    &label,
                    &fixed.original_text,
                    &fixed.final_text,
                );
            }
            // Restore retained session overlays since nothing was written to disk.
            restore_originals(db, &originals);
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
            if let Err(err) = crate::transaction::write_batch(project_root, &batch, &write_opts) {
                restore_originals(db, &originals);
                return Err(CheckFixError::Write(err));
            }
        }

        let analysis = selecting + analyzing;
        let stub_decode = vlie_stubs::stub_decode_elapsed().saturating_sub(decode_before);
        *delta_attached = false;
        vlie_stubs::flush_stub_cache();
        if was_delta_attached {
            db.gc_sweep();
            vlie_common::memory::purge();
        }

        let work =
            vlie_common::counters::delta(&work_before, &vlie_analysis::counters::work_counts());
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

fn restore_originals(db: &mut vlie_salsa::VlieDatabase, originals: &[(Vec<FileId>, Arc<str>)]) {
    for (views, original_text) in originals {
        let changed = views
            .first()
            .and_then(|&id| db.lookup_file(id))
            .is_some_and(|sf| sf.content(db) != original_text);
        if changed {
            set_overlay(db, views, original_text);
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_common::ContentHash;

    use super::*;
    use crate::Measure;

    /// A check with fixes keeps its baseline and restores its overlays even
    /// when the final diagnostic collection rebuilds the database.
    #[test]
    fn dry_run_reports_and_restores_overlays_after_rebuild() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        let original = "import p.Unused;\nclass C0 {}\n";
        std::fs::write(root.join("C0.java"), original).unwrap();
        std::fs::create_dir(root.join("p")).unwrap();
        std::fs::write(
            root.join("p/Unused.java"),
            "package p; public class Unused {}",
        )
        .unwrap();
        for i in 1..Waves::CHECK_SIZE.get() {
            std::fs::write(root.join(format!("C{i}.kt")), format!("class C{i}")).unwrap();
        }

        let mut session = WorkspaceSession::retained();
        let baseline = Arc::new(vlie_salsa::Baseline::new(root, root));
        session.set_baseline_override(Some(baseline.clone()));
        let prepared = session
            .prepare(root, None, Some(2), None, Sources::Project, &mut |_| {})
            .unwrap();
        let loaded = prepared.loaded;
        loaded.store = None;
        let file = loaded.vfs.lookup(&root.join("C0.java")).unwrap();
        for i in 0..=u32::try_from(RebuildCeiling::CHECK.structs).unwrap() {
            vlie_salsa::ScopeId::new(&loaded.db, file, vec![i].into_boxed_slice());
        }

        let dry = session
            .check_fix(
                CheckRequest {
                    project_dir: root,
                    config_path: None,
                    jobs_flag: Some(2),
                    scope: CheckScope::WorkingSet,
                    min_severity: None,
                    reporting: CheckReporting {
                        strict: false,
                        measure: Measure::default(),
                        format: OutputFormat::Compact,
                    },
                },
                CheckFixOptions {
                    dry_run: true,
                    include: &["C0.java".into()],
                    exclude: &[],
                    allow_dirty: false,
                },
                |_| {},
            )
            .unwrap();
        assert!(dry.check.timings.warm);
        assert_eq!(dry.check.file_timings.len(), Waves::CHECK_SIZE.get() + 1);
        assert_eq!(dry.check.baseline, Some(baseline));
        assert_eq!(dry.fixed_count, 1);
        assert!(dry.diff.contains("-import p.Unused;"));
        let loaded = session.loaded().unwrap();
        let source = loaded.db.lookup_file(file).unwrap();
        assert_eq!(source.content(&loaded.db).as_ref(), original);
        assert_eq!(source.content_hash(&loaded.db), ContentHash::of(original));
        assert_eq!(
            std::fs::read_to_string(root.join("C0.java")).unwrap(),
            original,
        );
        assert!(
            loaded
                .files_indexed
                .iter()
                .filter(|&&id| id != file)
                .all(|&id| {
                    loaded
                        .db
                        .lookup_file(id)
                        .unwrap()
                        .persisted(&loaded.db)
                        .is_some()
                }),
            "the final check must have carried the unchanged item trees across a rebuild"
        );
    }

    /// A retained `WorkspaceSession` restores all in-memory overlays and
    /// content hashes on `--dry-run` and on write failure (refusal without
    /// `--allow-dirty`).
    #[test]
    fn retained_session_restores_overlays_on_dry_run_and_write_error() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        let model = serde_json::json!({
            "version": 2,
            "modules": [{
                "id": ":app",
                "path": ".",
                "source_roots": [{"path": ".", "kind": "source", "language": "java"}],
                "dependencies": []
            }]
        });
        std::fs::create_dir_all(root.join(".vlie")).unwrap();
        std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
        std::fs::create_dir_all(root.join("p")).unwrap();
        std::fs::write(
            root.join("p/Unused.java"),
            "package p;\npublic class Unused {}\n",
        )
        .unwrap();
        let target_path = root.join("A.java");
        let original = "import p.Unused;\nclass A {}\n";
        std::fs::write(&target_path, original).unwrap();

        let mut session = WorkspaceSession::default();
        let request = CheckRequest {
            project_dir: root,
            config_path: None,
            jobs_flag: Some(1),
            scope: CheckScope::WorkingSet,
            min_severity: None,
            reporting: CheckReporting {
                strict: false,
                measure: Measure::default(),
                format: OutputFormat::Text,
            },
        };

        // 1. Dry-run finds a fix, emits diff, and restores DB overlay.
        let dry = session
            .check_fix(
                request,
                CheckFixOptions {
                    dry_run: true,
                    include: &[],
                    exclude: &[],
                    allow_dirty: false,
                },
                |_| {},
            )
            .expect("dry-run succeeds");
        assert_eq!(dry.fixed_count, 1);
        assert!(dry.diff.contains("-import p.Unused;"));
        let unused_src = "package p;\npublic class Unused {}\n";
        assert_eq!(
            dry.check.stats.bytes,
            original.len() + unused_src.len(),
            "check --fix stats must reflect the pre-fix source bytes"
        );
        assert_eq!(
            dry.check.stats.lines,
            original.lines().count() + unused_src.lines().count(),
            "check --fix stats must reflect the pre-fix source line count, not post-fix timings"
        );
        let loaded = session.loaded().expect("session remains loaded");
        let file_id = loaded
            .vfs
            .lookup(&Vfs::canonical_path(&target_path))
            .expect("file indexed");
        let sf = loaded.db.lookup_file(file_id).unwrap();
        assert_eq!(sf.content(&loaded.db).as_ref(), original);
        assert_eq!(sf.content_hash(&loaded.db), ContentHash::of(original));

        // 2. Write refusal without `--allow-dirty` in non-git dir restores DB overlay.
        let err = session
            .check_fix(
                request,
                CheckFixOptions {
                    dry_run: false,
                    include: &[],
                    exclude: &[],
                    allow_dirty: false,
                },
                |_| {},
            )
            .err()
            .expect("expected dirty/non-git write refusal");
        assert!(matches!(err, CheckFixError::Write(_)));
        let loaded = session.loaded().expect("session remains loaded");
        let sf = loaded.db.lookup_file(file_id).unwrap();
        assert_eq!(sf.content(&loaded.db).as_ref(), original);
        assert_eq!(sf.content_hash(&loaded.db), ContentHash::of(original));
    }
}
