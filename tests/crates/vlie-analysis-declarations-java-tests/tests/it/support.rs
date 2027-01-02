// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_analysis_semantic_context::semantic::{SemanticCheck, run_semantic_checks};
use vlie_core::{JavaVersion, TargetVersions};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_salsa::{CompilerOptions, JavacOptions, LanguageVersions, SourceFile};
use vlie_test_mocks::TestDb;

pub fn set_release(db: &mut TestDb, java: JavaVersion) {
    let versions = LanguageVersions::new(
        db.db(),
        Default::default(),
        TargetVersions {
            java,
            java_compiler: java,
            ..Default::default()
        },
    );
    db.db_mut().set_language_versions(versions);
}

pub fn enable_lint(db: &mut TestDb, lint: &str) {
    let options = CompilerOptions::new(
        db.db(),
        Default::default(),
        Default::default(),
        Arc::new(JavacOptions::parse(&[format!("-Xlint:{lint}")])),
        Default::default(),
        Arc::default(),
    );
    db.db_mut().set_compiler_options(options);
}

pub fn run(
    db: &TestDb,
    file: SourceFile,
    check: impl SemanticCheck + 'static,
) -> Arc<[Diagnostic]> {
    run_semantic_checks(db.db(), file, &[Box::new(check)])
}

pub fn cases(check: impl SemanticCheck + 'static, cases: &[(&str, &[DiagnosticKind])]) {
    let checks: [Box<dyn SemanticCheck>; 1] = [Box::new(check)];
    for (source, expected) in cases {
        let (mut db, file) = TestDb::single_java(source);
        db.seal_workspace();
        let diagnostics = run_semantic_checks(db.db(), file, &checks);
        assert_kinds(&diagnostics, expected, source);
    }
}

pub fn assert_kinds(diagnostics: &[Diagnostic], expected: &[DiagnosticKind], source: &str) {
    let actual: Vec<_> = diagnostics.iter().map(|d| d.kind).collect();
    assert_eq!(actual, expected, "{source}: {diagnostics:?}");
}

pub fn diagnostic_text<'a>(source: &'a str, diagnostic: &Diagnostic) -> &'a str {
    &source[usize::from(diagnostic.range.start())..usize::from(diagnostic.range.end())]
}
