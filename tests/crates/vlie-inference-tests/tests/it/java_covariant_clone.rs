// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_hir_queries::Expr;
use vlie_salsa::{ClasspathInput, WellKnownType};
use vlie_test_mocks::TestDb;

#[test]
fn covariant_clone_on_recursively_bounded_wildcard_receiver() {
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let _library_cache = vlie_library_index::open_stub_cache();
    let source = include_str!(
        "../../../../../tests/diagnostics/java/06-resolution/UnresolvedMethod_covariant_clone_recursive_wildcard_negative.java"
    );
    let (mut db, file) = TestDb::single_java(source);
    let classpath = ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let db = db.db();

    let (func, clone_calls) = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find_map(|func| {
            let body = vlie_hir_queries::function_body(db, func);
            let calls: Vec<_> = body
                .body
                .exprs
                .iter()
                .filter_map(|(id, expr)| match expr {
                    Expr::Call { method_name, .. } if method_name == "clone" => Some(id),
                    _ => None,
                })
                .collect();
            (!calls.is_empty()).then_some((func, calls))
        })
        .expect("method containing clone() calls in fixture");
    assert_eq!(clone_calls.len(), 3, "expected 3 clone() calls in check()");

    let result = vlie_inference_bodies::inference(db, func);
    assert!(
        result.diagnostics.is_empty(),
        "expected no inference diagnostics, got: {:?}",
        result.diagnostics
    );

    for call_id in clone_calls {
        let ty = result
            .expr_types
            .get(call_id)
            .expect("clone() call must have an inferred type");
        assert!(
            !ty.is_bare(db, WellKnownType::JavaLangObject),
            "covariant interface clone() must not fall back to java.lang.Object: {ty:?}"
        );
        assert!(
            !ty.has_error(db),
            "covariant interface clone() must not type to an error: {ty:?}"
        );
    }
}
