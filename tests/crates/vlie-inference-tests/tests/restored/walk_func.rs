// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-inference-bodies/src/walk/func.rs`.

use vlie_hir_queries::FunctionLoc;
use vlie_salsa::TestDb;
use vlie_type_model::TypeKind;

#[test]
fn bound_varargs_method_ref_does_not_misclassify_as_unbound() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class String {}");
    let (sf, _) = db.add_java(
        "interface BiFunction<T, U, R> { R apply(T t, U u); }
             class A {
                 String f(String... xs) { return null; }
                 void m(A a) {
                     BiFunction<String, String, String> g = a::f;
                 }
             }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(1),
        1,
    );
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let mref = bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| {
            matches!(expr, vlie_hir_queries::Expr::MethodRef { .. }).then_some(id)
        })
        .expect("method reference expression");
    let inferred = crate::infer_compat::body_inference_with_facts(db.db(), func);
    assert!(
        inferred.result.diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        inferred.result.diagnostics
    );
    let sig = inferred
        .facts
        .intrinsic_signatures
        .get(mref)
        .copied()
        .expect("intrinsic signature for bound varargs method reference");
    let TypeKind::Function { params, .. } = sig.kind(db.db()) else {
        panic!("expected Function signature, got {:?}", sig.kind(db.db()));
    };
    assert_eq!(
        params.len(),
        2,
        "bound varargs a::f targeting BiFunction<String, String, String> must take 2 params, got {:?}",
        params
    );
}

#[test]
fn nested_java_lambdas_report_inner_invocation_deterministically() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (sf, _) = db.add_java(
        "interface Fn<T, R> { R apply(T t); }
             class A {}
             class Test {
                 static <T> void outer(Fn<A, T> f) {}
                 static <U> A inner(U seed, Fn<U, A> f) { return null; }
                 void m(boolean flag) {
                     outer(a -> inner(a, x -> { if (flag) return a; }));
                 }
             }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(2),
        2,
    );
    let bwsm = vlie_hir_queries::function_body(db.db(), func);
    let sites = vlie_hir_queries::body_sites(db.db(), func);
    let inner_call = bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            vlie_hir_queries::Expr::Call { method_name, .. } if method_name == "inner" => Some(id),
            _ => None,
        })
        .expect("inner call");
    let outer_call = bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            vlie_hir_queries::Expr::Call { method_name, .. } if method_name == "outer" => Some(id),
            _ => None,
        })
        .expect("outer call");
    let expected_at = *sites
        .java()
        .invocation_position_in_body(&inner_call)
        .expect("inner invocation position");
    let outer_at = *sites
        .java()
        .invocation_position_in_body(&outer_call)
        .expect("outer invocation position");
    assert_ne!(expected_at, outer_at);
    let result = crate::infer_compat::inference_cyclic(db.db(), func);
    let diag = result
        .diagnostics
        .iter()
        .find(|d| d.kind == vlie_diagnostics::DiagnosticKind::LambdaMissingReturnValue)
        .unwrap_or_else(|| {
            panic!(
                "expected LambdaMissingReturnValue, got {:?}",
                result.diagnostics
            )
        });
    assert_eq!(diag.reported_at(), expected_at);
}

#[test]
fn method_ref_with_error_type_arg_does_not_leak_error_in_mismatch() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.util; public class List<E> { public int size() { return 0; } }");
    let (sf, _) = db.add_java(
        "interface Runnable { void run(); }
             class Test {
                 void m() {
                     Runnable r = java.util.List<Unknown>::size;
                 }
             }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(1),
        0,
    );
    let result = crate::infer_compat::inference_cyclic(db.db(), func);
    assert!(
        !result
            .diagnostics
            .iter()
            .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::MethodReferenceNotApplicable),
        "unexpected J08010 for error-typed qualifier: {:?}",
        result.diagnostics
    );
}

#[test]
fn kotlin_case_b_suspend_fun_interface_sam_records_suspend_true() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Box
             fun interface SuspendAction {
                 suspend fun run(x: Box): Box
             }
             fun use(a: SuspendAction) {}
             fun test() {
                 use { x -> x }
             }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(3),
        0,
    );
    let inferred = crate::infer_compat::body_inference_with_facts(db.db(), func);
    let sam = inferred
        .facts
        .coercions
        .iter()
        .find(|(_, c)| c.kind == crate::infer_compat::CoercionKind::SamConversion)
        .unwrap_or_else(|| {
            panic!(
                "expected SamConversion coercion, got {:?}",
                inferred.facts.coercions
            )
        });
    assert!(
        matches!(
            sam.1.from.kind(db.db()),
            TypeKind::Function { suspend: true, .. }
        ),
        "expected suspend: true in SAM source function type, got {:?}",
        sam.1.from.kind(db.db())
    );
}
