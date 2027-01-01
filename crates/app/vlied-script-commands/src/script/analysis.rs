// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Host `Analysis` implementation over a script snapshot's database and VFS.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;
use vlie_core::FileId;
use vlie_ide_edit::transaction::RefactoringTransaction;
use vlie_runtime::scheduler::{Lane, Scheduler};
use vlie_salsa::{Db as _, DiagnosticsConfig, VlieDatabase};
use vlie_script::{
    Analysis, CodeActionMode, OverlayDiagnostics, OverlayError, StagedChange, StagedSnapshot, StagedTurns,
    TransactionHostError,
};
use vlie_sync_dispatch::path_map::SessionPaths;
use vlie_vfs::Vfs;
use vlie_workspace::SourceLayout;

use super::{CheckSettings, transaction};
use crate::{
    CheckError, Reporter, compilation_reports_with_class_files, output, render_merged_files,
};

/// The diagnostics `vlie check` reports, on a script's snapshot.
pub struct CheckAnalysis {
    /// The files of that snapshot.
    pub(super) vfs: Arc<Vfs>,
    /// Source-root placement rules of that snapshot.
    pub(super) layout: Arc<SourceLayout>,
    /// The configuration of that snapshot.
    pub(super) config: DiagnosticsConfig,
    pub(super) settings: CheckSettings,
    pub(super) prepared: Arc<Mutex<Option<transaction::Prepared>>>,
    pub(super) editor_snapshot: Option<transaction::EditorSnapshot>,
    pub(super) turns: Option<Arc<dyn StagedTurns>>,
}

#[cfg(feature = "test-utils")]
thread_local! {
    static DIAGNOSTICS_START: std::cell::RefCell<Option<std::sync::mpsc::Sender<()>>> = const { std::cell::RefCell::new(None) };
}

/// The scoped observer of a script entering diagnostic analysis.
#[cfg(feature = "test-utils")]
pub struct DiagnosticsStartObserver {
    previous: Option<std::sync::mpsc::Sender<()>>,
    _thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

#[cfg(feature = "test-utils")]
impl Drop for DiagnosticsStartObserver {
    fn drop(&mut self) {
        DIAGNOSTICS_START.with(|start| *start.borrow_mut() = self.previous.take());
    }
}

/// Observe the first diagnostic analysis entered by a fixture on this thread.
#[cfg(feature = "test-utils")]
pub fn test_observe_diagnostics_start(sender: std::sync::mpsc::Sender<()>) -> DiagnosticsStartObserver {
    DiagnosticsStartObserver {
        previous: DIAGNOSTICS_START.with(|start| start.replace(Some(sender))),
        _thread: std::marker::PhantomData,
    }
}

impl CheckAnalysis {
    /// File table of this snapshot.
    pub fn vfs(&self) -> &Vfs {
        &self.vfs
    }

    /// Configuration used by the snapshot.
    pub fn settings(&self) -> &CheckSettings {
        &self.settings
    }

    /// The analysis of a staged state, which reports on it and stages nothing
    /// further.
    pub fn staged(
        settings: CheckSettings,
        vfs: Arc<Vfs>,
        layout: Arc<SourceLayout>,
        config: DiagnosticsConfig,
    ) -> Self {
        Self {
            vfs,
            layout,
            config,
            settings,
            prepared: Arc::new(Mutex::new(None)),
            editor_snapshot: None,
            turns: None,
        }
    }

    fn input_overlays(
        &self,
        overlays: &[(PathBuf, Arc<str>)],
    ) -> Result<Vec<(PathBuf, Arc<str>)>, OverlayError> {
        overlays
            .iter()
            .map(|(path, text)| {
                self.input_path(&path.to_string_lossy())
                    .map(|path| (PathBuf::from(path), Arc::clone(text)))
                    .map_err(|error| OverlayError::Invalid(error.to_string()))
            })
            .collect()
    }

