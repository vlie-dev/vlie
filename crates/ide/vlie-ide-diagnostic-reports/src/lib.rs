// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Diagnostic report merging, severity floors, compilation selection,
//! and report caching.
//!
//! The CLI and LSP share severity resolution, compilation-view merging and
//! compilation reports (REQ-3200).
//!
//! `syntax_diagnostics` and `syntax_check_diagnostics` parse a file in full
//! and run every structural check over it, so they are for files someone is
//! looking at or asked for, never for every file of a workspace. A
//! [`DiagnosticScope`] names those files, and a front end takes the files it
//! picks from the scope, so a file outside it can't reach the full-CST
//! queries by accident.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Merged diagnostics retain the winning view's fixes. | a pure data structure or algorithm | REQ-3200 | `tests/crates/vlie-ide-diagnostic-reports-tests/tests/it/diagnostics_contract.rs::merging_preserves_the_most_severe_views_payload` |
//! | The severity floor applies after rule and origin resolution. | configuration, project-model or command-line parsing | REQ-3200 | `tests/crates/vlie-ide-diagnostic-reports-tests/tests/it/diagnostics_contract.rs::reporting_applies_the_floor_after_the_override` |
//! | A partial report is never retained, so the next request computes it again. | an error path that no source file can reach | REQ-1228 | `tests/crates/vlie-ide-diagnostic-reports-tests/tests/it/diagnostic_cache_contract.rs::partial_report_is_not_cached_and_evicts_prior_entry` |
//! | Demand has a stable priority independent of insertion order. | a pure data structure or algorithm | REQ-8804 | `tests/crates/vlie-ide-diagnostic-reports-tests/tests/it/diagnostics_contract.rs::demand_prefers_open_then_requested_then_prior_report` |
//! | Explicit reporting settings override database defaults. | configuration, project-model or command-line parsing | REQ-3200 | `tests/crates/vlie-ide-diagnostic-reports-tests/tests/it/report_boundaries.rs::explicit_report_configuration_overrides_the_databases_configuration` |
//! | Generated sources report compiler errors but omit unconfigured warnings. | a pure data structure or algorithm | REQ-3200 | `tests/crates/vlie-ide-diagnostic-reports-tests/tests/it/report_boundaries.rs::unconfigured_reporting_keeps_written_findings_and_generated_errors` |
//! | Merged reports keep first-report order, labels and per-file partial flags. | a pure data structure or algorithm | REQ-3200 | `tests/crates/vlie-ide-diagnostic-reports-tests/tests/it/report_boundaries.rs::merge_keeps_first_report_order_labels_and_partial_per_file` |
//! | A report message appends compilation and partial-analysis labels in order. | a pure data structure or algorithm | REQ-3200 | `tests/crates/vlie-ide-diagnostic-reports-tests/tests/it/report_boundaries.rs::messages_include_compilation_and_partial_labels_in_order` |
//! | Workspace platform advisories survive absent compiler options. | an error path that no source file can reach | — | `tests/crates/vlie-ide-diagnostic-reports-tests/tests/it/report_boundaries.rs::platform_advisories_survive_missing_compiler_options` |
//! | Retained reports reconstruct owned findings and preserve the cap. | a pure data structure or algorithm | REQ-9897 | `tests/crates/vlie-ide-diagnostic-reports-tests/tests/it/cache_boundaries.rs::cached_report_restores_owned_diagnostics_and_cap` |
//! | Availability changes invalidate prepared reports and retained entries. | incremental recomputation | REQ-9897 | `tests/crates/vlie-ide-diagnostic-reports-tests/tests/it/cache_boundaries.rs::availability_change_discards_old_entries_and_invalidates_prepared_reports` |
//! | Removal and explicit invalidation advance the generation. | concurrency or cancellation | REQ-9897 | `tests/crates/vlie-ide-diagnostic-reports-tests/tests/it/cache_boundaries.rs::generation_changes_only_on_removal_and_explicit_invalidation` |
//! | Batch invalidation deduplicates changed files and preserves unaffected entries. | incremental recomputation | REQ-9897 | `tests/crates/vlie-ide-diagnostic-reports-tests/tests/it/cache_boundaries.rs::retain_and_batch_invalidation_preserve_unaffected_entries` |
//! | Cross-file surfaces follow signatures and Kotlin contract effects. | incremental recomputation | REQ-9897 | `tests/crates/vlie-ide-diagnostic-reports-tests/tests/it/cache_boundaries.rs::cross_file_surface_tracks_signatures_and_kotlin_contract_effects` |
//! | A direct availability switch rejects a prepared report from the previous generation. | concurrency or cancellation | REQ-9897 | `tests/crates/vlie-ide-diagnostic-reports-tests/tests/it/cache_boundaries.rs::a_direct_level_change_rejects_an_old_generations_prepared_report` |
//! | Empty availability transitions, including after a general clear, invalidate earlier prepared reports. | concurrency or cancellation | REQ-9897 | `tests/crates/vlie-ide-diagnostic-reports-tests/tests/it/cache_boundaries.rs::observing_a_new_level_while_empty_invalidates_prepared_reports` |
//! | The first observed level rejects mismatched prepared work at the same generation. | concurrency or cancellation | REQ-9897 | `tests/crates/vlie-ide-diagnostic-reports-tests/tests/it/cache_boundaries.rs::first_availability_observation_rejects_an_earlier_level_at_the_same_generation` |
//! | Module findings and compilation-specific Werror respect report scope without compiler options. | a pure data structure or algorithm | — | `tests/crates/vlie-ide-diagnostic-reports-tests/tests/it/report_boundaries.rs::module_findings_without_options_and_compilation_werror_follow_report_scope` |

