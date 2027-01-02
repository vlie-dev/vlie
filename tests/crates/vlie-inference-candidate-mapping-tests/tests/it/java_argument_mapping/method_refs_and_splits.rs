// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`raw_generic_constructor_reference`], [`record_split_arguments`],
//! and [`type_method_ref`].

use vlie_hir_queries::Expr;
use vlie_inference_candidate_mapping::java_argument_mapping::{
    Arguments, raw_generic_constructor_reference, record_split_arguments, type_method_ref,
};
use vlie_inference_context::context::Expected;
use vlie_inference_receiver_lookup::java_invocation_parts::placeholder;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use super::{applied1, java_db, transient_capture};
use crate::common::{
    StubWalk, applied_ty, array_ty, context_for, find_all_exprs_sorted, find_expr,
    member_index_named, resolve_class,
};

#[test]
fn raw_generic_constructor_reference_filters_non_raw_non_new_and_non_generic() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.*;\n\
         class Plain { Plain() {} }\n\
         class Box<T> {\n\
             Box(T v) {}\n\
             static Box<String> make(String s) { return null; }\n\
         }\n\
         class C {\n\
             void m() {\n\
                 use(Plain::new, Box::make, Box<String>::new, \"lit\");\n\
             }\n\
             void use(Supplier<Plain> a, Function<String, Box<String>> b, Function<String, Box<String>> c, String d) {}\n\
         }",
    );
    let mut ctx = context_for(db.db(), sf, 2, 0);
    let plain_tid = resolve_class(db.db(), "p", "Plain");
    let box_tid = resolve_class(db.db(), "p", "Box");
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let plain_ty = applied_ty(db.db(), plain_tid, &[], Nullability::NotNull);
    let raw_box_ty = applied_ty(db.db(), box_tid, &[], Nullability::NotNull);
    let fn_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.util.function", "Function"),
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(raw_box_ty)],
        Nullability::NotNull,
    );
    let sup_ty = applied1(
        db.db(),
        resolve_class(db.db(), "java.util.function", "Supplier"),
        TypeArg::Invariant(plain_ty),
    );

    let mrefs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(mrefs.len(), 3);
    // Bind qualifier paths for Plain::new and Box::make.
    if let Expr::MethodRef {
        receiver: Some(r), ..
    } = ctx.bwsm.body.exprs[mrefs[0]]
    {
        ctx.in_progress.record_type_name(r, plain_tid);
        ctx.in_progress.record_expr(r, InferTy::Resolved(plain_ty));
    }
    if let Expr::MethodRef {
        receiver: Some(r), ..
    } = ctx.bwsm.body.exprs[mrefs[1]]
    {
        ctx.in_progress.record_type_name(r, box_tid);
        ctx.in_progress
            .record_expr(r, InferTy::Resolved(raw_box_ty));
    }

    // 1. Non-generic `Plain::new` -> None.
    assert!(raw_generic_constructor_reference(&ctx, mrefs[0], sup_ty).is_none());
    // 2. Non-constructor `Box::make` -> None.
    assert!(raw_generic_constructor_reference(&ctx, mrefs[1], fn_ty).is_none());
    // 3. Parameterized `Box<String>::new` (not raw) -> None.
    assert!(raw_generic_constructor_reference(&ctx, mrefs[2], fn_ty).is_none());
    // 4. Non-MethodRef expression -> None.
    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    assert!(raw_generic_constructor_reference(&ctx, lit, fn_ty).is_none());
}

