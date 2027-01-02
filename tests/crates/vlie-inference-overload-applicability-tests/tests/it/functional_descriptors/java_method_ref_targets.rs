// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `check_java_functional_exprs` method references targeting
//! non-functional types, intersections, and private nested classes.

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_overload_applicability::functional_descriptors::check_java_functional_exprs;
use vlie_type_model::{InferTy, Nullability, TypeKind};

use super::{
    class_ty, diag_kinds, first_cast, intersection_ty, java_setup, set_assignment_target,
    set_cast_target,
};
use crate::common::{applied_ty, context_for, find_all_exprs_sorted, resolve_class};

const DEFS: &str = "\
package p;
public interface Marker {}
public interface TwoAbstracts { void a(); void b(); }
public class Plain {
    public static void staticVoid() {}
}
";

#[test]
fn method_reference_against_non_functional_intersection_and_private_nested_class() {
    let holder = "\
package q;
public class Outer {
    private static class Secret { public static void call() {} }
}
";
    let body = "\
package p;
import q.Outer;
public class T {
    void m() {
        Object a = Plain::staticVoid;
        Object b = Plain::staticVoid;
        Object c = Plain::staticVoid;
        Object d = (Marker & Runnable) Plain::staticVoid;
        Object e = Outer.Secret::call;
    }
}
";
    let (db, sf) = java_setup(&[DEFS, holder], body);
    let d = db.db();
    let mut ctx = context_for(d, sf, 0, 0);
    ctx.record_lowering_facts = true;
    let mrefs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    let cast = first_cast(&ctx);

    let inter_ok = intersection_ty(
        d,
        &[
            class_ty(d, "p", "Marker"),
            class_ty(d, "java.lang", "Runnable"),
        ],
    );
    set_assignment_target(&mut ctx, mrefs[0], class_ty(d, "p", "Plain"));
    set_assignment_target(&mut ctx, mrefs[1], class_ty(d, "p", "Marker"));
    set_assignment_target(&mut ctx, mrefs[2], class_ty(d, "p", "TwoAbstracts"));
    set_cast_target(&mut ctx, cast, inter_ok);
    let plain_id = resolve_class(d, "p", "Plain");
    if let Expr::MethodRef {
        receiver: Some(recv),
        ..
    } = ctx.bwsm.body.exprs[mrefs[3]]
    {
        ctx.in_progress
            .record_expr(recv, InferTy::Resolved(class_ty(d, "p", "Plain")));
        ctx.in_progress.record_type_name(recv, plain_id);
    }
    let outer_id = resolve_class(d, "q", "Outer");
    let secret_id = vlie_declaration_index::declared_nested_type_id(d, outer_id, "Secret")
        .expect("Outer.Secret");
    let secret_ty = applied_ty(d, secret_id, &[], Nullability::Unknown);
    if let Expr::MethodRef {
        receiver: Some(recv),
        ..
    } = ctx.bwsm.body.exprs[mrefs[4]]
    {
        ctx.in_progress
            .record_expr(recv, InferTy::Resolved(secret_ty));
        ctx.in_progress.record_type_name(recv, secret_id);
    }
    set_assignment_target(&mut ctx, mrefs[4], class_ty(d, "java.lang", "Runnable"));

    check_java_functional_exprs(&mut ctx);
    assert_eq!(
        diag_kinds(&ctx),
        vec![
            DiagnosticKind::NotAFunctionalInterface,
            DiagnosticKind::FunctionalInterfaceWithoutAbstractMethod,
            DiagnosticKind::FunctionalInterfaceWithSeveralAbstractMethods,
            DiagnosticKind::MethodReferenceInaccessible,
        ]
    );
    for bad in [0, 1, 2, 4] {
        assert!(!ctx.sam_conversions.contains_key(&mrefs[bad]));
    }
    let (fn_ty, rec_target) = ctx.sam_conversions[&mrefs[3]];
    assert_eq!(rec_target, inter_ok);
    assert!(matches!(fn_ty.kind(d), TypeKind::Function { params, .. } if params.is_empty()));

    let mut ctx_off = context_for(d, sf, 0, 0);
    let cast_off = first_cast(&ctx_off);
    set_cast_target(&mut ctx_off, cast_off, inter_ok);
    check_java_functional_exprs(&mut ctx_off);
    assert!(ctx_off.sam_conversions.is_empty());
}
