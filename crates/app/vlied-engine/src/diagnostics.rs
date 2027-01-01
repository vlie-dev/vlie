// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Diagnostic reporting records, path relativization, and multi-view merging.

use std::path::Path;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use vlie_core::{FileId, Language};
use vlie_diagnostics::Diagnostic;
use vlie_salsa::{DiagnosticsConfig, VlieDatabase};
use vlie_vfs::Vfs;

use crate::{fmt, output};
pub use vlied_output::{
    FileDiagnostic, RelatedLocation, STDIN_NAME, relativize, stale_model_diagnostic,
};

#[cfg(test)]
mod tests;

/// Merge the diagnostics of each file's views into one list per file: a
/// diagnostic every view reports appears once, and one only some views report
/// appears once, labelled with their compilations.
///
/// `reported` pairs each diagnostic with the file id that reported it, in
/// report order, and the result keeps the order of each diagnostic's first
/// report.
pub fn render_merged_files(
    db: &VlieDatabase,
    vfs: &Vfs,
    reported: Vec<(FileId, FileDiagnostic)>,
) -> Vec<FileDiagnostic> {
    vlie_service::diagnostics::merge_reported_views(
        db,
        reported,
        |id| vfs.file_of(id),
        |file| vfs.ids_of(file),
        |d| vlie_service::diagnostics::FindingMetadata {
            diagnostic: &d.diagnostic,
            severity: d.severity,
            partial: d.partial,
        },
    )
    .into_iter()
    .map(|merged| {
        let mut diagnostic = merged.finding;
        diagnostic.compilations = merged.compilations;
        diagnostic.partial = merged.partial;
        if merged.partial {
            diagnostic.fixes.clear();
        }
        diagnostic
    })
    .collect()
}

/// Resolves each of `diagnostic`'s related locations to a path and text; a
/// location whose file the database no longer holds is dropped.
pub fn resolve_related(
    db: &VlieDatabase,
    vfs: &Vfs,
    project_root: &Path,
    diagnostic: &Diagnostic,
) -> Vec<RelatedLocation> {
    diagnostic
        .related()
        .iter()
        .filter_map(|r| {
            let sf = db.lookup_file(r.file)?;
            Some(RelatedLocation {
                path: relativize(vfs.file_path(r.file), project_root),
                source: sf.content(db).clone(),
                range: r.range,
                message: r.message.to_string(),
            })
        })
        .collect()
}

/// What turns a file's diagnostics into reported ones: the database and the
/// VFS that name each file, the root each path is reported relative to
/// (`REQ-3217`), and the configuration that decides each severity.
#[derive(Clone, Copy)]
pub struct Reporter<'a> {
    pub fixes: bool,
    pub db: &'a VlieDatabase,
    pub vfs: &'a Vfs,
    pub project_root: &'a Path,
    pub config: DiagnosticsConfig,
    /// Resolves the format settings that lay out a quick fix's text.
    pub formats: &'a vlie_sync_dispatch::FormatConfigs,
}

/// Physical files whose analyzed compilation views cannot safely offer fixes.
pub fn incomplete_physical_files(
    db: &VlieDatabase,
    vfs: &Vfs,
    reports: &[vlie_analysis::UnitReport],
) -> FxHashSet<FileId> {
    reports
        .iter()
        .filter(|report| report.partial || report.capped)
        .map(|report| vfs.file_of(report.unit.file_id(db)))
        .collect()
}

