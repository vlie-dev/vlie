// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated Java types analysis check tests.

use std::sync::Arc;

use vlie_analysis_semantic_context::semantic::{SemanticCheck, run_semantic_checks};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_salsa::{DiagnosticsConfig, Language, SourceFile};
use vlie_test_mocks::TestDb;
use vlie_test_support as _;

mod auxiliary;
mod class_file_access;
mod compatibility;
mod compatibility_limits;
mod declared_types;
mod declared_types_containers;
mod identity;
mod lambda_params;
mod overloads;
mod raw_types;
mod redundant;

fn database() -> TestDb {
    let mut db = TestDb::new();
    for (path, source) in [
        (
            "java/lang/Object.java",
            "package java.lang; public class Object {}",
        ),
        (
            "java/lang/Class.java",
            "package java.lang; public class Class<T> {}",
        ),
        (
            "java/util/Optional.java",
            "package java.util; public class Optional<T> {}",
        ),
        (
            "java/util/Collection.java",
            "package java.util; public interface Collection<E> {}",
        ),
        (
            "java/util/List.java",
            "package java.util; public interface List<E> extends Collection<E> {}",
        ),
        (
            "java/util/Map.java",
            "package java.util; public interface Map<K,V> {}",
        ),
        (
            "java/util/ArrayList.java",
            "package java.util; public class ArrayList<E> implements List<E> {}",
        ),
        (
            "java/util/HashMap.java",
            "package java.util; public class HashMap<K,V> implements Map<K,V> {}",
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

fn expect(check: impl SemanticCheck + 'static, source: &str, expected: &[DiagnosticKind]) {
    assert_kinds(&run(check, source), expected, source);
}

fn assert_kinds(found: &[Diagnostic], expected: &[DiagnosticKind], source: &str) {
    let kinds: Vec<_> = found.iter().map(|d| d.kind).collect();
    assert_eq!(kinds, expected, "{source}: {found:?}");
}

fn selected_text<'a>(source: &'a str, diagnostic: &Diagnostic) -> &'a str {
    &source[usize::from(diagnostic.range.start())..usize::from(diagnostic.range.end())]
}

fn check_disabled_visitor(db: &mut TestDb, file: SourceFile, check: &impl SemanticCheck) {
    db.seal_workspace();
    let config = DiagnosticsConfig::new(
        db.db(),
        Default::default(),
        Default::default(),
        Default::default(),
        Default::default(),
        true,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(config);
    let cx = vlie_analysis_semantic_context::semantic::SemanticContext::new(db.db(), file);
    let mut visitor = check.visitor();
    let mut out = Vec::new();
    for node in cx.cst_root().descendants() {
        visitor.visit(&node, &cx, &mut out);
    }
    visitor.finish(&cx, &mut out);
    assert!(
        out.is_empty(),
        "disabled visitor emitted diagnostics: {out:?}"
    );
}
