// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_hir_queries::Expr;
use vlie_salsa::{ClasspathInput, FqName, WellKnownType};
use vlie_test_mocks::TestDb;
use vlie_type_model::{TypeArg, TypeKind};

/// The projected SAM type must survive fixup intact. A diagnostics-only
/// check can miss a capture escape in release builds, where fixup substitutes
/// the error type for the escaped type.
#[test]
fn java_method_reference_projects_wildcard_result_before_fixup() {
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let _library_cache = vlie_library_index::open_stub_cache();
    let source = include_str!(
        "../../../../../tests/diagnostics/java/10-type-inference/CaptureResultProjection_generic_method_reference.java"
    );
    let (mut db, file) = TestDb::single_java(source);
    let classpath = ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let db = db.db();
    let (func, reference) = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find_map(|func| {
            let body = vlie_hir_queries::function_body(db, func);
            let (reference, _) = body
                .body
                .exprs
                .iter()
                .find(|(_, expr)| matches!(expr, Expr::MethodRef { .. }))?;
            Some((func, reference))
        })
        .expect("the method reference in the fixture");
    let result = vlie_inference_bodies::inference(db, func);
    let ty = result
        .expr_types
        .get(reference)
        .expect("the method reference's inferred type");
    assert!(
        !ty.has_solver_state(db),
        "callback type contains solver state"
    );
    assert!(!ty.has_error(db), "callback type contains an error type");

    let TypeKind::Applied { base, args, .. } = ty.kind(db) else {
        panic!("expected Supplier<Map<Object, ?>>, got {ty:?}");
    };
    assert_eq!(
        base.fqn(db),
        FqName::from_segments("java.util.function", &["Supplier"])
    );
    let [TypeArg::Invariant(map)] = args.as_ref() else {
        panic!("expected Supplier<Map<Object, ?>>, got {ty:?}");
    };
    let TypeKind::Applied { base, args, .. } = map.kind(db) else {
        panic!("expected a projected Map, got {map:?}");
    };
    assert!(base.is(db, WellKnownType::JavaUtilMap));
    let [TypeArg::Invariant(key), value] = args.as_ref() else {
        panic!("expected Map<Object, ?>, got {map:?}");
    };
    assert!(key.is_bare(db, WellKnownType::JavaLangObject));
    assert!(
        value.is_unbounded_wildcard(db),
        "expected a wildcard, got {value:?}"
    );
}

/// The selected overloaded reference accepts an inferred Integer via
/// unboxing and widening to long. Both calls must retain their Long result.
#[test]
fn java_overloaded_method_reference_unboxes_and_widens() {
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let _library_cache = vlie_library_index::open_stub_cache();
    let source = include_str!(
        "../../../../../tests/diagnostics/java/10-type-inference/IncompatibleInferenceBounds_overloaded_reference_unboxes_and_widens_negative.java"
    );
    let (mut db, file) = TestDb::single_java(source);
    let classpath = ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let db = db.db();
    let mut call_count = 0;
    for func in vlie_hir_queries::file_functions(db, file) {
        let body = vlie_hir_queries::function_body(db, func);
        let Some((call, _)) = body.body.exprs.iter().find(
            |(_, expr)| matches!(expr, Expr::Call { method_name, .. } if method_name == "invoke"),
        ) else {
            continue;
        };
        call_count += 1;
        let result = vlie_inference_bodies::inference(db, func);
        assert!(
            !result
                .diagnostics
                .iter()
                .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::IncompatibleInferenceBounds),
            "unboxing and widening must satisfy the callback input: {:?}",
            result.diagnostics
        );
        let ty = result.expr_types.get(call).expect("the invocation's type");
        assert!(
            ty.is_bare(db, WellKnownType::JavaLangLong),
            "expected Long, got {ty:?}"
        );
    }
    assert_eq!(call_count, 2);
}
