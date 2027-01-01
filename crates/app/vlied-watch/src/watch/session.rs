// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The state `vlie check --watch` keeps between change batches: the
//! database, the change pipeline that owns the VFS, and what each analyzed
//! file last reported.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rustc_hash::FxHashSet;
use vlie_core::FileId;
use vlie_ide_diagnostic_reports::{
    CrossFileSurface, DiagnosticCache, Invalidation, file_cross_file_surface,
};
use vlie_salsa::{Db as _, DiagnosticsConfig, VlieDatabase};
use vlie_vfs::{
    ChangePipeline, FileDurability, PipelineSenders, SourceRootId, SourceRootRegistry,
    ValidatedChange,
};

use crate::scope::{ChangedSelection, select_changed_and_dependents};
use crate::{
    ChangedMode, CheckScopeReport, FileDiagnostic, Loaded, Reporter, WatchScope,
    compilation_reports_with_class_files, in_working_set_with, render_merged_files,
};

/// How many files one analysis wave holds, so Salsa's LRU eviction runs
/// between waves (REQ-9897), as `vlie check` does.
const CHECK_WAVE_SIZE: usize = 512;

/// What one change batch did to the watched workspace.
pub struct Batch {
    /// Sources whose reads failed during the membership reconciliation.
    pub unread: Vec<PathBuf>,
    /// The working-set files whose diagnostics may have changed.
    pub affected: Vec<FileId>,
    /// The files and views that left the workspace.
    pub removed: Vec<FileId>,
    /// Whether a working-set transition or reversion changes the report scope,
    /// even if no selected file remains.
    pub scope_changed: bool,
    /// Summary of scoped target selection or whole-workspace fallback.
    pub scope_report: Option<CheckScopeReport>,
}

/// The state a watch keeps between change batches.
pub struct WatchSession {
    db: VlieDatabase,
    pipeline: ChangePipeline,
    /// The directory the workspace was bootstrapped from, which discovery
    /// walks again when files arrive or leave.
    project_dir: PathBuf,
    project_root: PathBuf,
    working_set: vlie_workspace::WorkingSet,
    /// Which files every check covers (`--all`, `[PATHS...]`, `--file`, or
    /// changed files + dependents by default).
    watch_scope: WatchScope,
    /// Whether the most recent batch covered the whole working set, so a
    /// transition from a scoped batch into a whole-workspace fallback analyzes
    /// every working-set file rather than only modified files.
    last_batch_whole_workspace: bool,
    config: DiagnosticsConfig,
    jobs: vlie_analysis::Jobs,
    /// Retained per-file diagnostic reports and invalidation metadata shared
    /// with `vlied::Session` and `vlie-lsp`.
    reports: DiagnosticCache,
    /// Each working-set file's reported diagnostics from its last analysis,
    /// before views merge, so each compilation's `-Werror` judgment
    /// (REQ-6902) weighs every one of its files, whichever a batch analyzed.
    findings: BTreeMap<FileId, Vec<FileDiagnostic>>,
    /// The class files each analyzed file completes, for the same reason
    /// (ADR-0581).
    completed: vlie_analysis::CompletedClassFiles,
    /// The classpath prefetch, held so the initial analysis and later batches
    /// run beside it; dropping it would cancel the queue.
    _prefetch: Option<vlie_library_index::Prefetch>,
}

impl WatchSession {
    /// Start a watch on a loaded workspace and provide its event senders.
    pub fn new(
        loaded: Loaded,
        project_dir: &Path,
        scope: WatchScope,
    ) -> (Self, PipelineSenders) {
        let Loaded {
            db,
            vfs,
            project_root,
            working_set,
            source_roots,
            jobs,
            prefetch,
            ..
        } = loaded;
        let config = crate::installed_diagnostics_config(&db);
        let mut registry = SourceRootRegistry::new();
        for (idx, root) in source_roots.iter().enumerate() {
            registry.add(
                root.clone(),
                SourceRootId::new(idx as u32),
                FileDurability::Medium,
            );
        }
        let (pipeline, senders) = ChangePipeline::new(vfs, registry);
        let watch_scope = scope.canonicalized();
        let session = Self {
            db,
            pipeline,
            project_dir: project_dir.to_path_buf(),
            project_root,
            working_set,
            watch_scope,
            last_batch_whole_workspace: false,
            config,
            jobs,
            reports: DiagnosticCache::new(),
            findings: BTreeMap::new(),
            completed: vlie_analysis::CompletedClassFiles::new(),
            _prefetch: prefetch,
        };
        (session, senders)
    }

