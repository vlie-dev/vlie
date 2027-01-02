// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use rowan::TextRange;
use vlie_analysis::UnitReport;
use vlie_core::FileId;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity, SourceOrigin};
use vlie_ide_diagnostic_reports::{
    FindingMetadata, labelled_message, merge_reported_views, report_compilations, report_view,
    reported_severity,
};
use vlie_salsa::{
    ClasspathCompleteness, ClasspathInput, Compilation, CompilationId, DiagnosticsConfig,
    FileCompilations,
};
use vlie_test_mocks::TestDb;

#[test]
fn unconfigured_reporting_keeps_written_findings_and_generated_errors() {
    let db = TestDb::new();
    for severity in [
        Severity::Hint,
        Severity::Information,
        Severity::Warning,
        Severity::Error,
    ] {
        assert_eq!(
            reported_severity(
                db.db(),
                None,
                DiagnosticKind::UnusedImport,
                severity,
                SourceOrigin::Written
            ),
            Some(severity)
        );
    }
    assert_eq!(
        reported_severity(
            db.db(),
            None,
            DiagnosticKind::UnusedImport,
            Severity::Warning,
            SourceOrigin::Generated
        ),
        None
    );
    assert_eq!(
        reported_severity(
            db.db(),
            None,
            DiagnosticKind::JInternalError,
            Severity::Error,
            SourceOrigin::Generated
        ),
        Some(Severity::Error)
    );
}

#[test]
fn explicit_report_configuration_overrides_the_databases_configuration() {
    let mut db = TestDb::new();
    for language in [vlie_core::Language::Java, vlie_core::Language::Kotlin] {
        let (source, kind) = match language {
            vlie_core::Language::Java => ("class A {}", DiagnosticKind::UnusedImport),
            _ => ("class A", DiagnosticKind::KUnusedImport),
        };
        let (file, _) = db.add_file_lang(source, language);
        let diagnostic = Diagnostic::new(kind, TextRange::up_to(1.into()));
        let report = UnitReport {
            unit: file,
            diagnostics: Arc::from([diagnostic.clone()]),
            elapsed: Duration::ZERO,
            partial: false,
            capped: false,
        };
        let config = DiagnosticsConfig::new(
            db.db(),
            BTreeSet::from([kind.code().to_owned()]),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        );
        db.db_mut().set_diagnostics_config(config);
        assert!(report_view(db.db(), &report, None).next().is_none());
        let explicit = DiagnosticsConfig::new(
            db.db(),
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::from([(kind.code().to_owned(), Severity::Warning)]),
            BTreeMap::new(),
            true,
            None,
            None,
        );
        assert_eq!(
            report_view(db.db(), &report, Some(explicit)).collect::<Vec<_>>(),
            vec![(diagnostic, Severity::Warning)]
        );
    }
}

#[test]
fn merge_keeps_first_report_order_labels_and_partial_per_file() {
    let mut db = TestDb::new();
    let [a, b, separate] = [1, 2, 3].map(FileId::new);
    let main = CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let test = CompilationId {
        module: "tests".into(),
        name: "test".into(),
    };
    let comp = FileCompilations::new(
        db.db(),
        BTreeMap::from([(a, main.clone()), (b, test.clone())]),
        BTreeMap::from([
            (main, Compilation::default()),
            (test, Compilation::default()),
        ]),
    );
    db.db_mut().set_file_compilations(comp);
    let common = Diagnostic::new(DiagnosticKind::UnusedImport, TextRange::up_to(1.into()));
    let only = Diagnostic::new(DiagnosticKind::UnusedImport, TextRange::up_to(2.into()));
    let merged = merge_reported_views(
        db.db(),
        [
            (a, (common.clone(), Severity::Warning, false)),
            (separate, (only.clone(), Severity::Hint, false)),
            (b, (only.clone(), Severity::Hint, true)),
            (b, (common.clone(), Severity::Error, true)),
            (b, (only.clone(), Severity::Warning, false)),
        ],
        |id| if id == b { a } else { id },
        |id| if id == a { vec![a, b] } else { vec![id] },
        |(diagnostic, severity, partial)| FindingMetadata {
            diagnostic,
            severity: *severity,
            partial: *partial,
        },
    );
    assert_eq!(merged.len(), 3);
    assert_eq!(merged[0].finding, (common, Severity::Error, true));
    assert!(merged[0].compilations.is_empty());
    assert!(merged[0].partial);
    assert_eq!(merged[1].finding, (only.clone(), Severity::Hint, false));
    assert!(merged[1].compilations.is_empty());
    assert!(!merged[1].partial);
    assert_eq!(merged[2].finding, (only, Severity::Warning, false));
    assert_eq!(merged[2].compilations, ["tests:test"]);
    assert!(merged[2].partial);
}

#[test]
fn messages_include_compilation_and_partial_labels_in_order() {
    let finding = Diagnostic::new(DiagnosticKind::UnusedImport, TextRange::up_to(1.into()));
    let base = finding.message();
    let labels = ["app:main".to_owned(), "app:test".to_owned()];
    assert_eq!(labelled_message(&finding, &[], false), base);
    assert_eq!(
        labelled_message(&finding, &[], true),
        format!("{base} [partial analysis]")
    );
    assert_eq!(
        labelled_message(&finding, &labels, false),
        format!("{base} [only in app:main, app:test]")
    );
    assert_eq!(
        labelled_message(&finding, &labels, true),
        format!("{base} [only in app:main, app:test] [partial analysis]")
    );
}

