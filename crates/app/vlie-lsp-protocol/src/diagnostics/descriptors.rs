// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build-descriptor diagnostics and canonical report identities.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use gen_lsp_types::Diagnostic as LspDiagnostic;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::LineIndex;
use vlie_salsa::{AvailabilityLevel, VlieDatabase};

use crate::position::PositionCodec;
use crate::working_set::ModuleWorkingSets;

use super::{FileReport, Rendering, convert, result_id};

/// The diagnostics of each build module's compilation as a whole, by the
/// build descriptor that shows them, each at the descriptor's start
/// (ADR-0545, REQ-9997). A module with no descriptor, the default
/// compilation's, has no file to show them on. `-Werror`'s diagnostic isn't
/// among them, because the server analyzes open files only and can't tell
/// whether a compilation has a warning.
pub fn compilation_reports(
    db: &VlieDatabase,
    rendering: Rendering,
) -> Vec<(std::path::PathBuf, FileReport)> {
    compilation_reports_in(db, rendering, &ModuleWorkingSets::default())
}

/// Like [`compilation_reports`], scoped to the modules admitted by
/// `working_sets` (`REQ-9907`).
pub fn compilation_reports_in(
    db: &VlieDatabase,
    rendering: Rendering,
    working_sets: &ModuleWorkingSets,
) -> Vec<(std::path::PathBuf, FileReport)> {
    if db.availability() < AvailabilityLevel::FullSemantic {
        return Vec::new();
    }
    let Some(options) = db.compiler_options() else {
        return Vec::new();
    };
    let descriptors = options.descriptors(db);
    let mut by_descriptor: BTreeMap<_, Vec<_>> = descriptors
        .iter()
        .filter(|(module, path)| {
            let model_id = options.model_module_id(db, module.as_str());
            working_sets.contains_module(Some(model_id), Some(path.as_path()))
        })
        .map(|(_, path)| (path.clone(), Vec::new()))
        .collect();
    for found in vlie_ide_diagnostic_reports::report_compilations(
        db,
        [],
        None,
        None,
        |module, descriptor| working_sets.contains_module(module, descriptor),
    ) {
        if let Some(path) = found.descriptor {
            by_descriptor
                .entry(path)
                .or_default()
                .push((found.diagnostic, found.severity));
        }
    }
    let lines = LineIndex::new("");
    let codec = PositionCodec::new(rendering.encoding, "", &lines);
    by_descriptor
        .into_iter()
        .map(|(path, mut diagnostics)| {
            if let Some(mut remaining) = vlie_salsa::diagnostics_config_for_path(db, &path)
                .and_then(|config| config.baseline(db))
                .and_then(|baseline| baseline.file_matcher(&path))
            {
                let mut order: Vec<usize> = (0..diagnostics.len()).collect();
                order.sort_by(|&a, &b| {
                    let (da, db_diag) = (&diagnostics[a].0, &diagnostics[b].0);
                    da.code()
                        .cmp(db_diag.code())
                        .then_with(|| da.message().cmp(&db_diag.message()))
                });
                let mut keep = vec![true; diagnostics.len()];
                for index in order {
                    let diagnostic = &diagnostics[index].0;
                    if remaining.suppress(diagnostic.code(), &diagnostic.message()) {
                        keep[index] = false;
                    }
                }
                let mut keep = keep.into_iter();
                diagnostics.retain(|_| keep.next() == Some(true));
            }
            let (items, sources): (Vec<LspDiagnostic>, Vec<Diagnostic>) = diagnostics
                .into_iter()
                .map(|(diagnostic, severity)| {
                    (
                        convert(&diagnostic, severity, &codec, rendering.markup),
                        diagnostic,
                    )
                })
                .unzip();
            let result_id = result_id(&items);
            let report = FileReport {
                items,
                sources,
                partial: false,
                result_id,
            };
            (path, report)
        })
        .collect()
}

/// What goes on a build file rather than in source: each build module's
/// compilation diagnostics, and the notice that a folder's model is stale
/// (REQ-1132) on each file of `stale`.
#[must_use]
pub fn descriptor_reports(
    db: &VlieDatabase,
    rendering: Rendering,
    stale: &BTreeSet<PathBuf>,
) -> Descriptors {
    descriptor_reports_in(db, rendering, stale, &ModuleWorkingSets::default())
}