mod cache;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use cache::{
    CachedReport, CrossFileSurface, DiagnosticCache, Invalidation, file_cross_file_surface,
};

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_analysis::{CompilationDiagnostic, UnitReport};
use vlie_core::FileId;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity, SourceOrigin};
use vlie_salsa::{CheckedFiles, Db, DiagnosticsConfig, FileDiagnosticsConfig, JavacOptions};

/// Why a file receives full-CST diagnostics.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Demand {
    /// An editor has the file open.
    Open,
    /// A request names the file: a pull, `vlie check`, or a code action.
    Requested,
    /// The file is closed and holds a report the editor still shows, which
    /// an edit elsewhere can change (REQ-8804).
    PriorReport,
}

/// The files that may receive full-CST diagnostics.
#[derive(Clone, Debug, Default)]
pub struct DiagnosticScope {
    open: FxHashSet<FileId>,
    requested: FxHashSet<FileId>,
    reported: FxHashSet<FileId>,
}

impl DiagnosticScope {
    /// A scope that admits no file.
    pub fn new() -> Self {
        Self::default()
    }

    /// Admit `files`, which an editor has open.
    #[must_use]
    pub fn with_open(mut self, files: impl IntoIterator<Item = FileId>) -> Self {
        self.open.extend(files);
        self
    }

    /// Admit `files`, which a request names.
    #[must_use]
    pub fn with_requested(mut self, files: impl IntoIterator<Item = FileId>) -> Self {
        self.requested.extend(files);
        self
    }

    /// Admit `files`, which are closed and hold a report the editor shows.
    #[must_use]
    pub fn with_reported(mut self, files: impl IntoIterator<Item = FileId>) -> Self {
        self.reported.extend(files);
        self
    }

    /// Why `file` receives full-CST diagnostics, or `None` when it doesn't.
    /// An open file is open whatever else asks for it, and a named file is
    /// named whether or not it held a report.
    pub fn demand(&self, file: FileId) -> Option<Demand> {
        if self.open.contains(&file) {
            Some(Demand::Open)
        } else if self.requested.contains(&file) {
            Some(Demand::Requested)
        } else if self.reported.contains(&file) {
            Some(Demand::PriorReport)
        } else {
            None
        }
    }
}

/// Resolve a source diagnostic against its file's reporting configuration.
pub fn reported_severity(
    db: &dyn Db,
    config: Option<&FileDiagnosticsConfig>,
    kind: DiagnosticKind,
    base: Severity,
    origin: SourceOrigin,
) -> Option<Severity> {
    match config {
        Some(config) => config.reported(db, kind, base, origin),
        None => origin.unconfigured_level(kind, base),
    }
}