#[test]
fn platform_advisories_survive_missing_compiler_options() {
    let mut db = TestDb::new();
    let (_, id) = db.add_java("class A {}");
    db.seal_workspace();
    let classpath = ClasspathInput::new(db.db(), Arc::from([]));
    db.db_mut().set_classpath(classpath);
    let completeness = ClasspathCompleteness::new(db.db(), BTreeSet::from([id]));
    db.db_mut().set_classpath_completeness(completeness);
    let reports = report_compilations(db.db(), [], None, None, |_, _| false);
    assert!(
        reports
            .iter()
            .any(|r| r.diagnostic.kind == DiagnosticKind::MissingPlatformLibrary)
    );
    assert!(
        reports
            .iter()
            .any(|r| r.diagnostic.kind == DiagnosticKind::IncompleteClasspath)
    );
    assert!(
        reports
            .iter()
            .all(|r| r.module.is_none() && r.descriptor.is_none())
    );
}

#[test]
fn module_findings_without_options_and_compilation_werror_follow_report_scope() {
    use vlie_analysis::CompilationDiagnostic;
    use vlie_salsa::{CompilerOptions, JavacOptions, ModuleAssignments};

    let mut db = TestDb::new();
    let (_, a) = db.add_java("class A {}");
    let (_, b) = db.add_java("class B {}");
    let (_, c) = db.add_java("class C {}");
    db.seal_workspace();
    let assignments = ModuleAssignments::new(
        db.db(),
        BTreeMap::from([(a, "core".into()), (b, "other".into()), (c, "core".into())]),
        BTreeMap::new(),
    );
    db.db_mut().set_module_assignments(assignments);
    let diagnostics = || {
        ["core", "other"]
            .map(|module| {
                CompilationDiagnostic::new(
                    Some(module.into()),
                    Diagnostic::of_compilation(
                        DiagnosticKind::ClassFileBigMajorVersion,
                        [module.into(), "70".into(), "69".into()],
                    ),
                    Severity::Warning,
                )
            })
            .to_vec()
    };
    let reported = [
        (a, DiagnosticKind::RawTypeUse, Severity::Warning),
        (b, DiagnosticKind::RawTypeUse, Severity::Warning),
    ];
    let reports = report_compilations(
        db.db(),
        reported,
        Some(diagnostics()),
        None,
        |module, descriptor| {
            assert!(descriptor.is_none());
            module == Some("core")
        },
    );
    let findings = reports
        .iter()
        .filter(|r| r.diagnostic.kind == DiagnosticKind::ClassFileBigMajorVersion)
        .collect::<Vec<_>>();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].module.as_deref(), Some("core"));
    assert!(findings[0].descriptor.is_none());
    assert!(
        !reports
            .iter()
            .any(|r| r.diagnostic.kind == DiagnosticKind::WarningsWithWerror)
    );
    let scoped = report_compilations(db.db(), reported, Some(diagnostics()), Some(b), |_, _| true);
    assert_eq!(
        scoped
            .iter()
            .filter(|r| r.diagnostic.kind == DiagnosticKind::ClassFileBigMajorVersion)
            .map(|r| r.module.as_deref())
            .collect::<Vec<_>>(),
        [Some("other")]
    );

    let main = CompilationId {
        module: "core".into(),
        name: "main".into(),
    };
    let test = CompilationId {
        module: "core".into(),
        name: "test".into(),
    };
    let table = FileCompilations::new(
        db.db(),
        BTreeMap::from([(a, main.clone()), (c, test.clone())]),
        BTreeMap::from([
            (main.clone(), Compilation::default()),
            (test.clone(), Compilation::default()),
        ]),
    );
    db.db_mut().set_file_compilations(table);
    let options = CompilerOptions::new(
        db.db(),
        BTreeMap::new(),
        BTreeMap::from([
            (
                main,
                Arc::new(JavacOptions {
                    werror: true,
                    ..Default::default()
                }),
            ),
            (test, Arc::default()),
        ]),
        Arc::default(),
        BTreeMap::from([("core".into(), "/virtual/core/pom.xml".into())]),
        Arc::from([]),
    );
    db.db_mut().set_compiler_options(options);
    let warnings = report_compilations(
        db.db(),
        [
            (a, DiagnosticKind::RawTypeUse, Severity::Warning),
            (c, DiagnosticKind::RawTypeUse, Severity::Error),
        ],
        None,
        None,
        |_, _| true,
    );
    let werror = warnings
        .iter()
        .find(|r| r.diagnostic.kind == DiagnosticKind::WarningsWithWerror)
        .unwrap();
    assert_eq!(werror.module.as_deref(), Some("core"));
    assert_eq!(
        werror.descriptor.as_deref(),
        Some(std::path::Path::new("/virtual/core/pom.xml"))
    );
    let quiet = report_compilations(
        db.db(),
        [(c, DiagnosticKind::RawTypeUse, Severity::Warning)],
        None,
        None,
        |_, _| true,
    );
    assert!(
        !quiet
            .iter()
            .any(|r| r.diagnostic.kind == DiagnosticKind::WarningsWithWerror)
    );
}