impl Reporter<'_> {
    /// Render a complete batch of compilation views and collect its class
    /// file completion records. An incomplete sibling suppresses fixes for
    /// the physical file even when it reports no matching diagnostic.
    pub fn collect_reports(
        &self,
        reports: &[vlie_analysis::UnitReport],
    ) -> (
        Vec<(FileId, FileDiagnostic)>,
        vlie_analysis::CompletedClassFiles,
    ) {
        let incomplete = if self.fixes {
            incomplete_physical_files(self.db, self.vfs, reports)
        } else {
            FxHashSet::default()
        };
        let mut completed = vlie_analysis::CompletedClassFiles::new();
        let mut found = Vec::new();
        for report in reports {
            completed.record_report(self.db, report);
            let reporter = Self {
                fixes: self.fixes
                    && !incomplete.contains(&self.vfs.file_of(report.unit.file_id(self.db))),
                ..*self
            };
            reporter.append(report, &mut found);
        }
        (found, completed)
    }

    /// Resolves display severity and locations for a driver's file report.
    pub fn append(
        &self,
        report: &vlie_analysis::UnitReport,
        out: &mut Vec<(FileId, FileDiagnostic)>,
    ) {
        if report.diagnostics.is_empty() {
            return;
        }
        let sf = report.unit;
        let file_id = sf.file_id(self.db);
        let path = relativize(self.vfs.file_path(file_id), self.project_root);
        let source = sf.content(self.db).clone();
        let language = sf.language(self.db);
        let java_compiler = vlie_salsa::resolve_target_versions(self.db, file_id).java_compiler;
        let start = out.len();
        for (diagnostic, severity) in
            vlie_service::diagnostics::report_view(self.db, report, Some(self.config))
        {
            let reported = FileDiagnostic {
                path: path.clone(),
                source: source.clone(),
                language,
                related: resolve_related(self.db, self.vfs, self.project_root, &diagnostic),
                fixes: Vec::new(),
                lint: diagnostic.kind.javac_lint_at(java_compiler),
                diagnostic,
                partial: report.partial,
                severity,
                compilations: Vec::new(),
                module: None,
            };
            out.push((file_id, reported));
        }
        let shown = &mut out[start..];
        if self.fixes && !report.partial && !report.capped && !shown.is_empty() {
            let options =
                fmt::options_or_default(self.formats, self.vfs.file_path(file_id), language);
            let fixes = output::quick_fixes(
                self.db,
                sf,
                shown.iter().map(|(_, d)| &d.diagnostic),
                &options,
            );
            for ((_, diagnostic), fixes) in shown.iter_mut().zip(fixes) {
                diagnostic.fixes = fixes;
            }
            if path == Path::new(STDIN_NAME) {
                let document = vlie_lsp::uri::from_path(self.vfs.file_path(file_id)).0;
                for (_, diagnostic) in shown {
                    name_stdin_edits(&mut diagnostic.fixes, &document);
                }
            }
        }
    }
}

/// Keys each quick fix's edits of the text read from stdin, converted for
/// `document`, the URI of the path it was checked at, by [`STDIN_NAME`]
/// (`REQ-3225`).
pub fn name_stdin_edits(fixes: &mut [serde_json::Value], document: &str) {
    for fix in fixes {
        if let Some(changes) = fix
            .pointer_mut("/edit/changes")
            .and_then(serde_json::Value::as_object_mut)
            && let Some(edits) = changes.remove(document)
        {
            changes.insert(STDIN_NAME.to_owned(), edits);
        }
    }
}

/// The info diagnostic that the project model of `project_root` is stale
/// (REQ-1132), on the first diagnostic anchor. `changed` includes changed
/// build files or the model path for missing hashes or an older feature
/// level. `None` when no stale anchor exists or `min_severity` filters it.
pub fn compilation_reports_with_class_files<'a>(
    db: &VlieDatabase,
    project_root: &Path,
    reported: impl IntoIterator<Item = (FileId, &'a FileDiagnostic)>,
    class_file_diags: Vec<vlie_analysis::CompilationDiagnostic>,
    text: Option<FileId>,
    working_set: &vlie_workspace::WorkingSet,
) -> Vec<FileDiagnostic> {
    vlie_service::diagnostics::report_compilations(
        db,
        reported
            .into_iter()
            .map(|(file, d)| (file, d.diagnostic.kind, d.severity)),
        Some(class_file_diags),
        text,
        |module, _| working_set.includes_module(module),
    )
    .into_iter()
    .map(|report| {
        let descriptor = report
            .descriptor
            .unwrap_or_else(|| project_root.join(".vlie/project.json"));
        FileDiagnostic {
            path: relativize(&descriptor, project_root),
            source: Arc::from(""),
            language: Language::Java,
            diagnostic: report.diagnostic,
            severity: report.severity,
            lint: report.lint,
            related: Vec::new(),
            fixes: Vec::new(),
            compilations: Vec::new(),
            partial: false,
            module: Some(
                report
                    .module
                    .map_or_else(|| "default".to_string(), |m| m.to_string()),
            ),
        }
    })
    .collect()
}

/// Shared collection loop for unit tests that drive [`Reporter::append`]
/// and [`render_merged_files`] with a stub per-file diagnostic query.
#[cfg(test)]
pub fn collect_with(
    db: &VlieDatabase,
    vfs: &Vfs,
    project_root: &Path,
    file_ids: &[FileId],
    config: DiagnosticsConfig,
    query: impl Fn(&VlieDatabase, vlie_salsa::SourceFile) -> vlie_diagnostics::DiagnosticReport,
) -> Vec<FileDiagnostic> {
    let reporter = Reporter {
        fixes: false,
        db,
        vfs,
        project_root,
        config,
        formats: &vlie_sync_dispatch::FormatConfigs::default(),
    };
    let mut diagnostics = Vec::new();
    for &file_id in file_ids {
        let Some(sf) = db.lookup_file(file_id) else {
            continue;
        };
        let report = query(db, sf);
        reporter.append(
            &vlie_analysis::UnitReport {
                unit: sf,
                diagnostics: report.diagnostics,
                partial: report.partial,
                capped: report.capped,
                elapsed: std::time::Duration::ZERO,
            },
            &mut diagnostics,
        );
    }
    render_merged_files(db, vfs, diagnostics)
}
