// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated Java inheritance analysis check tests.

use std::sync::Arc;

use vlie_analysis_semantic_context::semantic::{SemanticCheck, run_semantic_checks};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_salsa::{DiagnosticsConfig, Language, SourceFile};
use vlie_test_mocks::TestDb;
use vlie_test_support as _;

mod conflicts;
mod inheritance;
mod name_clash;
mod overrides;

fn database() -> TestDb {
    let mut db = TestDb::new();
    // Minimal source declarations supply the root type and its members to
    // the same resolution queries that read a project's platform classes.
    for (path, source) in [
        (
            "java/lang/Object.java",
            "package java.lang; public class Object { public int hashCode(){ return 0; } public boolean equals(Object o){ return false; } }",
        ),
        (
            "java/lang/Override.java",
            "package java.lang; public @interface Override {}",
        ),
        (
            "java/lang/Record.java",
            "package java.lang; public abstract class Record {}",
        ),
        (
            "java/lang/Enum.java",
            "package java.lang; public abstract class Enum<E> {}",
        ),
    ] {
        db.add_file_at(path, source, Language::Java);
    }
    db
}

fn check_file(
    db: &mut TestDb,
    file: SourceFile,
    check: impl SemanticCheck + 'static,
    enabled: &[DiagnosticKind],
) -> Arc<[Diagnostic]> {
    db.seal_workspace();
    let config = DiagnosticsConfig::new(
        db.db(),
        Default::default(),
        Default::default(),
        enabled
            .iter()
            .map(|kind| (kind.code().to_string(), kind.default_severity()))
            .collect(),
        Default::default(),
        true,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(config);
    run_semantic_checks(db.db(), file, &[Box::new(check)])
}

fn run(check: impl SemanticCheck + 'static, source: &str) -> Arc<[Diagnostic]> {
    let mut db = database();
    let (file, _) = db.add_java(source);
    let enabled = check.codes();
    check_file(&mut db, file, check, enabled)
}

fn assert_kinds(found: &[Diagnostic], expected: &[DiagnosticKind], source: &str) {
    let kinds: Vec<_> = found.iter().map(|d| d.kind).collect();
    assert_eq!(kinds, expected, "{source}: {found:?}");
}

fn expect(check: impl SemanticCheck + 'static, source: &str, expected: &[DiagnosticKind]) {
    assert_kinds(&run(check, source), expected, source);
}

fn selected_text<'a>(source: &'a str, diagnostic: &Diagnostic) -> &'a str {
    &source[usize::from(diagnostic.range.start())..usize::from(diagnostic.range.end())]
}
