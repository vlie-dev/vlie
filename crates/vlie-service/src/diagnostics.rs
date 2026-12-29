// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared diagnostic reporting and the full-CST diagnostic scope.
//!
//! The CLI and LSP share severity resolution, compilation-view merging and
//! compilation reports (REQ-3200).
//!
//! `syntax_diagnostics` and `syntax_check_diagnostics` parse a file in full
//! and run every structural check over it, so they are for files someone is
//! looking at or asked for, never for every file of a workspace. A
//! [`DiagnosticScope`] names those files, and a front end builds each
//! diagnostic request through it, so a file outside it can't reach the
//! full-CST queries by accident.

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
use vlie_common::{Diagnostic, DiagnosticKind, DiagnosticReport, FileId, Severity, SourceOrigin};
use vlie_salsa::{
    CheckedFiles, Db, DiagnosticsConfig, FileDiagnosticsConfig, JavacOptions, SourceFile,
};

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

/// The diagnostics of `file` that `scope` allows.
///
/// A file `scope` admits gets what `full` computes, the whole pipeline's
/// answer. Any other file gets the findings of the lexer and the diet
/// parse, the two phases background indexing already runs, and `full` is
/// never called, so neither full-CST query runs for it.
pub fn compute_file_diagnostics(
    db: &dyn Db,
    file: SourceFile,
    scope: &DiagnosticScope,
    full: impl FnOnce() -> DiagnosticReport,
) -> DiagnosticReport {
    if scope.demand(file.file_id(db)).is_some() {
        return full();
    }
    let mut diagnostics = vlie_parser::queries::lexer_diagnostics(db, file).to_vec();
    diagnostics.extend(
        vlie_parser::queries::parser_diagnostics(db, file)
            .iter()
            .cloned(),
    );
    diagnostics.sort_by_key(|d| (d.range.start(), d.code()));
    DiagnosticReport {
        diagnostics: diagnostics.into(),
        partial: false,
        capped: false,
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
    let Some(options) = db.compiler_options() else {
        return Vec::new();
    };
    let descriptors = options.descriptors(db);
    let module_included = |module: Option<&SmolStr>| {
        let descriptor = module.and_then(|m| descriptors.get(m).map(PathBuf::as_path));
        let model_id = module.map(|m| options.model_module_id(db, m.as_str()));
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
            .or_insert_with(|| (options.of_file(db, file), Vec::new()))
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
            let finding = CompilationDiagnostic {
                module,
                diagnostic,
                severity,
            };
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
                .and_then(|module| descriptors.get(module).cloned()),
            module: c
                .module
                .map(|m| SmolStr::new(options.model_module_id(db, m.as_str()))),
            diagnostic: c.diagnostic,
            severity: c.severity,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::Arc;

    use parking_lot::Mutex;
    use vlie_salsa::TestDb;

    use super::*;

    fn executed(logs: &Arc<Mutex<Option<Vec<String>>>>, query: &str) -> usize {
        let needle = format!("{query}(");
        logs.lock().as_ref().map_or(0, |events| {
            events.iter().filter(|e| e.contains(&needle)).count()
        })
    }

    #[test]
    fn merging_preserves_the_most_severe_views_payload() {
        use vlie_common::{Diagnostic, DiagnosticKind, Severity};
        let db = TestDb::new();
        let first = FileId::new(1);
        let second = FileId::new(2);
        let diagnostic = Diagnostic::new(
            DiagnosticKind::UnusedImport,
            rowan::TextRange::up_to(1.into()),
        );
        let merged = merge_reported_views(
            db.db(),
            [
                (
                    first,
                    (diagnostic.clone(), Severity::Warning, "warning fix"),
                ),
                (second, (diagnostic, Severity::Error, "error fix")),
            ],
            |_| first,
            |_| vec![first, second],
            |(diagnostic, severity, _)| FindingMetadata {
                diagnostic,
                severity: *severity,
                partial: false,
            },
        );
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].finding.1, Severity::Error);
        assert_eq!(merged[0].finding.2, "error fix");
    }

    /// A module's diagnostics are off where every file of it is excluded, and
    /// have the most severe level an entry gives one of its files.
    #[test]
    fn a_modules_diagnostics_follow_the_paths_of_its_files() {
        use std::collections::{BTreeMap, BTreeSet};
        use vlie_common::{
            JavaVersion, Language, LevelTable, PathGlobs, PathLints, PathOverride, TargetVersions,
        };
        use vlie_salsa::{CompilerOptions, LanguageVersions, ModuleAssignments};

        let kind = DiagnosticKind::ObsoleteSourceLevel;
        let globs = |glob: &str| PathGlobs::compile(vec![glob.to_owned()]).unwrap();
        let entry = |glob: &str, setting| PathOverride {
            files: globs(glob),
            levels: Arc::new(LevelTable {
                rules: BTreeMap::from([(kind.code().to_owned(), setting)]),
                ..LevelTable::default()
            }),
        };
        let lints = |exclude: PathGlobs, overrides: Vec<PathOverride>| {
            PathLints::new("/p".into(), "".into(), exclude, overrides.into())
        };
        let none = PathGlobs::default;
        let level = kind.default_severity();
        for (path_lints, expected) in [
            (PathLints::default(), vec![("a", level), ("b", level)]),
            (lints(globs("a/**"), vec![]), vec![("b", level)]),
            // Another file of the module keeps the check on.
            (
                lints(globs("a/One.java"), vec![]),
                vec![("a", level), ("b", level)],
            ),
            (
                lints(
                    none(),
                    vec![
                        entry("a/One.java", Some(Severity::Error)),
                        entry("b/**", None),
                    ],
                ),
                vec![("a", Severity::Error)],
            ),
        ] {
            let mut db = TestDb::new();
            let modules = [("a", "One"), ("a", "Two"), ("b", "Three")].map(|(module, name)| {
                let (_, file) = db.add_file_at(
                    &format!("/p/{module}/{name}.java"),
                    &format!("class {name} {{}}"),
                    Language::Java,
                );
                (file, SmolStr::new(module))
            });
            db.seal_workspace();
            let assignments =
                ModuleAssignments::new(db.db(), modules.into_iter().collect(), BTreeMap::new());
            db.db_mut().set_module_assignments(assignments);
            let options = CompilerOptions::new(
                db.db(),
                ["a", "b"].map(|m| (m.into(), Arc::default())).into(),
                BTreeMap::new(),
                Arc::default(),
                BTreeMap::new(),
                Arc::from([]),
            );
            db.db_mut().set_compiler_options(options);
            let java_8 = TargetVersions {
                java: JavaVersion(8),
                ..TargetVersions::default()
            };
            let versions = LanguageVersions::new(db.db(), BTreeMap::new(), java_8);
            db.db_mut().set_language_versions(versions);
            let config = DiagnosticsConfig::builder(
                BTreeSet::new(),
                BTreeSet::new(),
                BTreeMap::new(),
                BTreeMap::new(),
                true,
                None,
                None,
            )
            .path_lints(path_lints.clone())
            .new(db.db());
            db.db_mut().set_diagnostics_config(config);
            let reports = report_compilations(db.db(), [], None, None, |_, _| true);
            let found: Vec<_> = reports
                .iter()
                .filter(|report| report.diagnostic.kind == kind)
                .filter_map(|report| Some((report.module.as_deref()?, report.severity)))
                .collect();
            assert_eq!(found, expected, "{path_lints:?}");
        }
    }

    /// A file of the build module `app`: its path, its compilation, and that
    /// compilation's Java level and javac arguments.
    type AppFile<'a> = (&'a str, &'a str, u8, &'a [&'a str]);

    /// A folder's root, its `[lint].exclude` globs, its overrides of
    /// [`DiagnosticKind::ObsoleteSourceLevel`] by glob, and its floor.
    type Folder<'a> = (
        &'a str,
        &'a [&'a str],
        &'a [(&'a str, Severity)],
        Option<Severity>,
    );

    /// The levels `app`'s obsolete source level is reported at.
    fn obsolete_level_reports(files: &[AppFile<'_>], folders: &[Folder<'_>]) -> Vec<Severity> {
        use std::collections::BTreeSet;
        use vlie_common::{
            JavaVersion, Language, LevelTable, PathGlobs, PathLints, PathOverride, TargetVersions,
        };
        use vlie_salsa::{
            Compilation, CompilationId, CompilerOptions, FileCompilations, LanguageVersions,
            ModuleAssignments,
        };

        let kind = DiagnosticKind::ObsoleteSourceLevel;
        let app = SmolStr::new("app");
        let mut db = TestDb::new();
        let mut modules = BTreeMap::new();
        let mut levels = BTreeMap::new();
        let mut compilation_of = BTreeMap::new();
        let mut compilations = BTreeMap::new();
        let mut options = BTreeMap::new();
        for (index, &(path, compilation, java, args)) in files.iter().enumerate() {
            let text = format!("class C{index} {{}}");
            let (_, file) = db.add_file_at(path, &text, Language::Java);
            let id = CompilationId {
                module: app.clone(),
                name: compilation.into(),
            };
            let args: Vec<String> = args.iter().map(|&arg| arg.to_owned()).collect();
            modules.insert(file, app.clone());
            levels.insert(
                file,
                TargetVersions {
                    java: JavaVersion(java),
                    ..TargetVersions::default()
                },
            );
            compilation_of.insert(file, id.clone());
            compilations.insert(id.clone(), Compilation::default());
            options.insert(id, Arc::new(JavacOptions::parse(&args)));
        }
        db.seal_workspace();
        let assignments = ModuleAssignments::new(db.db(), modules, BTreeMap::new());
        db.db_mut().set_module_assignments(assignments);
        let versions = LanguageVersions::new(db.db(), levels, TargetVersions::default());
        db.db_mut().set_language_versions(versions);
        let compilations = FileCompilations::new(db.db(), compilation_of, compilations);
        db.db_mut().set_file_compilations(compilations);
        let options = CompilerOptions::new(
            db.db(),
            BTreeMap::from([(app, Arc::default())]),
            options,
            Arc::default(),
            BTreeMap::new(),
            Arc::from([]),
        );
        db.db_mut().set_compiler_options(options);
        let globs =
            |globs: &[&str]| PathGlobs::compile(globs.iter().map(|&g| g.to_owned()).collect());
        let configs = folders
            .iter()
            .map(|&(root, exclude, entries, floor)| {
                let overrides = entries
                    .iter()
                    .map(|&(glob, level)| PathOverride {
                        files: globs(&[glob]).unwrap(),
                        levels: Arc::new(LevelTable {
                            rules: BTreeMap::from([(kind.code().to_owned(), Some(level))]),
                            ..LevelTable::default()
                        }),
                    })
                    .collect();
                let exclude = globs(exclude).unwrap();
                let config = DiagnosticsConfig::builder(
                    BTreeSet::new(),
                    BTreeSet::new(),
                    BTreeMap::new(),
                    BTreeMap::new(),
                    true,
                    None,
                    floor,
                )
                .path_lints(PathLints::new(root.into(), "".into(), exclude, overrides))
                .new(db.db());
                (root.into(), config)
            })
            .collect();
        db.db_mut().set_diagnostics_configs(configs);
        report_compilations(db.db(), [], None, None, |_, _| true)
            .into_iter()
            .filter(|report| report.diagnostic.kind == kind)
            .map(|report| report.severity)
            .collect()
    }

    /// A finding of one compilation has the level of that compilation's files,
    /// so another compilation of the module that doesn't have it neither
    /// raises it nor keeps it above the floor, and one two compilations share
    /// is reported once at the most severe level of the two.
    #[test]
    fn a_finding_has_the_level_of_the_compilations_that_found_it() {
        let paths = &[("main/**", Severity::Hint), ("test/**", Severity::Error)];
        let folder = |floor| [("/p", &[][..], &paths[..], floor)];
        let main = ("/p/main/A.java", "main", 8, &[][..]);
        let utf8 = &["-encoding", "UTF-8"][..];
        for (test, floor, expected) in [
            // Only `main` compiles at level 8.
            (
                ("/p/test/B.java", "test", 17, utf8),
                None,
                vec![Severity::Hint],
            ),
            (
                ("/p/test/B.java", "test", 17, utf8),
                Some(Severity::Warning),
                vec![],
            ),
            // Both do, with different options and with the same ones.
            (
                ("/p/test/B.java", "test", 8, utf8),
                None,
                vec![Severity::Error],
            ),
            (
                ("/p/test/B.java", "test", 8, &[]),
                None,
                vec![Severity::Error],
            ),
            (
                ("/p/test/B.java", "test", 8, &[]),
                Some(Severity::Warning),
                vec![Severity::Error],
            ),
        ] {
            assert_eq!(
                obsolete_level_reports(&[main, test], &folder(floor)),
                expected,
                "{test:?} with the floor {floor:?}"
            );
        }
    }

    /// A compilation with files in two workspace folders follows the settings
    /// by path of both, whichever comes first.
    #[test]
    fn a_compilation_in_two_folders_follows_the_paths_of_both() {
        let files = [
            ("/w/A.java", "main", 8, &[][..]),
            ("/x/B.java", "main", 8, &[][..]),
        ];
        let off: Folder<'_> = ("/w", &["**"], &[], None);
        let on: Folder<'_> = ("/x", &[], &[("**", Severity::Error)], None);
        for folders in [[off, on], [on, off]] {
            assert_eq!(obsolete_level_reports(&files, &folders), [Severity::Error]);
        }
        let all_off = [off, ("/x", &["**"][..], &[][..], None)];
        assert!(obsolete_level_reports(&files, &all_off).is_empty());
    }

    #[test]
    fn reporting_applies_the_floor_after_the_override() {
        use std::collections::{BTreeMap, BTreeSet};
        use vlie_common::{DiagnosticKind, Severity, SourceOrigin};
        let db = TestDb::new();
        let kind = DiagnosticKind::UnusedImport;
        let config = vlie_salsa::DiagnosticsConfig::new(
            db.db(),
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::from([(kind.code().to_string(), Severity::Warning)]),
            BTreeMap::new(),
            true,
            None,
            Some(Severity::Warning),
        );
        assert_eq!(
            reported_severity(
                db.db(),
                Some(&config.project_wide()),
                kind,
                kind.default_severity(),
                SourceOrigin::Written
            ),
            Some(Severity::Warning)
        );
        assert_eq!(
            reported_severity(
                db.db(),
                Some(&config.project_wide()),
                kind,
                kind.default_severity(),
                SourceOrigin::Generated
            ),
            None
        );
        let config = vlie_salsa::DiagnosticsConfig::new(
            db.db(),
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            Some(Severity::Warning),
        );
        assert_eq!(
            reported_severity(
                db.db(),
                Some(&config.project_wide()),
                kind,
                kind.default_severity(),
                SourceOrigin::Written
            ),
            None
        );
    }

    #[test]
    fn demand_prefers_open_then_requested_then_prior_report() {
        let [a, b, c, d] = [1, 2, 3, 4].map(FileId::new);
        let scope = DiagnosticScope::new()
            .with_open([a])
            .with_requested([a, b])
            .with_reported([a, b, c]);
        assert_eq!(scope.demand(a), Some(Demand::Open));
        assert_eq!(scope.demand(b), Some(Demand::Requested));
        assert_eq!(scope.demand(c), Some(Demand::PriorReport));
        assert_eq!(scope.demand(d), None);
        assert_eq!(DiagnosticScope::new().demand(a), None);
    }

    /// A closed file nobody asked about never runs the validator or the
    /// aggregate, and its indexing-safe findings still come back.
    #[test]
    fn a_closed_file_gets_no_full_cst_diagnostics() {
        let logs = Arc::new(Mutex::new(Some(Vec::new())));
        let mut db = TestDb::with_logs(logs.clone());
        // A varargs parameter that is not last, which only the validator
        // reports, and a stray character the lexer reports.
        let (file, id) = db.add_java("class A { void f(int... a, int b) { } }\n#\n");
        let called = Cell::new(false);
        let scope = DiagnosticScope::new().with_open([FileId::new(id.index() + 1)]);
        let found = compute_file_diagnostics(db.db(), file, &scope, || {
            called.set(true);
            DiagnosticReport {
                diagnostics: vlie_parser::queries::syntax_diagnostics(db.db(), file),
                partial: true,
                capped: false,
            }
        });
        assert!(!called.get());
        assert!(!found.partial);
        assert!(!found.diagnostics.is_empty(), "the lexer's finding is kept");
        assert_eq!(executed(&logs, "syntax_check_diagnostics"), 0);
        assert_eq!(executed(&logs, "syntax_diagnostics"), 0);
        assert_eq!(executed(&logs, "full_cst"), 0);
    }

    /// Every demand reaches the full pipeline.
    #[test]
    fn open_requested_and_reported_files_get_full_cst_diagnostics() {
        let mut db = TestDb::new();
        let (file, id) = db.add_java("class A { void f(int... a, int b) { } }\n");
        for scope in [
            DiagnosticScope::new().with_open([id]),
            DiagnosticScope::new().with_requested([id]),
            DiagnosticScope::new().with_reported([id]),
        ] {
            let called = Cell::new(false);
            let found = compute_file_diagnostics(db.db(), file, &scope, || {
                called.set(true);
                DiagnosticReport {
                    diagnostics: vlie_parser::queries::syntax_diagnostics(db.db(), file),
                    partial: true,
                    capped: false,
                }
            });
            assert!(called.get());
            assert!(found.partial);
            assert!(
                !found.diagnostics.is_empty(),
                "the validator's finding is kept"
            );
        }
    }

    /// REQ-9907: `report_compilations` filters module-owned compiler options,
    /// class-file findings, and `-Werror` by `include_module` while preserving
    /// workspace-level `IncompleteClasspath` (`J33061`) and
    /// `MissingPlatformLibrary` (`J33062`) advisories.
    #[test]
    fn report_compilations_filters_modules_and_preserves_workspace_advisories() {
        use salsa::Setter as _;
        use std::collections::BTreeSet;
        use vlie_common::Language;
        use vlie_salsa::{
            ClasspathCompleteness, ClasspathInput, CompilerOptions, ModuleAssignments,
        };

        let mut db = TestDb::new();
        let (_, core_id) = db.add_file_at("/ws/core/Core.java", "class Core {}", Language::Java);
        let (_, web_id) = db.add_file_at("/ws/web/Web.java", "class Web {}", Language::Java);
        db.seal_workspace();

        let core_mod = SmolStr::new(":core");
        let web_mod = SmolStr::new(":web");
        let root_id = SmolStr::new("/ws");

        let assignments = ModuleAssignments::new(
            db.db(),
            BTreeMap::from([(core_id, core_mod.clone()), (web_id, web_mod.clone())]),
            BTreeMap::new(),
        );
        assignments
            .set_workspace_roots(db.db_mut())
            .to(BTreeSet::from([root_id.clone()]));
        db.db_mut().set_module_assignments(assignments);

        let cp = ClasspathInput::new(db.db(), Vec::new().into());
        db.db_mut().set_classpath(cp);
        let completeness = ClasspathCompleteness::new(db.db(), BTreeSet::from([core_id]));
        db.db_mut().set_classpath_completeness(completeness);

        let core_opts = JavacOptions {
            encoding: Some(SmolStr::new("BAD_CORE")),
            ..Default::default()
        };
        let web_opts = JavacOptions {
            encoding: Some(SmolStr::new("BAD_WEB")),
            werror: true,
            ..Default::default()
        };

        let options = CompilerOptions::builder(
            BTreeMap::from([
                (core_mod.clone(), Arc::new(core_opts)),
                (web_mod.clone(), Arc::new(web_opts)),
            ]),
            BTreeMap::new(),
            Arc::default(),
            BTreeMap::from([
                (core_mod.clone(), PathBuf::from("/ws/core/pom.xml")),
                (web_mod.clone(), PathBuf::from("/ws/web/pom.xml")),
                (root_id, PathBuf::from("/ws/.vlie/project.json")),
            ]),
            Arc::from([]),
        )
        .new(db.db());
        db.db_mut().set_compiler_options(options);

        let class_file_diags = vec![
            CompilationDiagnostic {
                module: Some(core_mod),
                diagnostic: Diagnostic::of_compilation(
                    DiagnosticKind::ClassFileBigMajorVersion,
                    [
                        SmolStr::new("CoreGate"),
                        SmolStr::new("70"),
                        SmolStr::new("69"),
                    ],
                ),
                severity: Severity::Warning,
            },
            CompilationDiagnostic {
                module: Some(web_mod),
                diagnostic: Diagnostic::of_compilation(
                    DiagnosticKind::ClassFileBigMajorVersion,
                    [
                        SmolStr::new("WebGate"),
                        SmolStr::new("70"),
                        SmolStr::new("69"),
                    ],
                ),
                severity: Severity::Warning,
            },
        ];

        let reports = report_compilations(
            db.db(),
            [(web_id, DiagnosticKind::RawTypeUse, Severity::Warning)],
            Some(class_file_diags),
            None,
            |module, _| module == Some(":core"),
        );

        let kinds: Vec<_> = reports.iter().map(|r| r.diagnostic.kind).collect();
        assert!(
            kinds.contains(&DiagnosticKind::MissingPlatformLibrary),
            "workspace J33062 must be preserved: {kinds:?}"
        );
        assert!(
            kinds.contains(&DiagnosticKind::IncompleteClasspath),
            "workspace J33061 must be preserved: {kinds:?}"
        );
        assert!(
            reports.iter().any(|r| {
                r.diagnostic.kind == DiagnosticKind::UnsupportedEncoding
                    && r.module.as_deref() == Some(":core")
            }),
            "included module option error must be kept: {reports:?}"
        );
        assert!(
            reports.iter().any(|r| {
                r.diagnostic.kind == DiagnosticKind::ClassFileBigMajorVersion
                    && r.module.as_deref() == Some(":core")
            }),
            "included module class-file finding must be kept: {reports:?}"
        );
        assert!(
            !reports.iter().any(|r| r.module.as_deref() == Some(":web")),
            "excluded module options, class-file findings, and -Werror must be dropped: {reports:?}"
        );
        assert!(
            !kinds.contains(&DiagnosticKind::WarningsWithWerror),
            "excluded module -Werror must not fire: {reports:?}"
        );
    }
}
