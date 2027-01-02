// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated Java documentation analysis contract tests.

use std::sync::Arc;
use vlie_analysis_semantic_context::semantic::{SemanticCheck, run_semantic_checks};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_salsa::{CompilerOptions, JavacOptions, SourceFile};
use vlie_test_mocks::TestDb;
use vlie_test_support as _;

fn enable(db: &mut TestDb, kinds: &[DiagnosticKind]) {
    let config = vlie_salsa::DiagnosticsConfig::new(
        db.db(),
        Default::default(),
        Default::default(),
        kinds
            .iter()
            .map(|kind| (kind.code().to_string(), kind.default_severity()))
            .collect(),
        Default::default(),
        true,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(config);
}

fn set_javac_flags(db: &mut TestDb, flags: &[&str]) {
    let parsed = JavacOptions::parse(&flags.iter().map(|f| (*f).to_string()).collect::<Vec<_>>());
    let options = CompilerOptions::new(
        db.db(),
        Default::default(),
        Default::default(),
        Arc::new(parsed),
        Default::default(),
        Arc::default(),
    );
    db.db_mut().set_compiler_options(options);
}

fn check(db: &TestDb, file: SourceFile, rule: impl SemanticCheck + 'static) -> Vec<Diagnostic> {
    run_semantic_checks(db.db(), file, &[Box::new(rule)]).to_vec()
}

fn fixture(source: &str) -> (TestDb, SourceFile) {
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    (db, file)
}

fn findings(source: &str, rule: impl SemanticCheck + 'static) -> Vec<Diagnostic> {
    let (mut db, file) = fixture(source);
    enable(&mut db, rule.codes());
    check(&db, file, rule)
}

fn kinds(found: &[Diagnostic]) -> Vec<DiagnosticKind> {
    found.iter().map(|d| d.kind).collect()
}

fn at<'a>(source: &'a str, diagnostic: &Diagnostic) -> &'a str {
    source[diagnostic.range].trim()
}

fn throwable_fixture(source: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    for stub in [
        "package java.lang; public class Object {}",
        "package java.lang; public class Throwable {}",
        "package java.lang; public class Exception extends Throwable {}",
        "package java.lang; public class RuntimeException extends Exception {}",
        "package java.lang; public class Error extends Throwable {}",
        "package java.io; public class IOException extends java.lang.Exception {}",
    ] {
        db.add_java(stub);
    }
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(
        &mut db,
        &[
            DiagnosticKind::DocThrowsInvalid,
            DiagnosticKind::ThrowsTagForUndeclaredException,
        ],
    );
    (db, file)
}

mod doc_comment;
mod doc_comment_params;
mod doc_comment_scopes;
mod references;
mod references_links;
mod references_tags;
mod references_values;