/// Resolve each finding of one view before merging across compilations.
/// An explicit configuration overrides the file's configuration in the database;
/// `None` selects the file's configuration, or unconfigured levels if absent.
pub fn report_view<'a>(
    db: &'a dyn Db,
    report: &'a UnitReport,
    config: Option<DiagnosticsConfig>,
) -> impl Iterator<Item = (Diagnostic, Severity)> + 'a {
    let file = report.unit.file_id(db);
    let config = match config {
        Some(config) => Some(config.for_file(db, file)),
        None => vlie_salsa::diagnostics_config_for_file(db, file),
    };
    let origin = vlie_salsa::source_origin(db, file);
    report.diagnostics.iter().filter_map(move |diagnostic| {
        let kind = diagnostic.kind;
        let base = vlie_salsa::diagnostic_level(db, file, kind);
        let severity = reported_severity(db, config.as_ref(), kind, base, origin)?;
        Some((diagnostic.clone(), severity))
    })
}

/// Reporting data carried by a frontend's source finding.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct FindingMetadata<'a> {
    /// Analysis finding used to identify duplicates across views.
    pub diagnostic: &'a Diagnostic,
    /// Effective reporting severity of this view.
    pub severity: Severity,
    /// Whether this view's analysis was interrupted.
    pub partial: bool,
}

/// A merged source finding, carrying the winning view's payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergedFinding<T> {
    /// Finding and any caller-supplied rendering data or fixes.
    pub finding: T,
    /// Compilations reporting it, empty when all views report it.
    pub compilations: Vec<String>,
    /// Whether any view of this physical file was interrupted.
    pub partial: bool,
}

/// Merge reported findings by physical file, retaining the entire winning
/// view's payload (including fixes), compilation labels and first-report order.
/// The caller supplies the VFS identity and view membership of each file.
pub fn merge_reported_views<T>(
    db: &dyn Db,
    reports: impl IntoIterator<Item = (FileId, T)>,
    file_of: impl Fn(FileId) -> FileId,
    views_of: impl Fn(FileId) -> Vec<FileId>,
    metadata: impl Fn(&T) -> FindingMetadata<'_>,
) -> Vec<MergedFinding<T>> {
    let mut by_file = FxHashMap::<FileId, Vec<_>>::default();
    for (position, (id, finding)) in reports.into_iter().enumerate() {
        by_file
            .entry(file_of(id))
            .or_default()
            .push((id, (position, finding)));
    }
    let mut merged = Vec::new();
    for (file, reports) in by_file {
        let ids = views_of(file);
        let labels = vlie_analysis::views::view_labels(db, &ids);
        let incomplete = reports
            .iter()
            .any(|(_, (_, finding))| metadata(finding).partial);
        merged.extend(
            vlie_analysis::views::merge_views(
                &labels,
                reports
                    .into_iter()
                    .map(|(id, item)| (ids.iter().position(|&view| view == id).unwrap_or(0), item)),
                |(_, a), (_, b)| metadata(a).diagnostic == metadata(b).diagnostic,
                |(_, existing), (_, other)| {
                    if metadata(&other).severity < metadata(existing).severity {
                        *existing = other;
                    }
                },
            )
            .into_iter()
            .map(|((position, finding), compilations)| {
                (
                    position,
                    MergedFinding {
                        finding,
                        compilations,
                        partial: incomplete,
                    },
                )
            }),
        );
    }
    merged.sort_unstable_by_key(|(position, _)| *position);
    merged.into_iter().map(|(_, finding)| finding).collect()
}

/// Plain-text diagnostic message with multi-compilation and partial-analysis
/// labels, shared by CLI output and LSP baseline matching (`SPC-0240`).
#[must_use]
pub fn labelled_message(diagnostic: &Diagnostic, compilations: &[String], partial: bool) -> String {
    use std::fmt::Write as _;
    let mut message = diagnostic.message().into_owned();
    if !compilations.is_empty() {
        let _ = write!(message, " [only in {}]", compilations.join(", "));
    }
    if partial {
        message.push_str(" [partial analysis]");
    }
    message
}

/// A reported finding of a compilation, with its optional build descriptor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompilationReport {
    /// Build module owning the finding.
    pub module: Option<SmolStr>,
    /// Build descriptor, when one exists.
    pub descriptor: Option<PathBuf>,
    /// Analysis finding.
    pub diagnostic: Diagnostic,
    /// Effective reporting severity.
    pub severity: Severity,
    /// The javac lint category that switches the diagnostic in the javac of
    /// the compilation that found it.
    pub lint: Option<&'static str>,
}

