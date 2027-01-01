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
    ValidatedChange, Vfs,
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
pub(super) struct Batch {
    /// Sources whose reads failed during the membership reconciliation.
    pub(super) unread: Vec<PathBuf>,
    /// The working-set files whose diagnostics may have changed.
    pub(super) affected: Vec<FileId>,
    /// The files and views that left the workspace.
    pub(super) removed: Vec<FileId>,
    /// Whether a working-set transition or reversion changes the report scope,
    /// even if no selected file remains.
    pub(super) scope_changed: bool,
    /// Summary of scoped target selection or whole-workspace fallback.
    pub(super) scope_report: Option<CheckScopeReport>,
}

/// The state a watch keeps between change batches.
pub(super) struct WatchSession {
    pub(super) db: VlieDatabase,
    pub(super) pipeline: ChangePipeline,
    /// The directory the workspace was bootstrapped from, which discovery
    /// walks again when files arrive or leave.
    pub(super) project_dir: PathBuf,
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

/// `path` as the VFS keys the file: absolute, with its longest existing
/// ancestor canonicalized, so a target that is created after the watch starts,
/// or named relative to the current directory, still matches.
fn canonical_target(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    Vfs::canonical_path(&absolute)
}

impl WatchSession {
    pub(super) fn new(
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
        let watch_scope = match scope {
            WatchScope::Changed => WatchScope::Changed,
            WatchScope::All => WatchScope::All,
            WatchScope::Paths(paths) => {
                WatchScope::Paths(paths.iter().map(|p| canonical_target(p)).collect())
            }
            WatchScope::File(only) => WatchScope::File(canonical_target(&only)),
        };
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

    /// Initial files to analyze when the watch starts, together with any scope
    /// summary or fallback reason.
    pub(super) fn initial_targets(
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
    pub(super) fn scope(&self, files: &[FileId]) -> Vec<FileId> {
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
    pub(super) fn validate_structure(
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
    pub(super) fn check(
        &mut self,
        files: &[FileId],
        interrupted: &dyn Fn() -> bool,
    ) -> Result<Option<Vec<FileDiagnostic>>, vlie_analysis::DriverError> {
        self.check_with(files, interrupted, |db, units, jobs| {
            vlie_analysis::diagnostics_for(db, units, &vlie_analysis::Schedule::LongestFirst, jobs)
        })
    }

    fn check_with(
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
                fixes: false,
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
            self.findings
                .iter()
                .flat_map(|(&id, reported)| reported.iter().map(move |d| (id, d))),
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
    pub(super) fn apply(&mut self, changes: Vec<ValidatedChange>) -> Batch {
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

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use vlie_diagnostics::{DiagnosticKind, Severity};
    use vlie_vfs::{BackgroundScanner, ChangeEvent, ChangeKind, RawFileEvent, ScanTrigger, Vfs};

    use super::*;
    use crate::load;

    fn start(root: &Path) -> (WatchSession, PipelineSenders, Vec<FileId>) {
        start_scoped(root, None)
    }

    fn start_scoped(
        root: &Path,
        only: Option<&Path>,
    ) -> (WatchSession, PipelineSenders, Vec<FileId>) {
        let (loaded, _) = load(root, None, Some(1), None, &mut |_| {}).unwrap();
        let indexed = loaded.files_indexed.clone();
        let scope = only.map_or(WatchScope::All, |p| WatchScope::File(p.to_path_buf()));
        let (session, senders) = WatchSession::new(loaded, root, scope);
        let files = session.scope(&indexed);
        (session, senders, files)
    }

    fn configure(root: &Path, source: &str) {
        let model = serde_json::json!({"version": 2, "modules": [{"id": ":app", "path": ".", "source_roots": [{"path": source, "kind": "source", "language": "java"}], "dependencies": []}]});
        write(root, ".vlie/project.json", &model.to_string());
    }

    fn check(session: &mut WatchSession, files: &[FileId]) -> Vec<FileDiagnostic> {
        session.check(files, &|| false).unwrap().unwrap()
    }

    #[test]
    fn strict_check_watch_validates_selected_files() {
        let tmp = tempfile::TempDir::new().unwrap();
        configure(tmp.path(), ".");
        write(
            tmp.path(),
            "Sample.java",
            "class Sample { int f() { return 1; } }",
        );
        let (mut session, _, files) = start(tmp.path());
        assert_eq!(files.len(), 1);
        assert!(!session.validate_structure(&files, &|| true).unwrap());
        assert!(session.validate_structure(&files, &|| false).unwrap());
        assert!(check(&mut session, &files).is_empty());
    }

    #[test]
    fn watch_batch_marks_partial_findings_in_json_until_analysis_recovers() {
        let tmp = tempfile::TempDir::new().unwrap();
        configure(tmp.path(), ".");
        write(
            tmp.path(),
            "A.java",
            "import java.util.List;\n\nclass A {}\n",
        );
        let (mut session, _, files) = start(tmp.path());
        let findings = session
            .check_with(&files, &|| false, |_, units, _| {
                let [unit] = units else {
                    panic!("expected one analysis unit")
                };
                let range = rowan::TextRange::up_to(22.into());
                Ok(vec![vlie_analysis::UnitReport {
                    unit: *unit,
                    diagnostics: [
                        vlie_diagnostics::Diagnostic::new(DiagnosticKind::UnusedImport, range),
                        vlie_diagnostics::Diagnostic::new(DiagnosticKind::JInternalError, range),
                    ]
                    .into(),
                    partial: true,
                    capped: false,
                    elapsed: Duration::ZERO,
                }])
            })
            .unwrap()
            .unwrap();
        assert_eq!(findings.len(), 2);
        assert_eq!(findings[0].diagnostic.code(), "J50001");
        assert_eq!(findings[1].diagnostic.code(), "J90001");
        let json = crate::output::format_json(&findings);
        for line in json.lines() {
            let item: serde_json::Value = serde_json::from_str(line).unwrap();
            assert!(
                item["message"]
                    .as_str()
                    .unwrap()
                    .ends_with("[partial analysis]")
            );
            assert_eq!(item["codeActions"], serde_json::json!([]));
        }
        let recovered = check(&mut session, &files);
        assert!(recovered.iter().all(|d| !d.partial));
        assert!(
            recovered
                .iter()
                .all(|d| d.diagnostic.kind != DiagnosticKind::JInternalError)
        );
    }

    /// REQ-9801: a watch computes no fixes, so each batch of `json` and
    /// `agent` carries an empty list for a diagnostic that has one.
    #[test]
    fn watch_batches_carry_no_fixes_in_json_or_agent() {
        let tmp = tempfile::TempDir::new().unwrap();
        configure(tmp.path(), ".");
        write(
            tmp.path(),
            "p/Helper.java",
            "package p;\npublic class Helper {}\n",
        );
        let path = write(tmp.path(), "A.java", "import p.Helper;\nclass A {}\n");
        let (mut session, _, files) = start(tmp.path());
        let assert_no_fixes = |findings: &[FileDiagnostic]| {
            assert!(findings.iter().all(|d| !d.partial));
            for rendered in [
                crate::output::format_json(findings),
                crate::agent::format_agent(findings),
            ] {
                let items: Vec<serde_json::Value> = rendered
                    .lines()
                    .map(|line| serde_json::from_str(line).unwrap())
                    .collect();
                assert_eq!(items.len(), 1, "{rendered}");
                assert_eq!(items[0]["code"], "J50001");
                assert_eq!(items[0]["codeActions"], serde_json::json!([]));
            }
        };
        assert_no_fixes(&check(&mut session, &files));
        let batch = edit(&mut session, &path, "import p.Helper;\n\nclass A {}\n");
        assert_no_fixes(&check(&mut session, &batch.affected));
    }

    fn write(root: &Path, name: &str, text: &str) -> PathBuf {
        let path = root.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, text).unwrap();
        Vfs::canonical_path(&path)
    }

    fn submit(session: &WatchSession, path: &Path, kind: ChangeKind) {
        session.pipeline.submit(ChangeEvent::Disk(RawFileEvent {
            path: path.to_path_buf(),
            kind,
        }));
    }

    /// Rewrite `path` and apply the batch its modification makes.
    fn edit(session: &mut WatchSession, path: &Path, text: &str) -> Batch {
        std::fs::write(path, text).unwrap();
        submit(session, path, ChangeKind::Modified);
        let changes = session.pipeline.drain();
        session.apply(changes)
    }

    fn id_of(session: &WatchSession, path: &Path) -> FileId {
        session.pipeline.vfs().lookup(path).unwrap()
    }

    fn listed(diagnostics: &[FileDiagnostic]) -> Vec<(PathBuf, DiagnosticKind)> {
        diagnostics
            .iter()
            .map(|d| (d.path.clone(), d.diagnostic.kind))
            .collect()
    }

    fn kinds_in(diagnostics: &[FileDiagnostic], file: &str) -> Vec<(DiagnosticKind, Severity)> {
        diagnostics
            .iter()
            .filter(|d| d.path.ends_with(file))
            .map(|d| (d.diagnostic.kind, d.severity))
            .collect()
    }

    /// REQ-8884: an unjoined prefetch runs beside the watch's analysis, so the
    /// session must not cancel it by dropping it.
    #[test]
    fn the_watch_keeps_the_prefetch_running() {
        use std::sync::mpsc;

        let tmp = tempfile::TempDir::new().unwrap();
        write(tmp.path(), "Sample.java", "class Sample {}\n");
        let (mut loaded, _) = load(tmp.path(), None, Some(1), None, &mut |_| {}).unwrap();

        let (warmed, finished) = mpsc::channel();
        let (release, gate) = mpsc::channel::<()>();
        let gate = parking_lot::Mutex::new(gate);
        let mut prefetch = vlie_library_index::Prefetch::with_warm(move |_| {
            // Held until the gate closes, which lets everything through.
            let _ = gate.lock().recv();
            let _ = warmed.send(());
        });
        let archives = ["a.jar", "b.jar", "c.jar"]
            .map(|name| vlie_salsa::JarEntry::new(PathBuf::from(name), [0; 16]));
        // One worker: the other two archives wait in the queue, which a cancel
        // would empty.
        prefetch.replace(archives.to_vec(), 1);
        loaded.prefetch = Some(prefetch);

        let (_session, _senders) = WatchSession::new(loaded, tmp.path(), WatchScope::All);
        drop(release);
        for archive in 0..3 {
            finished
                .recv_timeout(Duration::from_secs(30))
                .unwrap_or_else(|e| panic!("archive {archive} not warmed: {e}"));
        }
    }

    /// REQ-8265: a check interrupted before its first wave reports nothing,
    /// so Ctrl+C during the initial analysis ends the watch at once.
    #[test]
    fn an_interrupted_check_stops_between_waves() {
        let tmp = tempfile::TempDir::new().unwrap();
        write(
            tmp.path(),
            "Sample.java",
            "class Sample { boolean x = 1; }\n",
        );
        let (mut session, _senders, files) = start(tmp.path());
        assert!(session.check(&files, &|| true).unwrap().is_none());
        assert!(!check(&mut session, &files).is_empty());
    }

    /// REQ-3227: a check canceled mid-run is a failure, unlike one the user
    /// interrupted, which ends the watch quietly.
    #[test]
    fn a_canceled_check_is_an_error_not_an_interrupt() {
        use salsa::Database;

        let tmp = tempfile::TempDir::new().unwrap();
        write(tmp.path(), "Sample.java", "class Sample {}\n");
        let (mut session, _senders, files) = start(tmp.path());
        let mut writer_db = session.db.clone();
        let writer = std::thread::spawn(move || writer_db.trigger_cancellation());
        while salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
            session.db.unwind_if_revision_cancelled();
        }))
        .is_ok()
        {
            std::thread::yield_now();
        }
        let result = session.check(&files, &|| false);
        drop(session);
        writer.join().unwrap();
        assert!(matches!(result, Err(vlie_analysis::DriverError::Cancelled)));
    }

    /// REQ-1095, REQ-8259: with no native watcher, one background scanner
    /// pass finds an edit that kept the file's modification time and reports
    /// no event, and the pipeline carries it into Salsa, where the full check
    /// reports the new type mismatch, before any second pass runs.
    #[test]
    fn one_scanner_pass_carries_an_unreported_edit_to_salsa() {
        let tmp = tempfile::TempDir::new().unwrap();
        configure(tmp.path(), ".");
        let path = write(tmp.path(), "Sample.java", "class Sample { int x = 1; }\n");
        let (mut session, senders, files) = start(tmp.path());
        assert!(
            check(&mut session, &files).is_empty(),
            "expected a clean check"
        );
        let file = id_of(&session, &path);

        let trigger = ScanTrigger::new();
        let discover = vlie_workspace::discover_sources(
            vec![tmp.path().to_path_buf()],
            session.pipeline.vfs().disk_reader(),
        );
        let scanner = BackgroundScanner::new(discover, senders.disk, senders.snapshot_request_tx)
            .with_trigger(trigger.clone())
            .spawn()
            .unwrap();

        let mtime = std::fs::metadata(&path).unwrap().modified().unwrap();
        std::fs::write(&path, "class Sample { boolean x = 1; }\n").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(mtime)
            .unwrap();

        assert!(trigger.scan_now());
        let deadline = Instant::now() + Duration::from_secs(120);
        let changes = loop {
            let changes = session.pipeline.process();
            if !changes.is_empty() {
                break changes;
            }
            assert!(
                Instant::now() < deadline,
                "one pass did not report the edit"
            );
        };
        scanner.stop();

        let batch = session.apply(changes);
        assert!(batch.removed.is_empty());
        assert_eq!(batch.affected, vec![file]);
        let diagnostics = check(&mut session, &batch.affected);
        assert_eq!(
            kinds_in(&diagnostics, "Sample.java"),
            [(DiagnosticKind::TypeMismatch, Severity::Error)]
        );
    }

    /// REQ-8259, REQ-8265: with the background scanner off, an edit under a
    /// root the synced model names as source, which the built-in exclusions
    /// cover, passes the native watcher's filter and reaches the check,
    /// while a file under plain build output stays out.
    #[test]
    fn an_edit_under_a_trusted_generated_root_reaches_the_check_without_the_scanner() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        write(
            root,
            ".vlie/project.json",
            r#"{"version": 2, "modules": [{"id": ":app", "path": ".", "dependencies": [],
                "source_roots": [{"path": "target/gen", "kind": "source", "language": "java"}]}]}"#,
        );
        let generated = write(root, "target/gen/p/Gen.java", "package p; class Gen {}\n");
        let output = write(
            root,
            "target/classes/p/Out.java",
            "package p; class Out {}\n",
        );
        let (mut session, senders, files) = start(root);
        let file = id_of(&session, &generated);
        assert!(check(&mut session, &files).is_empty(), "a clean check");