/// Like [`descriptor_reports`], scoped to the modules admitted by
/// `working_sets` (`REQ-9907`).
#[must_use]
pub fn descriptor_reports_in(
    db: &VlieDatabase,
    rendering: Rendering,
    stale: &BTreeSet<PathBuf>,
    working_sets: &ModuleWorkingSets,
) -> Descriptors {
    let mut reports = Descriptors::default();
    for (path, report) in compilation_reports_in(db, rendering, working_sets) {
        reports.insert(path, report);
    }
    let lines = LineIndex::new("");
    let codec = PositionCodec::new(rendering.encoding, "", &lines);
    let diagnostic = Diagnostic::of_compilation(DiagnosticKind::ProjectModelStale, []);
    for path in stale {
        if let Some(mut remaining) = vlie_salsa::diagnostics_config_for_path(db, path)
            .and_then(|config| config.baseline(db))
            .and_then(|baseline| baseline.file_matcher(path))
            && remaining.suppress(diagnostic.code(), &diagnostic.message())
        {
            continue;
        }
        let report = reports.entry(path.clone());
        let severity = diagnostic.kind.default_severity();
        let item = convert(&diagnostic, severity, &codec, rendering.markup);
        report.append(vec![item], vec![diagnostic.clone()]);
    }
    reports
}

/// The reports of [`descriptor_reports`], by build file.
#[derive(Default)]
pub struct Descriptors(BTreeMap<PathBuf, (PathBuf, FileReport)>);

impl Descriptors {
    fn insert(&mut self, path: PathBuf, report: FileReport) {
        let canonical = vlie_vfs::Vfs::canonical_path(&path);
        match self.0.entry(canonical) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert((path, report));
            }
            std::collections::btree_map::Entry::Occupied(mut entry) => {
                entry.get_mut().1.append(report.items, report.sources);
            }
        }
    }

    /// Keep a canonical identity for lookup and the descriptor's own
    /// spelling for delivery. Aliases share one report.
    fn entry(&mut self, path: PathBuf) -> &mut FileReport {
        let canonical = vlie_vfs::Vfs::canonical_path(&path);
        &mut self
            .0
            .entry(canonical)
            .or_insert_with(|| (path, FileReport::empty()))
            .1
    }

    /// Take the report of the file at `path`, however the path spells it.
    pub fn take(&mut self, path: &Path) -> Option<FileReport> {
        if self.0.is_empty() {
            return None;
        }
        let key = vlie_vfs::Vfs::canonical_path(path);
        self.0.remove(&key).map(|(_, report)| report)
    }

    /// Merge a workspace source by its already canonical database path.
    /// Avoid looking up filesystem metadata for every source in a pull.
    pub fn merge_into_file(
        &mut self,
        db: &VlieDatabase,
        file: vlie_core::FileId,
        uri: &gen_lsp_types::Uri,
        report: &mut FileReport,
    ) {
        if self.0.is_empty() {
            return;
        }
        if let Some(source) = db.lookup_file(file) {
            let key = vlie_core::path_from_logical(source.path(db).as_str());
            if let Some((_, found)) = self.0.remove(&key) {
                report.append(found.items, found.sources);
            }
        } else if let Some(path) = crate::uri::to_path(uri) {
            self.merge_into(&path, report);
        }
    }

    /// Add to `report`, the diagnostics of the source file at `path`, what
    /// goes on it as a build file, because a client holds one list per file.
    pub fn merge_into(&mut self, path: &Path, report: &mut FileReport) {
        if let Some(found) = self.take(path) {
            report.append(found.items, found.sources);
        }
    }

    /// The reports left, by build file.
    pub fn into_reports(self) -> impl Iterator<Item = (PathBuf, FileReport)> {
        let mut reports: Vec<_> = self.0.into_values().collect();
        reports.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        reports.into_iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn descriptor_aliases_share_one_report() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("build.gradle.kts");
        let alias = directory.path().join("alias.kts");
        std::fs::write(&path, "plugins {}").unwrap();
        std::os::unix::fs::symlink(&path, &alias).unwrap();
        let mut descriptors = Descriptors::default();
        let mut report = FileReport::empty();
        report.items.push(LspDiagnostic::default());
        descriptors.insert(path.clone(), report);
        assert_eq!(descriptors.take(&alias).unwrap().items.len(), 1);
        assert!(descriptors.take(&path).is_none());
    }
}
