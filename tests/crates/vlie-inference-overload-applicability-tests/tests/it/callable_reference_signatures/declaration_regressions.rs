// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression tests for JLS 15.13.1 unbound method-reference declaration searches.

use vlie_hir_queries::Expr;
use vlie_inference_context::state::{Declaration, ReferenceSite};
use vlie_inference_overload_applicability::callable_reference_signatures::ReferenceSiteOps as _;
use vlie_salsa::TestDb;
use vlie_type_model::{InferTy, Nullability};

use crate::common::{
    add_java_lang_stubs, applied_ty, context_for, find_all_exprs_sorted, member_index_named,
    resolve_class,
};

#[test]
fn unbound_zero_arg_instance_and_mismatched_static_instance_searches_return_missing() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    let (sf, _) = db.add_java(
        "package p;\n\
         public class Mismatched {\n\
             public void zeroInst() {}\n\
             public void op(Mismatched self) {}\n\
             public static void op() {}\n\
         }\n\
         public class Host {\n\
             void run() {\n\
                 Object a = Mismatched::zeroInst;\n\
                 Object b = Mismatched::op;\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let d = db.db();
    let cls_tid = resolve_class(d, "p", "Mismatched");
    let host_tid = resolve_class(d, "p", "Host");
    let cls_ty = applied_ty(d, cls_tid, &[], Nullability::Unknown);
    let mut ctx = context_for(d, sf, 1, member_index_named(d, host_tid, "run"));
    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 2);

    for &mref in &refs {
        if let Expr::MethodRef {
            receiver: Some(r), ..
        } = ctx.bwsm.body.exprs[mref]
        {
            ctx.in_progress.record_expr(r, InferTy::Resolved(cls_ty));
            ctx.in_progress.record_type_name(r, cls_tid);
        }
    }

    // JLS 15.13.1: unbound 0-arg search finds only an instance method -> Missing (not Found).
    let site_zero = ReferenceSite::compute(&ctx, refs[0], None).expect("zeroInst site");
    assert!(matches!(
        site_zero.declaration(&ctx, &[]),
        Declaration::Missing
    ));

    // JLS 15.13.1: first search finds instance `op(Mismatched)`, second search finds static `op()`
    // -> neither search produced a valid compile-time declaration -> Missing (not Ambiguous).
    let site_op = ReferenceSite::compute(&ctx, refs[1], None).expect("op site");
    assert!(matches!(
        site_op.declaration(&ctx, &[cls_ty]),
        Declaration::Missing
    ));
}

#[test]
fn exact_inner_constructor_and_method_substitute_enclosing_class_type_arguments() {
    use vlie_inference_overload_applicability::callable_reference_signatures::{
        exact_method_ref_function_type, method_ref_is_exact,
    };
    use vlie_type_model::{Type, TypeArg, TypeKind};

    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    let (sf, _) = db.add_java(
        "package p;\n\
         public class Outer<E> {\n\
             public class Inner {\n\
                 public Inner(E value) {}\n\
                 public E take(E value) { return value; }\n\
             }\n\
         }\n\
         public class Host {\n\
             void run(Outer<String>.Inner inner) {\n\
                 Object c = Outer<String>.Inner::new;\n\
                 Object m = inner::take;\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let d = db.db();
    let outer_tid = resolve_class(d, "p", "Outer");
    let inner_tid = vlie_declaration_index::declared_nested_type_id(d, outer_tid, "Inner")
        .expect("Outer.Inner");
    let host_tid = resolve_class(d, "p", "Host");
    let str_ty = applied_ty(
        d,
        resolve_class(d, "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let outer_str_ty = applied_ty(
        d,
        outer_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::Unknown,
    );
    let inner_of_outer_str = Type::new(
        d,
        TypeKind::Applied {
            base: inner_tid,
            args: Box::new([]),
            outer: Some(outer_str_ty),
        },
        Nullability::Unknown,
    );

    let mut ctx = context_for(d, sf, 1, member_index_named(d, host_tid, "run"));
    let refs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(refs.len(), 2);

    // Inner-class constructor ref `Outer<String>.Inner::new`: exact parameter `E` substitutes to `String`.
    if let Expr::MethodRef {
        receiver: Some(r), ..
    } = ctx.bwsm.body.exprs[refs[0]]
    {
        ctx.in_progress
            .record_expr(r, InferTy::Resolved(inner_of_outer_str));
    }
    let ctor_site = ReferenceSite::compute(&ctx, refs[0], Some(inner_of_outer_str))
        .expect("inner constructor site");
    ctx.reference_sites.insert(refs[0], ctor_site);
    assert!(method_ref_is_exact(&ctx, refs[0]));
    let ctor_fn =
        exact_method_ref_function_type(&ctx, refs[0]).expect("exact inner constructor fn type");
    assert!(
        matches!(ctor_fn.kind(d), TypeKind::Function { params, .. } if params.as_ref() == [str_ty]),
        "expected `(String) -> Inner`, got {:?}",
        ctx.type_printer().display_type(ctor_fn)
    );

    // Bound inner-class instance method ref `inner::take`: exact parameter `E` substitutes to `String`.
    if let Expr::MethodRef {
        receiver: Some(r), ..
    } = ctx.bwsm.body.exprs[refs[1]]
    {
        ctx.in_progress
            .record_expr(r, InferTy::Resolved(inner_of_outer_str));
    }
    let method_site =
        ReferenceSite::compute(&ctx, refs[1], Some(inner_of_outer_str)).expect("inner method site");
    ctx.reference_sites.insert(refs[1], method_site);
    assert!(method_ref_is_exact(&ctx, refs[1]));
    let method_fn =
        exact_method_ref_function_type(&ctx, refs[1]).expect("exact inner method fn type");
    assert!(
        matches!(method_fn.kind(d), TypeKind::Function { params, ret, .. } if params.as_ref() == [str_ty] && *ret == str_ty),
        "expected `(String) -> String`, got {:?}",
        ctx.type_printer().display_type(method_fn)
    );
}