        // The watcher's own filter, and no scanner beside it.
        let passes = crate::watch::passed_on(session.pipeline.vfs().disk_reader());
        std::fs::write(&generated, "package p; class Gen { boolean x = 1; }\n").unwrap();
        for path in [&generated, &output] {
            if passes(path) {
                senders.disk.send(RawFileEvent {
                    path: path.clone(),
                    kind: ChangeKind::Modified,
                });
            }
        }
        assert!(!passes(&output));
        let changes = session.pipeline.drain();
        let batch = session.apply(changes);
        assert_eq!(batch.affected, vec![file]);
        let diagnostics = check(&mut session, &batch.affected);
        assert_eq!(
            kinds_in(&diagnostics, "Gen.java"),
            [(DiagnosticKind::TypeMismatch, Severity::Error)]
        );
    }

    /// REQ-9760: over an unchanged workspace that holds a source under a
    /// resources directory and a byte-identical copy of an indexed file,
    /// both of which bootstrap leaves out, a scanner pass and its discovery
    /// walk report nothing, so neither file reaches a check without an edit.
    #[test]
    fn a_scanner_pass_over_an_unchanged_workspace_reports_nothing() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        configure(root, "src/main/java");
        write(root, "src/main/java/p/A.java", "package p; class A {}\n");
        write(
            root,
            "src/main/java/p/ACopy.java",
            "package p; class A {}\n",
        );
        write(
            root,
            "src/test/resources/Bad.java",
            "class Bad { int x = ; }\n",
        );
        let (mut session, senders, files) = start(root);
        assert_eq!(files.len(), 1, "bootstrap keeps one copy and no resource");
        assert!(
            check(&mut session, &files).is_empty(),
            "expected a clean check"
        );

        let trigger = ScanTrigger::new();
        let (walked_tx, walked) = std::sync::mpsc::channel();
        let mut discover = vlie_workspace::discover_sources(
            vec![root.to_path_buf()],
            session.pipeline.vfs().disk_reader(),
        );
        let scanner = BackgroundScanner::new(
            move || {
                let _ = walked_tx.send(());
                discover()
            },
            senders.disk,
            senders.snapshot_request_tx,
        )
        .with_trigger(trigger.clone())
        .with_walk_every_n_cycles(1)
        .spawn()
        .unwrap();

        // The second pass reaches its walk only after the first sent every
        // event it had, so what the pipeline holds then is the first pass's
        // whole report.
        let mut changes = Vec::new();
        for _ in 0..2 {
            assert!(trigger.scan_now());
            let deadline = Instant::now() + Duration::from_secs(120);
            while walked.try_recv().is_err() {
                changes.extend(session.pipeline.process());
                assert!(Instant::now() < deadline, "the scanner pass never walked");
            }
        }
        changes.extend(session.pipeline.drain());
        scanner.stop();

        let reported: Vec<&str> = changes.iter().map(|c| c.path.as_str()).collect();
        assert!(reported.is_empty(), "an unchanged workspace: {reported:?}");
    }

    /// REQ-8265: a body-only edit checks only the edited file, and a
    /// declaration edit checks the working set, so a dependent reports the
    /// mismatch it now has.
    #[test]
    fn body_edits_check_the_edited_file_and_declaration_edits_check_dependents() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        let dep = write(
            root,
            "Dep.java",
            "class Dep { static int value() { return 1; } }\n",
        );
        write(root, "Use.java", "class Use { int x = Dep.value(); }\n");
        let (mut session, _senders, files) = start(root);
        check(&mut session, &files);
        let dep_id = id_of(&session, &dep);

        let batch = edit(
            &mut session,
            &dep,
            "class Dep { static int value() { return 2; } }\n",
        );
        assert_eq!(batch.affected, vec![dep_id]);

        let batch = edit(
            &mut session,
            &dep,
            "class Dep { static boolean value() { return true; } }\n",
        );
        assert_eq!(batch.affected.len(), 2);
        let diagnostics = check(&mut session, &batch.affected);
        assert_eq!(
            kinds_in(&diagnostics, "Use.java"),
            [(DiagnosticKind::TypeMismatch, Severity::Error)]
        );
    }

    /// `--file`: the initial scope and each batch cover the named file alone.
    /// A body edit of another file affects nothing, and a declaration edit of
    /// a dependency affects only the named file.
    #[test]
    fn a_named_file_limits_the_initial_check_and_each_batch() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        let dep = write(
            root,
            "Dep.java",
            "class Dep { static int value() { return 1; } }\n",
        );
        let used = write(root, "Use.java", "class Use { int x = Dep.value(); }\n");
        write(root, "Other.java", "class Other {}\n");
        let (mut session, _senders, files) = start_scoped(root, Some(&used));
        assert_eq!(files, vec![id_of(&session, &used)]);
        check(&mut session, &files);

        let batch = edit(
            &mut session,
            &dep,
            "class Dep { static int value() { return 2; } }\n",
        );
        assert!(batch.affected.is_empty(), "{:?}", batch.affected);

        let batch = edit(
            &mut session,
            &dep,
            "class Dep { static boolean value() { return true; } }\n",
        );
        assert_eq!(batch.affected, files);
        let diagnostics = check(&mut session, &batch.affected);
        assert_eq!(
            kinds_in(&diagnostics, "Use.java"),
            [(DiagnosticKind::TypeMismatch, Severity::Error)]
        );
    }

    /// `--file` names a file whatever the working set, as an open file is in
    /// the server.
    #[test]
    fn a_named_file_outside_the_working_set_is_checked() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        write(root, "app/p/App.java", "package p; class App {}\n");
        let lib = write(root, "lib/q/Lib.java", "package q; class Lib {}\n");
        let module = |id: &str, dir: &str| {
            format!(
                r#"{{"id": "{id}", "path": ".", "dependencies": [],
                    "source_roots": [{{"path": "{dir}", "kind": "source", "language": "java"}}]}}"#
            )
        };
        let model = format!(
            r#"{{"version": 2, "working_set": [":app"], "modules": [{}, {}]}}"#,
            module(":app", "app"),
            module(":lib", "lib"),
        );
        write(root, ".vlie/project.json", &model);
        let (session, _senders, files) = start_scoped(root, Some(&lib));
        assert_eq!(files, vec![id_of(&session, &lib)]);
    }

    /// A `--file` target that doesn't exist when the watch starts, named
    /// relative or through a symlinked directory, matches once it is created.
    #[test]
    fn a_named_file_created_after_the_start_is_checked() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        write(root, "Other.java", "class Other {}\n");
        let late = root.join("Late.java");
        let (mut session, _senders, files) = start_scoped(root, Some(&late));
        assert!(files.is_empty());

        let created = write(root, "Late.java", "class Late { int x = true; }\n");
        submit(&session, &created, ChangeKind::Created);
        let changes = session.pipeline.drain();
        let batch = session.apply(changes);
        assert_eq!(batch.affected, vec![id_of(&session, &created)]);
    }

    /// A bare relative name resolves against the current directory, and a
    /// missing file's longest existing ancestor is canonicalized.
    #[test]
    fn a_named_target_is_made_absolute_and_canonical() {
        let cwd = Vfs::canonical_path(&std::env::current_dir().unwrap());
        assert_eq!(
            canonical_target(Path::new("Late.java")),
            cwd.join("Late.java")
        );
        let tmp = tempfile::TempDir::new().unwrap();
        let missing = tmp.path().join("gone/Late.java");
        assert_eq!(canonical_target(&missing), Vfs::canonical_path(&missing));
    }

    /// REQ-8265: adding a Javadoc `@deprecated` tag to a method another file
    /// calls checks that caller again, which then reports the deprecated
    /// use, and removing the tag clears it, as a fresh check reports.
    #[test]
    fn a_javadoc_deprecation_checks_the_callers_again() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        let plain =
            "package p;\nclass Dep {\n  /** The value. */\n  static int value() { return 1; }\n}\n";
        let deprecated = "package p;\nclass Dep {\n  /** The value.\n   * @deprecated use another */\n  static int value() { return 1; }\n}\n";
        let dep = write(root, "src/p/Dep.java", plain);
        let user = write(
            root,
            "src/p/Use.java",
            "package p;\nclass Use { int x() { return Dep.value(); } }\n",
        );
        let model = r#"{"version": 2, "modules": [{"id": ":app", "path": ".", "dependencies": [],
            "compiler": {"java_compiler_args": ["-Xlint:deprecation"]},
            "source_roots": [{"path": "src", "kind": "source", "language": "java"}]}]}"#;
        write(root, ".vlie/project.json", model);
        let (mut session, _senders, files) = start(root);
        let deprecations = |diagnostics: &[FileDiagnostic]| {
            kinds_in(diagnostics, "Use.java")
                .into_iter()
                .filter(|(kind, _)| *kind == DiagnosticKind::DeprecatedApiUse)
                .count()
        };
        assert_eq!(deprecations(&check(&mut session, &files)), 0);
        let user_id = id_of(&session, &user);

        let batch = edit(&mut session, &dep, deprecated);
        assert!(batch.affected.contains(&user_id), "{:?}", batch.affected);
        let diagnostics = check(&mut session, &batch.affected);
        assert_eq!(deprecations(&diagnostics), 1, "{:?}", listed(&diagnostics));
        let (mut fresh, _fresh_senders, fresh_files) = start(root);
        assert_eq!(deprecations(&check(&mut fresh, &fresh_files)), 1);

        let batch = edit(&mut session, &dep, plain);
        assert!(batch.affected.contains(&user_id));
        assert_eq!(deprecations(&check(&mut session, &batch.affected)), 0);
    }

    /// REQ-8265: a delete, create and write of an indexed file within one
    /// batch is a modification of a file the workspace held, so a changed
    /// signature still checks its dependents.
    #[test]
    fn a_replaced_file_with_a_new_signature_checks_its_dependents() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        let dep = write(
            root,
            "Dep.java",
            "class Dep { static int value() { return 1; } }\n",
        );
        let use_file = write(root, "Use.java", "class Use { int x = Dep.value(); }\n");
        let (mut session, _senders, files) = start(root);
        check(&mut session, &files);

        std::fs::remove_file(&dep).unwrap();
        std::fs::write(
            &dep,
            "class Dep { static boolean value() { return true; } }\n",
        )
        .unwrap();
        submit(&session, &dep, ChangeKind::Deleted);
        submit(&session, &dep, ChangeKind::Created);
        submit(&session, &dep, ChangeKind::Modified);
        let changes = session.pipeline.drain();
        assert_eq!(changes.len(), 1);

        let batch = session.apply(changes);
        assert!(batch.affected.contains(&id_of(&session, &use_file)));
        let diagnostics = check(&mut session, &batch.affected);
        assert_eq!(
            kinds_in(&diagnostics, "Use.java"),
            [(DiagnosticKind::TypeMismatch, Severity::Error)]
        );
    }

    /// REQ-8266, REQ-9907: a source created in a working-set module joins
    /// the working set as a fresh load places it, so it is checked on
    /// creation and on each later edit, a body edit checking it alone.
    #[test]
    fn a_new_source_in_a_working_set_module_is_checked() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        write(root, "app/p/App.java", "package p; class App {}\n");
        write(root, "lib/q/Lib.java", "package q; class Lib {}\n");
        let module = |id: &str, dir: &str| {
            format!(
                r#"{{"id": "{id}", "path": ".", "dependencies": [],
                    "source_roots": [{{"path": "{dir}", "kind": "source", "language": "java"}}]}}"#
            )
        };
        let model = format!(
            r#"{{"version": 2, "working_set": [":app"], "modules": [{}, {}]}}"#,
            module(":app", "app"),
            module(":lib", "lib"),
        );
        write(root, ".vlie/project.json", &model);
        let (mut session, _senders, files) = start(root);
        assert_eq!(files.len(), 1, "only :app is in the working set");
        check(&mut session, &files);

        let added = write(
            root,
            "app/p/Added.java",
            "package p; class Added { void m() { int x = true; } }\n",
        );
        submit(&session, &added, ChangeKind::Created);
        let changes = session.pipeline.drain();
        let batch = session.apply(changes);
        let added_id = id_of(&session, &added);
        assert!(batch.affected.contains(&added_id), "{:?}", batch.affected);
        let diagnostics = check(&mut session, &batch.affected);
        assert_eq!(
            kinds_in(&diagnostics, "Added.java"),
            [(DiagnosticKind::TypeMismatch, Severity::Error)]
        );

        let batch = edit(
            &mut session,
            &added,
            "package p; class Added { void m() { int x = 1; } }\n",
        );
        assert_eq!(batch.affected, vec![added_id]);
        assert!(kinds_in(&check(&mut session, &batch.affected), "Added.java").is_empty());
    }

    /// REQ-6902: with `-Werror`, a batch that analyzes one file of a
    /// compilation still weighs what every other file of it reported last:
    /// a body edit of the warned file keeps J33002 off while another file's
    /// error stands, fixing that error in its own body turns J33002 on, and
    /// bringing it back turns J33002 off, each batch analyzing the one
    /// edited file only, as a fresh check of the same disk reports.
    #[test]
    fn werror_weighs_every_file_of_the_compilation_whichever_a_batch_checks() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        let warned_text = |n: u32| {
            format!(
                "package p;\nclass Box<T> {{}}\nclass Warned {{ Box b; void m() {{ int a = {n}; }} }}\n"
            )
        };
        let broken_text =
            |init: &str| format!("package p;\nclass Broken {{ void m() {{ int i = {init}; }} }}\n");
        let warned = write(root, "src/p/Warned.java", &warned_text(1));
        let broken = write(root, "src/p/Broken.java", &broken_text("\"s\""));
        let model = r#"{"version": 2, "modules": [{"id": ":app", "path": ".", "dependencies": [],
            "compiler": {"java_compiler_args": ["-Werror", "-Xlint:rawtypes"]},
            "source_roots": [{"path": "src", "kind": "source", "language": "java"}]}]}"#;
        write(root, ".vlie/project.json", model);
        let (mut session, _senders, files) = start(root);
        let werror = |diagnostics: &[FileDiagnostic]| {
            diagnostics
                .iter()
                .any(|d| d.diagnostic.kind == DiagnosticKind::WarningsWithWerror)
        };
        let fresh_werror = || {
            let (mut fresh, _senders, files) = start(root);
            werror(&check(&mut fresh, &files))
        };
        let initial = check(&mut session, &files);
        assert!(
            !kinds_in(&initial, "Warned.java").is_empty(),
            "{:?}",
            listed(&initial)
        );
        assert!(!werror(&initial), "an error stops J33002");
        let warned_id = id_of(&session, &warned);
        let broken_id = id_of(&session, &broken);

        let batch = edit(&mut session, &warned, &warned_text(2));
        assert_eq!(batch.affected, vec![warned_id]);
        let diagnostics = check(&mut session, &batch.affected);
        assert!(
            !werror(&diagnostics),
            "Broken.java's error still stops J33002: {:?}",
            listed(&diagnostics)
        );
        assert!(!fresh_werror());

        let batch = edit(&mut session, &broken, &broken_text("1"));
        assert_eq!(batch.affected, vec![broken_id]);
        let diagnostics = check(&mut session, &batch.affected);
        assert!(
            werror(&diagnostics),
            "with the error gone, Warned.java's warning fails the build: {:?}",
            listed(&diagnostics)
        );
        assert!(fresh_werror());

        let batch = edit(&mut session, &broken, &broken_text("\"s\""));
        assert_eq!(batch.affected, vec![broken_id]);
        let diagnostics = check(&mut session, &batch.affected);
        assert!(
            !werror(&diagnostics),
            "the error is back, so J33002 goes: {:?}",
            listed(&diagnostics)
        );
        assert!(!fresh_werror());
    }

    /// REQ-0734: in the default `WatchScope::Changed` mode inside a trusted Git
    /// repository, initial checks honor `synced`, edits recompute changed files
    /// and dependents, reverting to `HEAD` changes the scope, and transitioning
    /// from a scoped batch into a whole-workspace fallback analyzes the whole
    /// working set even on a body-only edit.
    #[test]
    fn watch_changed_scope_tracks_edits_reverts_fallback_and_initial_sync() {
        struct TrustGuard(PathBuf);
        impl Drop for TrustGuard {
            fn drop(&mut self) {
                let _ = vlie_sync_dispatch::revoke_workspace_in(&self.0, None);
            }
        }
        let git = |root: &Path, args: &[&str]| {
            let status = std::process::Command::new("git")
                .current_dir(root)
                .args(args)
                .env("GIT_AUTHOR_NAME", "Vlie Test")
                .env("GIT_AUTHOR_EMAIL", "test@vlie.dev")
                .env("GIT_COMMITTER_NAME", "Vlie Test")
                .env("GIT_COMMITTER_EMAIL", "test@vlie.dev")
                .status()
                .expect("git should run");
            assert!(status.success(), "git {args:?} failed");
        };

        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        configure(root, ".");
        write(root, ".gitignore", ".vlie/\n");
        let callee = write(
            root,
            "Callee.java",
            "class Callee { int greet() { return 1; } }\n",
        );
        let caller = write(
            root,
            "Caller.java",
            "class Caller { int run(Callee c) { return c.greet(); } }\n",
        );
        let good = write(root, "Good.java", "class Good { int f() { return 1; } }\n");
        let bad = write(root, "Bad.java", "class Bad { int x = true; }\n");

        git(root, &["init", "-b", "main"]);
        git(root, &["add", "."]);
        git(root, &["commit", "-m", "initial"]);

        vlie_sync_dispatch::trust_workspace(root).expect("trust temp repo");
        let _trust_guard = TrustGuard(root.to_path_buf());

        let (loaded, _) = load(root, None, Some(1), None, &mut |_| {}).unwrap();
        let indexed = loaded.files_indexed.clone();
        let (mut session, _senders) = WatchSession::new(loaded, root, WatchScope::Changed);
        let callee_id = id_of(&session, &callee);
        let caller_id = id_of(&session, &caller);
        let good_id = id_of(&session, &good);
        let bad_id = id_of(&session, &bad);

        // 1. Initial check with `synced = true` falls back to whole workspace.
        let (synced_files, synced_report) = session.initial_targets(&indexed, true);
        assert!(synced_files.contains(&bad_id), "{synced_files:?}");
        assert_eq!(
            synced_report,
            Some(CheckScopeReport::WholeWorkspaceFallback(
                "project model was synced".to_owned()
            ))
        );

        // 2. Initial check with `synced = false` on a clean repo selects nothing.
        let (clean_files, clean_report) = session.initial_targets(&indexed, false);
        assert!(clean_files.is_empty(), "{clean_files:?}");
        assert_eq!(
            clean_report,
            Some(CheckScopeReport::Changed {
                changed_files: 0,
                dependents: 0,
            })
        );

        // 3. Signature edit recomputes changed file + dependent only.
        let batch = edit(
            &mut session,
            &callee,
            "class Callee { int greet(int x) { return x; } }\n",
        );
        assert_eq!(
            batch.scope_report,
            Some(CheckScopeReport::Changed {
                changed_files: 1,
                dependents: 1,
            })
        );
        assert!(batch.affected.contains(&callee_id));
        assert!(batch.affected.contains(&caller_id));
        assert!(!batch.affected.contains(&good_id));
        assert!(!batch.affected.contains(&bad_id));
        let diagnostics = check(&mut session, &batch.affected);
        assert!(!kinds_in(&diagnostics, "Caller.java").is_empty());
        assert!(kinds_in(&diagnostics, "Bad.java").is_empty());

        // 4. Body-only edit reports only the changed file and drops Caller.java.
        let batch = edit(
            &mut session,
            &callee,
            "class Callee { int greet() { int bad = true; return 1; } }\n",
        );
        assert_eq!(batch.affected, vec![callee_id]);
        assert_eq!(
            batch.scope_report,
            Some(CheckScopeReport::Changed {
                changed_files: 1,
                dependents: 0,
            })
        );
        assert!(!session.findings.contains_key(&caller_id));
        let diagnostics = check(&mut session, &batch.affected);
        assert!(!kinds_in(&diagnostics, "Callee.java").is_empty());

        // 5. Reverting Callee.java back to HEAD clears the scope and publishes a batch.
        let batch = edit(
            &mut session,
            &callee,
            "class Callee { int greet() { return 1; } }\n",
        );
        assert!(batch.affected.is_empty());
        assert!(batch.scope_changed);
        assert!(session.findings.is_empty());

        // 6. Transitioning from scoped into a whole-workspace fallback via a
        // build/config edit must analyze the whole working set even on a
        // body-only source edit.
        write(root, ".vlie.toml", "[project]\njava_version = 21\n");
        let batch = edit(
            &mut session,
            &good,
            "class Good { int f() { return 2; } }\n",
        );
        assert!(matches!(
            batch.scope_report,
            Some(CheckScopeReport::WholeWorkspaceFallback(ref reason))
                if reason.contains(".vlie.toml")
        ));
        assert!(
            batch.affected.contains(&bad_id),
            "scoped-to-whole fallback must analyze untouched Bad.java: {:?}",
            batch.affected
        );
        let diagnostics = check(&mut session, &batch.affected);
        assert!(
            !kinds_in(&diagnostics, "Bad.java").is_empty(),
            "Bad.java error must be reported after fallback transition"
        );
    }

    /// REQ-9907: `WatchSession` reports compilation-level diagnostics only for
    /// modules in the working set, including when `--file` targets a file in an
    /// excluded module.
    #[test]
    fn watch_compilation_diagnostics_respect_working_set() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        write(root, "core/pom.xml", "<project/>");
        write(root, "web/pom.xml", "<project/>");
        write(root, "core/src/Core.java", "class Core {}\n");
        write(root, "web/src/Web.java", "class Web {}\n");
        let model = serde_json::json!({
            "version": 2,
            "build_system": "maven",
            "working_set": [":core"],
            "modules": [
                {
                    "id": ":core",
                    "path": "core",
                    "source_roots": [{"path": "core/src", "kind": "source", "language": "java"}],
                    "compiler": {"java_compiler_args": ["-encoding", "BAD_CORE"]}
                },
                {
                    "id": ":web",
                    "path": "web",
                    "source_roots": [{"path": "web/src", "kind": "source", "language": "java"}],
                    "compiler": {"java_compiler_args": ["-encoding", "BAD_WEB"]}
                }
            ]
        });
        write(root, ".vlie/project.json", &model.to_string());

        let (mut session, _senders, files) = start(root);
        let diagnostics = check(&mut session, &files);
        let compilation: Vec<_> = diagnostics
            .iter()
            .filter(|d| d.diagnostic.kind == DiagnosticKind::UnsupportedEncoding)
            .collect();
        assert_eq!(compilation.len(), 1);
        assert!(compilation[0].path.ends_with("core/pom.xml"));
        assert!(compilation[0].diagnostic.message().contains("BAD_CORE"));

        // Targeting an excluded module's file with `--file` does not widen the
        // compilation-diagnostic module set.
        let web_file = root.join("web/src/Web.java");
        let (mut scoped, _senders, scoped_files) = start_scoped(root, Some(&web_file));
        let scoped_diags = check(&mut scoped, &scoped_files);
        let scoped_comp: Vec<_> = scoped_diags
            .iter()
            .filter(|d| d.diagnostic.kind == DiagnosticKind::UnsupportedEncoding)
            .collect();
        assert_eq!(scoped_comp.len(), 1);
        assert!(scoped_comp[0].path.ends_with("core/pom.xml"));

        // Editing `working_set` in `.vlie/project.json` during a running watch
        // updates both source selection and compilation diagnostics together on
        // the next change batch.
        let updated_model = serde_json::json!({
            "version": 2,
            "build_system": "maven",
            "working_set": [":web"],
            "modules": [
                {
                    "id": ":core",
                    "path": "core",
                    "source_roots": [{"path": "core/src", "kind": "source", "language": "java"}],
                    "compiler": {"java_compiler_args": ["-encoding", "BAD_CORE"]}
                },
                {
                    "id": ":web",
                    "path": "web",
                    "source_roots": [{"path": "web/src", "kind": "source", "language": "java"}],
                    "compiler": {"java_compiler_args": ["-encoding", "BAD_WEB"]}
                }
            ]
        });
        write(root, ".vlie/project.json", &updated_model.to_string());
        let core_file = root.join("core/src/Core.java");
        let batch = edit(&mut session, &core_file, "class Core { int x = 1; }\n");
        let web_id = session.pipeline.vfs().lookup(&web_file).unwrap();
        let core_id = session.pipeline.vfs().lookup(&core_file).unwrap();
        assert!(batch.affected.contains(&web_id), "{:?}", batch.affected);
        assert!(!batch.affected.contains(&core_id), "{:?}", batch.affected);
        let after = check(&mut session, &batch.affected);
        let after_comp: Vec<_> = after
            .iter()
            .filter(|d| d.diagnostic.kind == DiagnosticKind::UnsupportedEncoding)
            .collect();
        assert_eq!(after_comp.len(), 1);
        assert!(after_comp[0].path.ends_with("web/pom.xml"));
        assert!(after_comp[0].diagnostic.message().contains("BAD_WEB"));
    }

    #[test]
    fn a_working_set_that_becomes_empty_still_publishes_a_batch() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let model = |working: &str| {
            serde_json::json!({"version":2,"working_set":[working],"modules":[
                {"id":":app","path":".","source_roots":[{"path":"app","kind":"source","language":"java"}],"dependencies":[]},
                {"id":":lib","path":".","source_roots":[{"path":"lib","kind":"source","language":"java"}],"dependencies":[]}
            ]})
        };
        std::fs::create_dir(root.join("lib")).unwrap();
        let file = write(
            root,
            "app/p/A.java",
            "package p; class A { int x = true; }\n",
        );
        write(root, ".vlie/project.json", &model(":app").to_string());
        let (mut session, _, files) = start(root);
        assert_eq!(files.len(), 1);
        assert!(
            check(&mut session, &files)
                .iter()
                .any(|d| d.diagnostic.kind == DiagnosticKind::TypeMismatch)
        );
        write(root, ".vlie/project.json", &model(":lib").to_string());
        let batch = edit(
            &mut session,
            &file,
            "package p; class A { int x = false; }\n",
        );
        assert!(batch.affected.is_empty());
        assert!(batch.removed.is_empty());
        assert!(
            batch.scope_changed,
            "the previous report must be replaced even when no file remains in scope"
        );
        assert!(check(&mut session, &batch.affected).is_empty());
    }

    #[test]
    fn body_edit_shifting_related_location_refreshes_dependent_file() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        configure(root, "src");
        let base = write(
            root,
            "src/Base.java",
            "public class Base {\n\
             \x20   public void before() { int a = 1; }\n\
             \x20   public void run() {}\n\
             }\n",
        );
        let sub = write(
            root,
            "src/Sub.java",
            "public class Sub extends Base {\n\
             \x20   void run() {}\n\
             }\n",
        );
        let other = write(root, "src/Other.java", "public class Other {}\n");
        let (mut session, _, files) = start(root);
        let base_id = id_of(&session, &base);
        let sub_id = id_of(&session, &sub);
        let other_id = id_of(&session, &other);

        let related_range = |diags: &[FileDiagnostic]| -> rowan::TextRange {
            diags
                .iter()
                .find(|d| {
                    d.path.ends_with("Sub.java")
                        && d.diagnostic.kind == DiagnosticKind::OverrideWeakerAccess
                })
                .and_then(|d| d.diagnostic.related().first())
                .map(|r| r.range)
                .expect("Sub.java must report OverrideWeakerAccess with related Base location")
        };

        let initial = check(&mut session, &files);
        let before_range = related_range(&initial);

        let batch = edit(
            &mut session,
            &base,
            "public class Base {\n\
             \x20   public void before() {\n\
             \x20       int a = 1;\n\
             \x20       int b = a + 2;\n\
             \x20       int c = b + 3;\n\
             \x20   }\n\
             \x20   public void run() {}\n\
             }\n",
        );
        assert!(batch.affected.contains(&base_id), "{:?}", batch.affected);
        assert!(
            batch.affected.contains(&sub_id),
            "dependent with shifted related location must be affected: {:?}",
            batch.affected
        );
        assert!(!batch.affected.contains(&other_id), "{:?}", batch.affected);

        let refreshed = check(&mut session, &batch.affected);
        let after_range = related_range(&refreshed);
        assert!(
            after_range.start() > before_range.start(),
            "related range must advance: before={before_range:?} after={after_range:?}"
        );
    }

    #[test]
    fn kotlin_contract_edit_in_block_body_refreshes_callers() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        write(
            root,
            ".vlie/project.json",
            &serde_json::json!({
                "version": 2,
                "modules": [{
                    "id": ":app",
                    "path": ".",
                    "source_roots": [{"path": "src", "kind": "source", "language": "kotlin"}],
                    "dependencies": []
                }]
            })
            .to_string(),
        );
        let lib = write(
            root,
            "src/Lib.kt",
            "package app\n\
             import kotlin.contracts.*\n\
             fun requireNonNull(x: Any?) {\n\
                 contract { returns() implies (x != null) }\n\
                 if (x == null) throw IllegalArgumentException()\n\
             }\n",
        );
        let caller = write(
            root,
            "src/Caller.kt",
            "package app\n\
             fun useContract(s: String?): Int {\n\
                 requireNonNull(s)\n\
                 return s.length\n\
             }\n",
        );
        let (mut session, _, files) = start(root);
        let caller_id = id_of(&session, &caller);

        let initial = check(&mut session, &files);
        assert!(
            kinds_in(&initial, "Caller.kt").is_empty(),
            "{:?}",
            listed(&initial)
        );

        // Removing the contract inside the block body must affect Caller.kt.
        let batch = edit(
            &mut session,
            &lib,
            "package app\n\
             import kotlin.contracts.*\n\
             fun requireNonNull(x: Any?) {\n\
                 if (x == null) throw IllegalArgumentException()\n\
             }\n",
        );
        assert!(
            batch.affected.contains(&caller_id),
            "contract edit inside block body must affect Caller.kt: {:?}",
            batch.affected
        );
        let refreshed = check(&mut session, &batch.affected);
        assert!(
            refreshed.iter().any(|d| {
                d.path.ends_with("Caller.kt") && d.diagnostic.kind == DiagnosticKind::KUnsafeCall
            }),
            "removing contract must report KUnsafeCall in Caller.kt: {:?}",
            listed(&refreshed)
        );
    }

    #[test]
    fn body_edit_transfers_source_path_miss_in_both_directions() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        write(
            root,
            ".vlie/project.json",
            &serde_json::json!({
                "version": 2,
                "modules": [{
                    "id": ":app",
                    "path": ".",
                    "source_roots": [{"path": "src", "kind": "source", "language": "java"}],
                    "dependencies": [],
                    "compiler": {"java_compiler_args": ["-sourcepath", "sp"]}
                }]
            })
            .to_string(),
        );
        write(root, "sp/p/A.java", "package q; public class A {}\n");
        let first = write(
            root,
            "src/First.java",
            "class First { void f() { p.A a = null; } }\n",
        );
        let second = write(
            root,
            "src/Second.java",
            "class Second { void g() { p.A a = null; } }\n",
        );
        let other = write(root, "src/Other.java", "class Other { void h() {} }\n");
        let (mut session, _, files) = start(root);
        let first_id = id_of(&session, &first);
        let second_id = id_of(&session, &second);
        let other_id = id_of(&session, &other);
        let has_j06010 = |diags: &[FileDiagnostic], name: &str| {
            diags.iter().any(|d| {
                d.path.ends_with(name)
                    && d.diagnostic.kind == DiagnosticKind::SourceFileWithoutClass
            })
        };

        let initial = check(&mut session, &files);
        assert!(has_j06010(&initial, "First.java"), "{:?}", listed(&initial));
        assert!(
            !has_j06010(&initial, "Second.java"),
            "{:?}",
            listed(&initial)
        );

        // Direction 1: First drops p.A -> Second is affected and takes over J06010.
        let batch = edit(
            &mut session,
            &first,
            "class First { void f() { int x = 1; } }\n",
        );
        assert!(batch.affected.contains(&first_id), "{:?}", batch.affected);
        assert!(batch.affected.contains(&second_id), "{:?}", batch.affected);
        assert!(!batch.affected.contains(&other_id), "{:?}", batch.affected);
        let dropped = check(&mut session, &batch.affected);
        assert!(
            !has_j06010(&dropped, "First.java"),
            "{:?}",
            listed(&dropped)
        );
        assert!(
            has_j06010(&dropped, "Second.java"),
            "{:?}",
            listed(&dropped)
        );

        // Direction 2: First re-adds p.A -> Second is affected and clears J06010.
        let batch = edit(
            &mut session,
            &first,
            "class First { void f() { p.A a = null; } }\n",
        );
        assert!(batch.affected.contains(&first_id), "{:?}", batch.affected);
        assert!(batch.affected.contains(&second_id), "{:?}", batch.affected);
        assert!(!batch.affected.contains(&other_id), "{:?}", batch.affected);
        let restored = check(&mut session, &batch.affected);
        assert!(
            has_j06010(&restored, "First.java"),
            "{:?}",
            listed(&restored)
        );
        assert!(
            !has_j06010(&restored, "Second.java"),
            "{:?}",
            listed(&restored)
        );
    }
}
