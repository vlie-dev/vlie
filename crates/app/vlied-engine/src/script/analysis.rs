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
pub(super) struct CheckAnalysis {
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

impl CheckAnalysis {
    /// The analysis of a staged state, which reports on it and stages nothing
    /// further.
    pub(super) fn staged(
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
            fixes: fixes == CodeActionMode::Include,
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
        let mut session = crate::WorkspaceSession::default();
        session.set_cancellation(Some(cancellation));
        session.set_editor(editor.clone());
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
        let mut outcome = session
            .check_overlays_with_filter(request, &overlays, paths, |_| {})
            .map_err(map_overlay_error)?;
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
                            .push((rel, vlie_lsp::session::TextSource::Disk));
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

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use serde_json::Map;
    use vlie_runtime::evaluation::{EvalMode, Verify};
    use vlie_script::{Arguments, Attached, Script};

    use super::super::ScriptWorkspace;

    fn configured_workspace() -> (tempfile::TempDir, ScriptWorkspace) {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("dep")).unwrap();
        for (path, text) in [
            (
                "A.java",
                "import static dep.Statics.value;\nclass A{Helper field;int x=value;}\n",
            ),
            (
                "B.kt",
                "import dep.First as Alias\nclass B{val field:Later?=null;val alias:Alias?=null}\n",
            ),
            (
                "dep/Statics.java",
                "package dep; public class Statics { public static int value; }",
            ),
            ("dep/Helper.java", "package dep; public class Helper {}"),
            ("dep/First.kt", "package dep\nclass First"),
            ("dep/Later.kt", "package dep\nclass Later"),
        ] {
            std::fs::write(root.path().join(path), text).unwrap();
        }
        let config = root.path().join("explicit.toml");
        std::fs::write(&config, "[format.java]\nindent_width=2\nstatic_imports=\"first\"\n[format.kotlin]\nindent_width=3\nalias_imports=\"last\"\n").unwrap();
        let workspace = ScriptWorkspace::open(
            root.path(),
            Some(&config),
            &[],
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        (root, workspace)
    }

    fn shared_java_workspace() -> (tempfile::TempDir, ScriptWorkspace) {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("src/p")).unwrap();
        std::fs::create_dir_all(root.path().join("src/q")).unwrap();
        std::fs::create_dir(root.path().join(".vlie")).unwrap();
        std::fs::write(
            root.path().join("src/p/Single.java"),
            "package p; public class Single {}\n",
        )
        .unwrap();
        std::fs::write(
            root.path().join("src/q/Use.java"),
            "package q; class Use { Single field; }\n",
        )
        .unwrap();
        let model = serde_json::json!({"version":3, "model_features":vlie_sync_dispatch::MODEL_FEATURES,
            "build_files":{}, "module_edges_complete":true,
            "modules":[{"id":"app", "path":".", "source_roots":[{"path":"src","kind":"source","language":"java"}],
                "compilations":[
                    {"name":"main","target_platform":"jvm","source_roots":["src"],"scopes":["main"],"classpath":[]},
                    {"name":"alt","target_platform":"jvm","source_roots":["src"],"scopes":["alt"],"classpath":[]}
                ]}]
        });
        std::fs::write(root.path().join(".vlie/project.json"), model.to_string()).unwrap();
        let workspace =
            ScriptWorkspace::open(root.path(), None, &[], &AtomicBool::new(false), |_| {}).unwrap();
        (root, workspace)
    }