    fn reports(
        &self,
        db: &VlieDatabase,
        units: &[vlie_salsa::SourceFile],
    ) -> vlie_analysis::BatchResult {
        #[cfg(feature = "test-utils")]
        DIAGNOSTICS_START.with(|start| {
            if let Some(sender) = start.borrow_mut().take() {
                let _ = sender.send(());
            }
        });
        // A sweep over many files isn't interactive work. It takes the batch
        // workers that are free and waits for none, because this thread goes
        // through the files as well.
        let _batch = Scheduler::current()
            .filter(|(_, lane)| *lane == Lane::Interactive)
            .map(|(scheduler, _)| scheduler.enter(Lane::Batch));
        vlie_analysis::diagnostics_for(
            db,
            units,
            &vlie_analysis::Schedule::LongestFirst,
            self.settings.jobs,
        )
    }

    fn confined_target(
        &self,
        path: &str,
    ) -> Result<Option<(&'static SessionPaths, PathBuf)>, TransactionHostError> {
        let session = SessionPaths::in_worker()
            .map_err(|error| TransactionHostError::Host(Box::new(error)))?;
        let Some(session) = session else {
            return Ok(None);
        };
        let root = &self.settings.project_root;
        let resolved = session
            .model_target(root, Path::new(path))
            .and_then(|resolved| {
                session.check_workspace(&resolved)?;
                Ok(resolved)
            })
            .map_err(|error| TransactionHostError::Host(Box::new(error)))?;
        Ok(Some((session, resolved)))
    }
}

impl Analysis for CheckAnalysis {
    fn argument_path(&self, path: &str) -> Result<String, TransactionHostError> {
        let Some((session, resolved)) = self.confined_target(path)? else {
            return Ok(path.to_owned());
        };
        let root = session
            .map()
            .to_client(&self.settings.project_root)
            .map_err(|error| TransactionHostError::Host(Box::new(error)))?;
        let target = session
            .map()
            .to_client(&resolved)
            .map_err(|error| TransactionHostError::Host(Box::new(error)))?;
        let relative = target
            .strip_prefix(root)
            .map_err(|_| TransactionHostError::OutsideWorkspace)?;
        if relative.as_os_str().is_empty() {
            return Ok(".".to_owned());
        }
        Ok(vlie_core::logical_path(relative).to_string())
    }

    fn input_path(&self, path: &str) -> Result<String, TransactionHostError> {
        let Some((_, resolved)) = self.confined_target(path)? else {
            return Ok(path.to_owned());
        };
        Ok(
            vlie_core::logical_path(&crate::relativize(&resolved, &self.settings.project_root))
                .to_string(),
        )
    }

    fn transaction_path(&self, _: &str, path: &str) -> Result<String, TransactionHostError> {
        let path = self.input_path(path)?;
        transaction::path(
            &self.settings.project_root,
            &vlie_core::path_from_logical(&path),
        )
        .map(|path| vlie_core::logical_path(&path).to_string())
        .map_err(|error| TransactionHostError::Host(Box::new(error)))
    }

    fn prepare_transaction(
        &self,
        db: &VlieDatabase,
        tx: &RefactoringTransaction,
    ) -> Result<(), TransactionHostError> {
        *self.prepared.lock() = Some(
            transaction::Prepared::new(db, &self.vfs, &self.settings.project_root, tx)
                .map_err(|error| TransactionHostError::Host(Box::new(error)))?
                .with_editor(self.editor_snapshot.clone()),
        );
        Ok(())
    }

