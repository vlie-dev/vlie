// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_hir_context::{HirContext, HirFileContext, run_checks_on_body};
use vlie_analysis_hir_java::{java_body_checks, java_file_checks};
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_core::{JavaVersion, TargetVersions};
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_salsa::{DiagnosticsConfig, Language, LanguageVersions, SourceFile};
use vlie_test_mocks::TestDb;

pub(crate) fn fixture(source: &str, stubs: &[&str]) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    for stub in stubs {
        db.add_java(stub);
    }
    let (file, _) = db.add_file_at("src/p/Subject.java", source, Language::Java);
    db.seal_workspace();
    (db, file)
}

pub(crate) fn versions(db: &mut TestDb, java: u8, compiler: u8, preview: bool) {
    let input = LanguageVersions::new(
        db.db(),
        Default::default(),
        TargetVersions {
            java: JavaVersion(java),
            java_compiler: JavaVersion(compiler),
            java_preview: preview,
            ..TargetVersions::default()
        },
    );
    db.db_mut().set_language_versions(input);
}

pub(crate) fn enable(db: &mut TestDb, codes: &[DiagnosticKind]) {
    let config = DiagnosticsConfig::new(
        db.db(),
        Default::default(),
        Default::default(),
        codes
            .iter()
            .map(|kind| (kind.code().to_string(), Severity::Warning))
            .collect(),
        Default::default(),
        true,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(config);
}

pub(crate) fn file_check(db: &TestDb, file: SourceFile, name: &str) -> Vec<Diagnostic> {
    let check = java_file_checks()
        .iter()
        .find(|check| check.name() == name)
        .expect("registered file check");
    let mut found = Vec::new();
    check.check(&SemanticContext::new(db.db(), file), &mut found);
    assert!(
        found.iter().all(|d| check.codes().contains(&d.kind)),
        "{found:?}"
    );
    found.sort_by_key(|d| d.range.start());
    found
}

pub(crate) fn body_check(db: &TestDb, file: SourceFile, name: &str) -> Vec<Diagnostic> {
    let check = java_body_checks()
        .iter()
        .find(|check| check.name() == name)
        .expect("registered body check");
    let db = db.db();
    let shared = HirFileContext::new(db, file);
    let mut found = Vec::new();
    for func in vlie_hir_queries::file_functions(db, file) {
        let body = vlie_hir_queries::function_body(db, func);
        let inference = vlie_inference_bodies::inference(db, func);
        let cx = HirContext::new(
            db,
            func,
            &shared,
            &body,
            &inference,
            HirContext::cached_graph,
        );
        run_checks_on_body(&cx, &[*check], &mut found);
    }
    assert!(
        found.iter().all(|d| check.codes().contains(&d.kind)),
        "{found:?}"
    );
    found.sort_by_key(|d| d.range.start());
    found
}

// Owner checks emit source-map ranges with the CST's attached trivia.
// The analysis composition layer trims these ranges (REQ-3419).
pub(crate) fn slices<'a>(source: &'a str, found: &[Diagnostic]) -> Vec<&'a str> {
    found
        .iter()
        .map(|d| &source[usize::from(d.range.start())..usize::from(d.range.end())])
        .collect()
}

pub(crate) const OBJECT: &str = "package java.lang; public class Object {}";
pub(crate) const STRING: &str = "package java.lang; public final class String {}";