    /// The current database revision available for read-only inspection.
    pub fn database(&self) -> &VlieDatabase {
        &self.db
    }

    /// The watcher pipeline and its file identities.
    pub fn pipeline(&self) -> &ChangePipeline {
        &self.pipeline
    }

    /// Process one batch of the pending filesystem and editor events.
    pub fn process(&mut self) -> Vec<ValidatedChange> {
        self.pipeline.process()
    }

    /// Drain all currently available events, useful for offline callers
    /// that submit discrete batches instead of a continuously running loop.
    pub fn drain(&mut self) -> Vec<ValidatedChange> {
        self.pipeline.drain()
    }

    /// Directory from which workspace discovery starts.
    pub fn project_dir(&self) -> &Path {
        &self.project_dir
    }

    /// The retained per-file diagnostic reports of the current selection.
    pub fn findings(&self) -> impl Iterator<Item = (FileId, &[FileDiagnostic])> + '_ {
        self.findings.iter().map(|(&id, reported)| (id, reported.as_slice()))
    }

    /// Initial files to analyze when the watch starts, together with any scope
    /// summary or fallback reason.
    pub fn initial_targets(
        &mut self,
        files: &[FileId],
        synced: bool,
    ) -> (Vec<FileId>, Option<CheckScopeReport>) {
        if self.watch_scope != WatchScope::Changed {
            self.last_batch_whole_workspace = self.watch_scope == WatchScope::All;
            return (self.scope(files), None);
        }
        if synced {
            self.last_batch_whole_workspace = true;
            return (
                in_working_set_with(&self.db, &self.working_set, files),
                Some(CheckScopeReport::WholeWorkspaceFallback(
                    "project model was synced".to_owned(),
                )),
            );
        }
        match select_changed_and_dependents(
            &self.db,
            self.pipeline.vfs(),
            &self.project_dir,
            &self.working_set,
            files,
            self.config,
            ChangedMode::WorkingTree,
        ) {
            ChangedSelection::Scoped {
                files,
                changed_files,
                dependents,
            } => {
                self.last_batch_whole_workspace = false;
                (
                    files,
                    Some(CheckScopeReport::Changed {
                        changed_files,
                        dependents,
                    }),
                )
            }
            ChangedSelection::WholeWorkspace(reason) => {
                self.last_batch_whole_workspace = true;
                (
                    in_working_set_with(&self.db, &self.working_set, files),
                    Some(CheckScopeReport::WholeWorkspaceFallback(reason)),
                )
            }
        }
    }

    /// The files of `files` a check covers: the named `--file` or `[PATHS...]`
    /// when given, and otherwise the working set's files.
    pub fn scope(&self, files: &[FileId]) -> Vec<FileId> {
        match &self.watch_scope {
            WatchScope::File(only) => {
                let vfs = self.pipeline.vfs();
                files
                    .iter()
                    .copied()
                    .filter(|&id| vfs.file_path(id) == *only)
                    .collect()
            }
            WatchScope::Paths(paths) => crate::scope::path_targets(
                &self.db,
                self.pipeline.vfs(),
                &self.working_set,
                files,
                self.config,
                paths,
            ),
            WatchScope::All | WatchScope::Changed => {
                in_working_set_with(&self.db, &self.working_set, files)
            }
        }
    }

    /// Verify the selected files in the watch's current revision.
    pub fn validate_structure(
        &self,
        files: &[FileId],
        interrupted: &dyn Fn() -> bool,
    ) -> Result<bool, crate::CheckError> {
        crate::strict::validate_files_until(
            &self.db,
            self.pipeline.vfs(),
            &self.project_root,
            files,
            interrupted,
        )
    }

    /// Analyze `files` in waves, keep what each reports, and return their
    /// diagnostics merged across views, followed by every compilation's own
    /// diagnostics over everything kept. Returns `Ok(None)` when
    /// `interrupted` answers `true` between waves. A canceled analysis wave
    /// returns [`vlie_analysis::DriverError::Cancelled`].
    pub fn check(
        &mut self,
        files: &[FileId],
        interrupted: &dyn Fn() -> bool,
    ) -> Result<Option<Vec<FileDiagnostic>>, vlie_analysis::DriverError> {
        self.check_with(files, interrupted, |db, units, jobs| {
            vlie_analysis::diagnostics_for(db, units, &vlie_analysis::Schedule::LongestFirst, jobs)
        })
    }

    /// Analyze batches with a caller-provided analysis driver and retain
    /// its reports under the same watch invalidation rules as `check`.
    ///
    /// # Errors
    /// Returns an error when the supplied analysis driver fails.
    pub fn check_with(
        &mut self,
        files: &[FileId],
        interrupted: &dyn Fn() -> bool,
        analyze: impl Fn(
            &VlieDatabase,
            &[vlie_salsa::SourceFile],
            vlie_analysis::Jobs,
        ) -> vlie_analysis::BatchResult,
    ) -> Result<Option<Vec<FileDiagnostic>>, vlie_analysis::DriverError> {
        for wave in files.chunks(CHECK_WAVE_SIZE) {
            if interrupted() {
                return Ok(None);
            }
            let units: Vec<_> = wave
                .iter()
                .filter_map(|&id| self.db.lookup_file(id))
                .collect();
            // Cancellation fails the wave. Recovered stage panics are
            // returned as partial file reports.
            let reports = analyze(&self.db, &units, self.jobs)?;
            let reporter = Reporter {
                actions: None,
                db: &self.db,
                vfs: self.pipeline.vfs(),
                project_root: &self.project_root,
                config: self.config,
                formats: &vlie_sync_dispatch::FormatConfigs::default(),
            };
            let level = self.db.availability();
            for report in &reports {
                let id = report.unit.file_id(&self.db);
                if report.partial || report.capped {
                    self.completed.forget_file(id);
                } else {
                    self.completed.record_report(&self.db, report);
                }
                self.reports.insert_report(&self.db, report, level);
                let mut reported = Vec::new();
                reporter.append(report, &mut reported);
                self.findings
                    .insert(id, reported.into_iter().map(|(_, d)| d).collect());
            }
            self.db.gc_sweep();
        }

        let analyzed: Vec<(FileId, FileDiagnostic)> = files
            .iter()
            .flat_map(|&id| {
                self.findings
                    .get(&id)
                    .into_iter()
                    .flatten()
                    .map(move |d| (id, d.clone()))
            })
            .collect();
        let class_files = self.completed.diagnostics(&self.db);
        let compilation = compilation_reports_with_class_files(
            &self.db,
            &self.project_root,
            self.findings()
                .flat_map(|(id, reported)| reported.iter().map(move |d| (id, d))),
            class_files,
            None,
            &self.working_set,
        );
        let mut diagnostics = render_merged_files(&self.db, self.pipeline.vfs(), analyzed);
        diagnostics.extend(compilation);
        Ok(Some(diagnostics))
    }

    /// Apply one validated batch and say which working-set files it affects.
    ///
    /// Files are classified by whether the workspace held them before the
    /// batch, whatever event reported them, so a delete-and-recreate of an
    /// indexed file is a modification, and a batch that adds or removes a
    /// file reconciles the workspace's membership with a discovery of the
    /// project, as a fresh load would give it. When the batch only modifies
    /// files and every one keeps its [`CrossFileSurface`] (its declaration
    /// hash, including Javadoc `@deprecated` tags and Kotlin expression
    /// bodies, plus Kotlin `contract { ... }` effects), only the modified
    /// files, their views, cached files whose diagnostics hold a `related`
    /// location pointing into a modified file, and cached files with a
    /// `J06010` source-path miss are affected; otherwise every file of the
    /// working set is, so cross-file dependents check again while Salsa
    /// memoization skips the files nothing changed for.
    pub fn apply(&mut self, changes: Vec<ValidatedChange>) -> Batch {
        let vfs = self.pipeline.vfs();
        let mut seen = FxHashSet::default();
        let before: Vec<(FileId, CrossFileSurface)> = changes
            .iter()
            .flat_map(|change| vfs.ids_of(vfs.file_of(change.file)))
            .filter(|&file| seen.insert(file))
            .filter_map(|file| {
                let surface = self.reports.surface_of(file).cloned().or_else(|| {
                    let sf = self.db.lookup_file(file)?;
                    Some(file_cross_file_surface(&self.db, sf))
                })?;
                Some((file, surface))
            })
            .collect();

        let summary = vlie_workspace::apply_watch_changes(
            &mut self.db,
            self.pipeline.vfs_mut(),
            std::slice::from_ref(&self.project_dir),
            changes,
        );
        for &id in summary.removed.iter().chain(&summary.rejected) {
            self.reports.remove(id);
            self.findings.remove(&id);
            self.completed.forget_file(id);
        }

        let surface_changed = before.iter().any(|&(file, ref surface)| {
            self.db
                .lookup_file(file)
                .map(|sf| file_cross_file_surface(&self.db, sf))
                .as_ref()
                != Some(surface)
        });
        let workspace_files = self
            .db
            .workspace()
            .map(|w| w.files(&self.db).to_vec())
            .unwrap_or_default();

        // Refresh the active working set once per watch pass so source
        // selection and compilation-level reporting always agree (`REQ-9907`).
        let next_working_set = crate::working_set_of(&self.project_dir);
        let working_set_changed = next_working_set != self.working_set;
        if working_set_changed {
            self.working_set = next_working_set;
            let allowed: FxHashSet<FileId> = self.scope(&workspace_files).into_iter().collect();
            let dropped: Vec<FileId> = self
                .findings
                .keys()
                .copied()
                .filter(|id| !allowed.contains(id))
                .collect();
            self.reports.retain(|id| allowed.contains(&id));
            for id in dropped {
                self.findings.remove(&id);
                self.completed.forget_file(id);
            }
        }

        let invalidation = self.reports.invalidate_after_batch(
            &summary.modified,
            working_set_changed || summary.changed_membership() || surface_changed,
        );
        match &invalidation {
            Invalidation::All => self.completed.clear(),
            Invalidation::Files(invalidated) => {
                for &id in invalidated {
                    self.completed.forget_file(id);
                }
            }
        }
        if self.watch_scope == WatchScope::Changed {
            match select_changed_and_dependents(
                &self.db,
                self.pipeline.vfs(),
                &self.project_dir,
                &self.working_set,
                &workspace_files,
                self.config,
                ChangedMode::WorkingTree,
            ) {
                ChangedSelection::Scoped {
                    files,
                    changed_files,
                    dependents,
                } => {
                    self.last_batch_whole_workspace = false;
                    let kept: FxHashSet<FileId> = files.iter().copied().collect();
                    let had_findings = !self.findings.is_empty();
                    let dropped: Vec<FileId> = self
                        .findings
                        .keys()
                        .copied()
                        .filter(|id| !kept.contains(id))
                        .collect();
                    self.reports.retain(|id| kept.contains(&id));
                    for id in dropped {
                        self.findings.remove(&id);
                        self.completed.forget_file(id);
                    }
                    return Batch {
                        unread: summary.unread,
                        scope_changed: working_set_changed
                            || (files.is_empty() && had_findings && !summary.modified.is_empty()),
                        affected: files,
                        removed: summary.removed,
                        scope_report: Some(CheckScopeReport::Changed {
                            changed_files,
                            dependents,
                        }),
                    };
                }
                ChangedSelection::WholeWorkspace(reason) => {
                    let transitioning_to_whole = !self.last_batch_whole_workspace;
                    self.last_batch_whole_workspace = true;
                    let affected = match &invalidation {
                        Invalidation::Files(invalidated) if !transitioning_to_whole => {
                            self.scope(invalidated)
                        }
                        _ => self.scope(&workspace_files),
                    };
                    return Batch {
                        unread: summary.unread,
                        affected,
                        removed: summary.removed,
                        scope_changed: working_set_changed,
                        scope_report: Some(CheckScopeReport::WholeWorkspaceFallback(reason)),
                    };
                }
            }
        }

        let affected = match &invalidation {
            Invalidation::Files(invalidated) => self.scope(invalidated),
            Invalidation::All => self.scope(&workspace_files),
        };
        Batch {
            unread: summary.unread,
            affected,
            removed: summary.removed,
            scope_changed: working_set_changed,
            scope_report: None,
        }
    }
}