    fn transaction_code_action(
        &self,
        db: &VlieDatabase,
        code_action_id: &str,
    ) -> Result<RefactoringTransaction, TransactionHostError> {
        let workspace = db.workspace().ok_or(TransactionHostError::NoWorkspace)?;
        let ids = self.checked(db, workspace.files(db).to_vec());
        let files = ids
            .into_iter()
            .filter_map(|id| db.lookup_file(id))
            .collect::<Vec<_>>();
        let reports = self
            .reports(db, &files)
            .map_err(|error| TransactionHostError::Host(Box::new(error)))?;
        let incomplete = crate::diagnostics::incomplete_physical_files(db, &self.vfs, &reports);
        let mut found = None;
        for report in &reports {
            if incomplete.contains(&self.vfs.file_of(report.unit.file_id(db))) {
                continue;
            }
            let diagnostics =
                vlie_ide_diagnostic_reports::report_view(db, report, Some(self.config))
                    .map(|(diagnostic, _)| diagnostic)
                    .collect::<Vec<_>>();
            let options = self.format_options(db, report.unit.file_id(db));
            let fixes = vlie_ide_code_actions::code_actions::resolve_diagnostic_code_actions(
                db,
                report.unit,
                diagnostics.iter(),
                &options,
                |tx| {
                    let mut tx = tx.clone();
                    // `quickfix` code actions edit the source of the diagnostic's compilation view.
                    // Independent compilations can read the same physical source.
                    tx.file_edits.map_files(|file| self.vfs.file_of(file));
                    Some(tx)
                },
            );
            for fix in fixes.into_iter().flatten().filter(|fix| fix.id == code_action_id) {
                if found.as_ref().is_some_and(|tx| *tx != fix.edit) {
                    return Err(TransactionHostError::AmbiguousFix(code_action_id.to_owned()));
                }
                found = Some(fix.edit);
            }
        }
        found.ok_or_else(|| TransactionHostError::FixNotFound(code_action_id.to_owned()))
    }

    fn format_options(
        &self,
        db: &VlieDatabase,
        file: FileId,
    ) -> vlie_ide_edit::formatting::FormatOptions {
        db.lookup_file(file).map_or_else(
            vlie_ide_edit::formatting::FormatOptions::default,
            |file| {
                vlied_format::options_or_default(
                    &self.settings.formats,
                    &vlie_core::path_from_logical(file.path(db).as_str()),
                    file.language(db),
                )
            },
        )
    }

    fn checked(&self, db: &VlieDatabase, files: Vec<FileId>) -> Vec<FileId> {
        crate::in_working_set(db, &self.settings.project_root, &files)
    }

    fn diagnostics(
        &self,
        db: &VlieDatabase,
        files: &[FileId],
        fixes: CodeActionMode,
    ) -> Option<Vec<serde_json::Value>> {
        let project_root = &self.settings.project_root;
        // A script names a file once, and each compilation that reads it has
        // a view of its own.
        let units: Vec<vlie_salsa::SourceFile> = files
            .iter()
            .flat_map(|&file| self.vfs.ids_of(file))
            .filter_map(|id| db.lookup_file(id))
            .collect();
        let reports = self.reports(db, &units).ok()?;
        let reporter = Reporter {
            actions: (fixes == CodeActionMode::Include).then_some(vlied_edit_commands::diagnostic_actions::for_report),
            db,
            vfs: &self.vfs,
            project_root,
            config: self.config,
            formats: &self.settings.formats,
        };
        let (found, completed) = reporter.collect_reports(&reports);
        let working_set = crate::working_set_of(project_root);
        let compilation = compilation_reports_with_class_files(
            db,
            project_root,
            found.iter().map(|(file, d)| (*file, d)),
            completed.into_diagnostics(db),
            None,
            &working_set,
        );
        let mut found = render_merged_files(db, &self.vfs, found);
        found.extend(compilation);
        Some(output::json_objects(&found))
    }