/// Resolve compilation findings. Callers with completed class-file analysis
/// supply it and the source findings for `-Werror`; open-file delivery supplies
/// neither. A text check can restrict findings to its own module. Each finding
/// is reported at the level the database's configurations give it in the files
/// of the compilations that found it.
///
/// `include_module` filters module-owned findings (compiler options, class-file
/// findings, and `-Werror`) by the active working set before descriptor
/// grouping, while workspace-level configuration advisories
/// (`MissingPlatformLibrary`, `IncompleteClasspath`) are always kept.
pub fn report_compilations(
    db: &dyn Db,
    reported: impl IntoIterator<Item = (FileId, DiagnosticKind, Severity)>,
    class_file_diags: Option<Vec<CompilationDiagnostic>>,
    text: Option<FileId>,
    include_module: impl Fn(Option<&str>, Option<&Path>) -> bool,
) -> Vec<CompilationReport> {
    let options = db.compiler_options();
    let descriptors = options.map(|options| options.descriptors(db));
    let module_included = |module: Option<&SmolStr>| {
        let descriptor = module.and_then(|m| descriptors?.get(m).map(PathBuf::as_path));
        let model_id = module.map(|m| {
            options.map_or(m.as_str(), |options| {
                options.model_module_id(db, m.as_str())
            })
        });
        include_module(model_id, descriptor)
    };
    let mut found: Vec<CompilationDiagnostic> = vlie_analysis::compilation_diagnostics(db).to_vec();
    if let Some(class_file_diags) = class_file_diags {
        found.extend(class_file_diags);
    }
    found.retain(|c| {
        matches!(
            c.diagnostic.kind,
            DiagnosticKind::MissingPlatformLibrary | DiagnosticKind::IncompleteClasspath
        ) || module_included(c.module.as_ref())
    });
    // javac counts `-Werror`'s warnings per run, so each compilation of a
    // module, such as its `main` and its `test`, is judged on its own files
    // with its own options; a file of no known compilation is judged with
    // its module's.
    let compilation_of = |file: FileId| {
        db.file_compilations()
            .and_then(|c| c.compilation_of(db, file))
    };
    let mut findings: BTreeMap<_, (Arc<JavacOptions>, Vec<_>)> = BTreeMap::new();
    for (file, kind, severity) in reported {
        let assigned = db.module_assignments().and_then(|a| a.module_of(db, file));
        if !module_included(assigned.as_ref()) {
            continue;
        }
        let module = vlie_analysis::options_module(db, file);
        let compilation = compilation_of(file);
        findings
            .entry((module, compilation))
            .or_insert_with(|| {
                let javac = options.map_or_else(Arc::default, |options| options.of_file(db, file));
                (javac, Vec::new())
            })
            .1
            .push((kind, severity));
    }
    for ((module, compilation), (javac, findings)) in findings {
        let Some(diagnostic) = vlie_analysis::werror_diagnostic(&javac, findings) else {
            continue;
        };
        let files = match (&compilation, &module) {
            (Some(id), _) => CheckedFiles::Compilations(std::slice::from_ref(id)),
            (None, Some(module)) => CheckedFiles::Module(module),
            (None, None) => CheckedFiles::Default,
        };
        let level = vlie_salsa::compilation_level_by(db, files, diagnostic.kind, || true);
        if let Some(severity) = level {
            let finding = CompilationDiagnostic::new(module, diagnostic, severity);
            vlie_analysis::add_finding(&mut found, finding);
        }
    }
    if let Some(text) = text {
        let own = db.module_assignments().and_then(|a| a.module_of(db, text));
        // A missing platform and an incomplete classpath are faults of the
        // analysis itself, which the text's results depend on.
        found.retain(|c| {
            c.module.is_none()
                || c.module == own
                || matches!(
                    c.diagnostic.kind,
                    DiagnosticKind::MissingPlatformLibrary | DiagnosticKind::IncompleteClasspath
                )
        });
    }
    found
        .into_iter()
        .map(|c| CompilationReport {
            descriptor: c
                .module
                .as_ref()
                .and_then(|module| descriptors?.get(module).cloned()),
            module: c.module.map(|m| match options {
                Some(options) => SmolStr::new(options.model_module_id(db, m.as_str())),
                None => m,
            }),
            diagnostic: c.diagnostic,
            severity: c.severity,
            lint: c.lint,
        })
        .collect()
}