    #[test]
    fn script_fix_collapses_equal_edits_from_independent_compilation_views() {
        use vlie_script::Analysis;
        let (_root, workspace) = shared_java_workspace();
        let revision = workspace.live.revision();
        let file = revision
            .vfs
            .lookup(&workspace.check.project_root.join("src/q/Use.java"))
            .unwrap();
        let ids = revision.vfs.ids_of(file);
        assert_eq!(ids.len(), 2);
        assert_ne!(
            vlie_salsa::declaring_file(&revision.db, ids[0]),
            vlie_salsa::declaring_file(&revision.db, ids[1])
        );
        let staged = super::CheckAnalysis::staged(
            workspace.check,
            revision.vfs,
            revision.layout,
            revision.config,
        );
        let tx = staged
            .transaction_code_action(&revision.db, "add-import:p.Single")
            .expect("equal edits of one physical source are one offered fix");
        assert_eq!(tx.file_edits.len(), 1);
        assert_eq!(tx.file_edits[0].file, file);
        let diagnostics = staged
            .diagnostics(&revision.db, &[file], vlie_script::CodeActionMode::Include)
            .unwrap();
        assert!(
            diagnostics.iter().any(|finding| finding["codeActions"]
                .as_array()
                .is_some_and(|fixes| fixes.iter().any(|fix| fix["id"] == "add-import:p.Single"))),
            "{diagnostics:?}"
        );
        let sf = revision.db.lookup_file(file).unwrap();
        assert!(
            vlie_ide_edit::transaction::apply(sf.content(&revision.db), &tx.file_edits[0].edits)
                .contains("import p.Single;")
        );
    }

    #[test]
    fn script_fix_refuses_a_physical_file_with_any_incomplete_view() {
        use vlie_salsa::Db;
        use vlie_script::{Analysis, TransactionHostError};
        let (_root, workspace) = shared_java_workspace();
        let revision = workspace.live.revision();
        let path = workspace.check.project_root.join("src/q/Use.java");
        let file = revision.vfs.lookup(&path).unwrap();
        let ids = revision.vfs.ids_of(file);
        assert_eq!(ids.len(), 2);
        let capped = revision.db.lookup_file(ids[1]).unwrap();
        revision.db.full_parse_observations().record(
            ids[1],
            capped.content_hash(&revision.db),
            std::time::Duration::from_secs(6),
        );
        let report = vlie_analysis::compute_file_diagnostics(
            &revision.db,
            capped,
            vlie_salsa::AvailabilityLevel::FullSemantic,
        );
        assert!(report.capped && !report.partial);
        let staged = super::CheckAnalysis::staged(
            workspace.check,
            revision.vfs,
            revision.layout,
            revision.config,
        );
        let result = staged.transaction_code_action(&revision.db, "add-import:p.Single");
        assert!(
            matches!(result, Err(TransactionHostError::FixNotFound(_))),
            "{result:?}"
        );
        let diagnostics = staged
            .diagnostics(&revision.db, &[file], vlie_script::CodeActionMode::Include)
            .unwrap();
        assert!(!diagnostics.is_empty());
        assert!(
            diagnostics
                .iter()
                .all(|finding| finding["codeActions"].as_array().is_some_and(Vec::is_empty)),
            "{diagnostics:?}"
        );
    }

    #[test]
    fn script_format_uses_explicit_language_settings() {
        let (_root, workspace) = configured_workspace();
        let script = Script::text("inline", "tx.format(['A.java', 'B.kt'])")
            .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
        let result = workspace
            .run(
                &script,
                Arguments::Json(&Map::new()),
                None,
                Attached::Nothing,
                &AtomicBool::new(false),
            )
            .result
            .unwrap();
        let diff = result.transaction_report.unwrap().diff;
        assert!(diff.contains("+  Helper field;"), "{diff}");
        assert!(diff.contains("+   val field: Later? = null"), "{diff}");
    }

    #[test]
    fn staged_analysis_keeps_explicit_language_settings() {
        use vlie_core::{AliasImports, StaticImports};
        use vlie_script::Analysis;

        let (_root, workspace) = configured_workspace();
        let revision = workspace.live.revision();
        let staged = super::CheckAnalysis::staged(
            workspace.check,
            revision.vfs,
            revision.layout,
            revision.config,
        );
        let java = staged
            .vfs
            .lookup(&staged.settings.project_root.join("A.java"))
            .unwrap();
        let kotlin = staged
            .vfs
            .lookup(&staged.settings.project_root.join("B.kt"))
            .unwrap();
        let java = staged.format_options(&revision.db, java);
        let kotlin = staged.format_options(&revision.db, kotlin);
        assert_eq!(java.indent_width, 2);
        assert_eq!(java.imports.static_imports, StaticImports::First);
        assert_eq!(kotlin.indent_width, 3);
        assert_eq!(kotlin.imports.alias_imports, AliasImports::Last);
    }
}
