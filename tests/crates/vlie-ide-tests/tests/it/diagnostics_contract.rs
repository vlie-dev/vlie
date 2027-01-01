// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_analysis::CompilationDiagnostic;
use vlie_core::FileId;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_salsa::{DiagnosticsConfig, JavacOptions, TestDb};
use vlie_ide_diagnostic_reports::*;

#[test]
fn merging_preserves_the_most_severe_views_payload() {
    use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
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
    use vlie_core::{JavaVersion, Language, TargetVersions};
    use vlie_diagnostics::{LevelTable, PathGlobs, PathLints, PathOverride};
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
    use vlie_core::{JavaVersion, Language, TargetVersions};
    use vlie_diagnostics::{LevelTable, PathGlobs, PathLints, PathOverride};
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
    use vlie_diagnostics::{DiagnosticKind, Severity, SourceOrigin};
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

/// REQ-9907: `report_compilations` filters module-owned compiler options,
/// class-file findings, and `-Werror` by `include_module` while preserving
/// workspace-level `IncompleteClasspath` (`J33061`) and
/// `MissingPlatformLibrary` (`J33062`) advisories.
#[test]
fn report_compilations_filters_modules_and_preserves_workspace_advisories() {
    use salsa::Setter as _;
    use std::collections::BTreeSet;
    use vlie_core::Language;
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
        CompilationDiagnostic::new(
            Some(core_mod),
            Diagnostic::of_compilation(
                DiagnosticKind::ClassFileBigMajorVersion,
                [
                    SmolStr::new("CoreGate"),
                    SmolStr::new("70"),
                    SmolStr::new("69"),
                ],
            ),
            Severity::Warning,
        ),
        CompilationDiagnostic::new(
            Some(web_mod),
            Diagnostic::of_compilation(
                DiagnosticKind::ClassFileBigMajorVersion,
                [
                    SmolStr::new("WebGate"),
                    SmolStr::new("70"),
                    SmolStr::new("69"),
                ],
            ),
            Severity::Warning,
        ),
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