#[test]
fn raw_generic_constructor_reference_builds_bounds_return_and_constructor_pairs() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.*;\n\
         class Pair<K extends Comparable<K>, V extends Number> {\n\
             Pair(K k, V v) {}\n\
         }\n\
         class VarBox<T> {\n\
             VarBox(T... items) {}\n\
         }\n\
         class C {\n\
             void m() {\n\
                 take(Pair::new, VarBox::new);\n\
             }\n\
             void take(BiFunction<String, Integer, Object> a, BiFunction<String, String, Object> b) {}\n\
         }",
    );
    let mut ctx = context_for(db.db(), sf, 2, 0);
    let pair_tid = resolve_class(db.db(), "p", "Pair");
    let varbox_tid = resolve_class(db.db(), "p", "VarBox");
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "Integer"),
        &[],
        Nullability::Unknown,
    );
    let obj_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "Object"),
        &[],
        Nullability::Unknown,
    );
    let raw_pair = applied_ty(db.db(), pair_tid, &[], Nullability::NotNull);
    let raw_varbox = applied_ty(db.db(), varbox_tid, &[], Nullability::NotNull);
    let bi_fn_tid = resolve_class(db.db(), "java.util.function", "BiFunction");
    let fn_tid = resolve_class(db.db(), "java.util.function", "Function");

    let pair_target = applied_ty(
        db.db(),
        bi_fn_tid,
        &[
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(int_ty),
            TypeArg::Invariant(obj_ty),
        ],
        Nullability::NotNull,
    );
    let varbox_two_args = applied_ty(
        db.db(),
        bi_fn_tid,
        &[
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(str_ty),
            TypeArg::Invariant(obj_ty),
        ],
        Nullability::NotNull,
    );
    let str_arr = array_ty(db.db(), str_ty);
    let varbox_array_arg = applied_ty(
        db.db(),
        fn_tid,
        &[TypeArg::Invariant(str_arr), TypeArg::Invariant(obj_ty)],
        Nullability::NotNull,
    );

    let mrefs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(mrefs.len(), 2);
    if let Expr::MethodRef {
        receiver: Some(r), ..
    } = ctx.bwsm.body.exprs[mrefs[0]]
    {
        ctx.in_progress.record_type_name(r, pair_tid);
        ctx.in_progress.record_expr(r, InferTy::Resolved(raw_pair));
    }
    if let Expr::MethodRef {
        receiver: Some(r), ..
    } = ctx.bwsm.body.exprs[mrefs[1]]
    {
        ctx.in_progress.record_type_name(r, varbox_tid);
        ctx.in_progress
            .record_expr(r, InferTy::Resolved(raw_varbox));
    }

    // Without `method_ref_resolutions`, returns NestedCall with bounds and `ret`, empty pairs.
    let before_res = raw_generic_constructor_reference(&ctx, mrefs[0], pair_target)
        .expect("expected NestedCall for Pair::new");
    assert_eq!(before_res.call, mrefs[0]);
    assert_eq!(before_res.owner, pair_tid);
    assert_eq!(before_res.declared_bounds.len(), 2);
    assert_eq!(before_res.declared_bounds[0].len(), 1);
    assert_eq!(before_res.declared_bounds[1].len(), 1);
    assert!(before_res.pairs.is_empty());
    let k0 = placeholder(db.db(), pair_tid, 0);
    let v1 = placeholder(db.db(), pair_tid, 1);
    let expected_pair_ret = applied_ty(
        db.db(),
        pair_tid,
        &[TypeArg::Invariant(k0), TypeArg::Invariant(v1)],
        Nullability::NotNull,
    );
    assert_eq!(before_res.ret, expected_pair_ret);

    // Record constructor resolution on `Pair::new`.
    let pair_ctor = member_index_named(db.db(), pair_tid, "<init>");
    ctx.in_progress
        .method_ref_resolutions
        .insert(mrefs[0], Some((pair_tid, pair_ctor)));

    // Non-SAM target (`String`) leaves `pairs` empty.
    let non_sam = raw_generic_constructor_reference(&ctx, mrefs[0], str_ty)
        .expect("expected NestedCall even for non-SAM target");
    assert!(non_sam.pairs.is_empty());

    // SAM target populates `pairs` mapping `(K, String)` and `(V, Integer)`.
    let with_sam = raw_generic_constructor_reference(&ctx, mrefs[0], pair_target)
        .expect("expected NestedCall with SAM pairs");
    assert_eq!(with_sam.pairs.len(), 2);
    assert_eq!(
        with_sam.pairs[0].0.with_nullability_stripped(db.db()),
        k0.with_nullability_stripped(db.db())
    );
    assert_eq!(with_sam.pairs[0].1, str_ty);
    assert_eq!(
        with_sam.pairs[1].0.with_nullability_stripped(db.db()),
        v1.with_nullability_stripped(db.db())
    );
    assert_eq!(with_sam.pairs[1].1, int_ty);

    // Varargs constructor `VarBox(T... items)`:
    let varbox_ctor = member_index_named(db.db(), varbox_tid, "<init>");
    ctx.in_progress
        .method_ref_resolutions
        .insert(mrefs[1], Some((varbox_tid, varbox_ctor)));
    let t0 = placeholder(db.db(), varbox_tid, 0);

    // 2 SAM params -> both bind element `T`.
    let varbox_multi = raw_generic_constructor_reference(&ctx, mrefs[1], varbox_two_args)
        .expect("expected NestedCall for VarBox::new with 2 SAM params");
    assert_eq!(varbox_multi.pairs.len(), 2);
    assert_eq!(
        varbox_multi.pairs[0].0.with_nullability_stripped(db.db()),
        t0.with_nullability_stripped(db.db())
    );
    assert_eq!(
        varbox_multi.pairs[1].0.with_nullability_stripped(db.db()),
        t0.with_nullability_stripped(db.db())
    );

    // 1 array SAM param (`String[]`) -> binds whole array `T[]`.
    let varbox_arr = raw_generic_constructor_reference(&ctx, mrefs[1], varbox_array_arg)
        .expect("expected NestedCall for VarBox::new with array SAM param");
    assert_eq!(varbox_arr.pairs.len(), 1);
    assert!(matches!(
        varbox_arr.pairs[0].0.kind(db.db()),
        TypeKind::Array(_)
    ));
    assert_eq!(varbox_arr.pairs[0].1, str_arr);
}