    fn overlay_diagnostics(
        &self,
        overlays: &[(PathBuf, Arc<str>)],
        paths: Option<&dyn Fn(&str) -> bool>,
        cancellation: Arc<vlie_salsa::CallCancellation>,
    ) -> Result<OverlayDiagnostics, OverlayError> {
        let CheckSettings {
            project_root,
            config_path,
            jobs,
            is_base,
            editor,
            unsaved_paths,
            ..
        } = &self.settings;
        if *is_base {
            return Err(OverlayError::Invalid(
                "overlays cannot be used with `base`".to_owned(),
            ));
        }
        let _batch = Scheduler::current()
            .filter(|(_, lane)| *lane == Lane::Interactive)
            .map(|(scheduler, _)| scheduler.enter(Lane::Batch));
        let request = crate::CheckRequest {
            project_dir: project_root,
            config_path: config_path.as_deref(),
            jobs_flag: Some(jobs.threads()),
            scope: crate::CheckScope::WorkingSet,
            min_severity: None,
            reporting: crate::CheckReporting {
                strict: false,
                measure: crate::Measure::default(),
                format: vlie::cli::OutputFormat::Json,
            },
        };
        let overlays = self.input_overlays(overlays)?;
        let mut outcome = crate::overlay::check_overlays_with_filter(
            crate::overlay::OverlayContext {
                cancellation: Some(&cancellation),
                editor: editor.as_ref(),
                baseline_load: crate::BaselineLoad::Configured,
            },
            request,
            &overlays,
            paths,
            |_| {},
        ).map_err(map_overlay_error)?;
        if !unsaved_paths.is_empty() {
            let reported: rustc_hash::FxHashSet<PathBuf> = outcome
                .text_sources
                .iter()
                .map(|(path, _)| path.clone())
                .collect();
            for path in unsaved_paths.iter() {
                if path.starts_with(project_root) {
                    let rel = crate::relativize(path, project_root);
                    if !reported.contains(&rel) {
                        outcome
                            .text_sources
                            .push((rel, vlie_lsp_protocol::text_source::TextSource::Disk));
                    }
                }
            }
        }
        outcome.text_sources.sort_by(|a, b| a.0.cmp(&b.0));
        outcome.text_sources.dedup();
        let text_sources = outcome
            .text_sources
            .iter()
            .map(|(path, source)| (output::path_to_json_string(path), source.name().to_owned()))
            .collect();
        Ok(OverlayDiagnostics {
            diagnostics: output::json_objects(&outcome.diagnostics),
            text_sources,
        })
    }

    fn staged_overlay_diagnostics(
        &self,
        staged_db: &VlieDatabase,
        overlays: &[(PathBuf, Arc<str>)],
        paths: Option<&dyn Fn(&str) -> bool>,
        cancellation: Arc<vlie_salsa::CallCancellation>,
    ) -> Result<OverlayDiagnostics, OverlayError> {
        if self.settings.is_base {
            return Err(OverlayError::Invalid(
                "overlays cannot be used with `base`".to_owned(),
            ));
        }
        let _batch = Scheduler::current()
            .filter(|(_, lane)| *lane == Lane::Interactive)
            .map(|(scheduler, _)| scheduler.enter(Lane::Batch));
        let overlays = self.input_overlays(overlays)?;
        crate::overlay::check_staged_overlays(
            staged_db,
            &self.vfs,
            &self.layout,
            &self.settings,
            &overlays,
            paths,
            &cancellation,
        )
        .map_err(map_overlay_error)
    }

    fn staged_turns(&self) -> Option<&dyn StagedTurns> {
        self.turns.as_deref()
    }

    fn staged_snapshot(
        &self,
        base: &VlieDatabase,
        changes: &[StagedChange],
        cancellation: Arc<vlie_salsa::CallCancellation>,
    ) -> Result<StagedSnapshot, OverlayError> {
        if self.settings.is_base {
            return Err(OverlayError::Invalid(
                "staged snapshots cannot be used with `base`".to_owned(),
            ));
        }
        let _batch = Scheduler::current()
            .filter(|(_, lane)| *lane == Lane::Interactive)
            .map(|(scheduler, _)| scheduler.enter(Lane::Batch));
        let staged = crate::overlay::build_staged_snapshot(
            base,
            &self.vfs,
            &self.layout,
            &self.settings.project_root,
            changes,
            &cancellation,
        )
        .map_err(map_overlay_error)?;
        let analysis = CheckAnalysis::staged(
            self.settings.clone(),
            staged.vfs,
            Arc::clone(&self.layout),
            staged.config,
        );
        Ok(StagedSnapshot {
            db: staged.db,
            analysis: Some(Arc::new(analysis)),
            checked: staged.checked,
        })
    }
}

pub(super) fn map_overlay_error(error: CheckError) -> OverlayError {
    match error {
        CheckError::Overlay(err) => OverlayError::Invalid(err.to_string()),
        CheckError::Analysis(vlie_analysis::DriverError::Cancelled) => OverlayError::Cancelled,
        other => OverlayError::Failed(other.to_string()),
    }
}