#[test]
fn record_split_arguments_records_poly_conditionals_and_switches_and_projects_captures() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.*;\n\
         class C {\n\
             void m(boolean flag, int k, String a, String b) {\n\
                 take(\n\
                     a,\n\
                     flag ? a : b,\n\
                     flag ? () -> a : () -> b,\n\
                     switch (k) { case 1 -> () -> a; default -> () -> b; }\n\
                 );\n\
             }\n\
             void take(String p0, String p1, Supplier<String> p2, Supplier<String> p3) {}\n\
         }",
    );
    let mut ctx = context_for(db.db(), sf, 0, 0);
    let owner = resolve_class(db.db(), "p", "C");
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let num_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "Number"),
        &[],
        Nullability::Unknown,
    );
    let sup_tid = resolve_class(db.db(), "java.util.function", "Supplier");
    let sup_str = applied1(db.db(), sup_tid, TypeArg::Invariant(str_ty));
    let cap = transient_capture(db.db(), sup_tid, 0, num_ty, None);
    let sup_cap = applied1(db.db(), sup_tid, TypeArg::Invariant(cap));
    let err_ty = Type::new_error(db.db());

    let take_call = find_expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name.as_str() == "take"),
    );
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[take_call] else {
        panic!("expected take call");
    };
    let args = args.clone();
    assert_eq!(args.len(), 4);

    if let Expr::If {
        then_branch,
        else_branch: Some(else_branch),
        ..
    } = ctx.bwsm.body.exprs[args[1]]
    {
        ctx.in_progress
            .record_expr(then_branch, InferTy::Resolved(str_ty));
        ctx.in_progress
            .record_expr(else_branch, InferTy::Resolved(str_ty));
    }

    let mapped = Arguments::of(
        &ctx,
        owner,
        &[str_ty, str_ty, sup_str, sup_cap],
        false,
        &args,
        &[str_ty, str_ty, err_ty, err_ty],
    );
    // arg 0: 1 leaf (unsplit); arg 1: 2 leaves (not met_by_form); arg 2: 2 leaves (poly cond);
    // arg 3: 2 leaves (poly switch) -> 7 pairs total.
    assert_eq!(mapped.pairs.len(), 7);

    // Return `Some(formal)` for all pairs except pair 5 where we return None, and verify
    // pair 6 supplies `sup_cap` (transient capture projected to `Supplier<? extends Number>`).
    record_split_arguments(&mut ctx, &mapped, &args, |_, pair_idx| match pair_idx {
        0 => Some(str_ty),
        1 | 2 => Some(str_ty),
        3 | 4 => Some(sup_str),
        5 => None,
        6 => Some(sup_cap),
        _ => Some(err_ty),
    });

    // arg 0 (unsplit) and arg 1 (not met_by_form) must NOT be recorded.
    assert!(ctx.in_progress.expr_tys.get(args[0]).is_none());
    assert!(ctx.in_progress.expr_tys.get(args[1]).is_none());
    // arg 2 (poly conditional) recorded as `Supplier<String>`.
    assert_eq!(
        ctx.in_progress.expr_tys.get(args[2]),
        Some(&InferTy::Resolved(sup_str))
    );
    // arg 3 (poly switch) recorded with transient capture projected out (no transient capture).
    let recorded_switch = match ctx.in_progress.expr_tys.get(args[3]) {
        Some(InferTy::Resolved(ty)) => *ty,
        other => panic!("expected resolved type on switch arg, got {other:?}"),
    };
    assert!(!recorded_switch.has_transient_capture(db.db()));
    let expected_projected = applied1(db.db(), sup_tid, TypeArg::Covariant(num_ty));
    assert_eq!(recorded_switch, expected_projected);

    // Passing error formal or empty `args` slice leaves existing records intact without panicking.
    let before = ctx.in_progress.expr_tys.get(args[2]).cloned();
    record_split_arguments(&mut ctx, &mapped, &args, |_, _| Some(err_ty));
    assert_eq!(ctx.in_progress.expr_tys.get(args[2]).cloned(), before);
    record_split_arguments(&mut ctx, &mapped, &[], |_, _| Some(sup_str));
}

#[test]
fn type_method_ref_handles_non_method_ref_bound_unbound_static_ctor_and_capture_projection() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.*;\n\
         class Helper {\n\
             static Integer parse(String s) { return null; }\n\
             void m(String s) {\n\
                 use(s::length, String::length, Helper::parse, String::new, s);\n\
             }\n\
             void use(Supplier<Integer> a, Function<String, Integer> b, Function<String, Integer> c, Supplier<String> d, String e) {}\n\
         }",
    );
    let helper_tid = resolve_class(db.db(), "p", "Helper");
    let m_idx = member_index_named(db.db(), helper_tid, "m");
    let mut ctx = context_for(db.db(), sf, 0, m_idx);
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let int_tid = resolve_class(db.db(), "java.lang", "Integer");
    let num_tid = resolve_class(db.db(), "java.lang", "Number");
    let sup_tid = resolve_class(db.db(), "java.util.function", "Supplier");
    let fn_tid = resolve_class(db.db(), "java.util.function", "Function");

    let helper_ty = applied_ty(db.db(), helper_tid, &[], Nullability::NotNull);
    let str_ty = applied_ty(db.db(), str_tid, &[], Nullability::Unknown);
    let int_ty = applied_ty(db.db(), int_tid, &[], Nullability::Unknown);
    let num_ty = applied_ty(db.db(), num_tid, &[], Nullability::Unknown);

    let sup_int = applied1(db.db(), sup_tid, TypeArg::Invariant(int_ty));
    let fn_str_int = applied_ty(
        db.db(),
        fn_tid,
        &[TypeArg::Invariant(str_ty), TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let sup_str = applied1(db.db(), sup_tid, TypeArg::Invariant(str_ty));

    let mrefs = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    assert_eq!(mrefs.len(), 4);

    // 0: bound `s::length`
    if let Expr::MethodRef {
        receiver: Some(r), ..
    } = ctx.bwsm.body.exprs[mrefs[0]]
    {
        ctx.in_progress.record_expr(r, InferTy::Resolved(str_ty));
    }
    // 1: unbound `String::length`
    if let Expr::MethodRef {
        receiver: Some(r), ..
    } = ctx.bwsm.body.exprs[mrefs[1]]
    {
        ctx.in_progress.record_type_name(r, str_tid);
        ctx.in_progress.record_expr(r, InferTy::Resolved(str_ty));
    }
    // 2: static `Helper::parse`
    if let Expr::MethodRef {
        receiver: Some(r), ..
    } = ctx.bwsm.body.exprs[mrefs[2]]
    {
        ctx.in_progress.record_type_name(r, helper_tid);
        ctx.in_progress.record_expr(r, InferTy::Resolved(helper_ty));
    }
    // 3: constructor `String::new`
    if let Expr::MethodRef {
        receiver: Some(r), ..
    } = ctx.bwsm.body.exprs[mrefs[3]]
    {
        ctx.in_progress.record_type_name(r, str_tid);
        ctx.in_progress.record_expr(r, InferTy::Resolved(str_ty));
    }

    // Push a sentinel expected type to verify stack balance across all calls.
    ctx.push_expected(Expected::Type(InferTy::Resolved(str_ty)));
    let stack_depth = ctx.expected_stack.len();

    // Non-MethodRef expression returns None without touching expr_tys or expected stack.
    let use_call = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[use_call] else {
        panic!("expected use call");
    };
    let non_ref = args[4];
    assert_eq!(
        type_method_ref::<StubWalk>(&mut ctx, non_ref, sup_str),
        None
    );
    assert!(ctx.in_progress.expr_tys.get(non_ref).is_none());
    assert_eq!(ctx.expected_stack.len(), stack_depth);

    // Bound `s::length` against `Supplier<Integer>`.
    let r0 = type_method_ref::<StubWalk>(&mut ctx, mrefs[0], sup_int);
    assert_eq!(r0, Some(sup_int));
    assert_eq!(ctx.functional_targets.get(&mrefs[0]), Some(&sup_int));
    assert_eq!(
        ctx.in_progress.expr_tys.get(mrefs[0]),
        Some(&InferTy::Resolved(sup_int))
    );
    assert_eq!(ctx.expected_stack.len(), stack_depth);

    // Unbound `String::length` against `Function<String, Integer>`.
    let r1 = type_method_ref::<StubWalk>(&mut ctx, mrefs[1], fn_str_int);
    assert_eq!(r1, Some(fn_str_int));
    assert_eq!(ctx.functional_targets.get(&mrefs[1]), Some(&fn_str_int));

    // Static `Helper::parse` against `Function<String, Integer>`.
    let r2 = type_method_ref::<StubWalk>(&mut ctx, mrefs[2], fn_str_int);
    assert_eq!(r2, Some(fn_str_int));

    // Constructor `String::new` against `Supplier<String>`.
    let r3 = type_method_ref::<StubWalk>(&mut ctx, mrefs[3], sup_str);
    assert_eq!(r3, Some(sup_str));

    // Target with transient capture: live return keeps capture, recorded expr_ty & functional_target project it.
    let cap = transient_capture(db.db(), sup_tid, 0, num_ty, None);
    let sup_cap = applied1(db.db(), sup_tid, TypeArg::Invariant(cap));
    let expected_projected = applied1(db.db(), sup_tid, TypeArg::Covariant(num_ty));

    let r_cap = type_method_ref::<StubWalk>(&mut ctx, mrefs[0], sup_cap);
    assert_eq!(r_cap, Some(sup_cap));
    assert_eq!(
        ctx.functional_targets.get(&mrefs[0]),
        Some(&expected_projected)
    );
    assert_eq!(
        ctx.in_progress.expr_tys.get(mrefs[0]),
        Some(&InferTy::Resolved(expected_projected))
    );
    assert_eq!(ctx.expected_stack.len(), stack_depth);
    ctx.pop_expected();
}

#[test]
fn type_method_ref_against_unsolved_sam_return_returns_referenced_function_signature() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.*;\n\
         class Helper {\n\
             static String make() { return \"ok\"; }\n\
             <R> void take(Supplier<R> s) {}\n\
             void m() { take(Helper::make); }\n\
         }",
    );
    let helper_tid = resolve_class(db.db(), "p", "Helper");
    let take_idx = member_index_named(db.db(), helper_tid, "take");
    let m_idx = member_index_named(db.db(), helper_tid, "m");
    let mut ctx = context_for(db.db(), sf, 0, m_idx);
    let helper_ty = applied_ty(db.db(), helper_tid, &[], Nullability::NotNull);
    let sup_tid = resolve_class(db.db(), "java.util.function", "Supplier");
    let str_tid = resolve_class(db.db(), "java.lang", "String");
    let take_owner =
        vlie_hir_queries::method_type_param_owner_in_view(db.db(), ctx.view, helper_tid, take_idx)
            .expect("expected method type param owner for take");
    let r_param = placeholder(db.db(), take_owner, 0);
    let sup_of_r = applied1(db.db(), sup_tid, TypeArg::Invariant(r_param));

    let mref = find_expr(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    if let Expr::MethodRef {
        receiver: Some(r), ..
    } = ctx.bwsm.body.exprs[mref]
    {
        ctx.in_progress.record_type_name(r, helper_tid);
        ctx.in_progress.record_expr(r, InferTy::Resolved(helper_ty));
    }

    let typed = type_method_ref::<StubWalk>(&mut ctx, mref, sup_of_r)
        .expect("expected method ref type against Supplier<R>");
    // Unsolved SAM return yields the referenced method's concrete signature `() -> String`.
    match typed.kind(db.db()) {
        TypeKind::Function { params, ret, .. } => {
            assert!(params.is_empty());
            assert!(matches!(
                ret.kind(db.db()),
                TypeKind::Applied { base, .. } if *base == str_tid
            ));
        }
        other => panic!("expected Function signature for unsolved SAM return, got {other:?}"),
    }
    assert_eq!(ctx.functional_targets.get(&mref), Some(&sup_of_r));
    assert_eq!(
        ctx.in_progress.expr_tys.get(mref),
        Some(&InferTy::Resolved(typed))
    );
}
