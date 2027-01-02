// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for callable-reference direct vs. adapted probing (concrete and
//! generic deferred references, `substitute_callable_inputs`, reflection and
//! SAM callable targets, bound/unbound references, and unknown fallthrough) in
//! `kotlin_call_applicability`.

use vlie_hir_queries::Expr;
use vlie_inference_call_selection::kotlin_call_selection::KotlinSelection;
use vlie_type_model::{InferTy, TypeArg};

use crate::common::{StubWalk, find_all_exprs_sorted, fn_ty};

use super::{
    error_ty, find_call, find_method_ref, kotlin_db, kotlin_db_with_annotations, kt_applied,
    kt_int, kt_string, kt_ty, top_level_candidates, top_level_fn_context,
};

#[test]
fn concrete_callable_ref_direct_match_vs_inapplicable_and_non_functional_target() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun inc(x: Int): Int = x\n\
         fun takeIntFn(f: (Int) -> Int) {}\n\
         fun takeStrFn(f: (String) -> Int) {}\n\
         fun takeString(s: String) {}\n\
         fun takeInt(n: Int) {}\n\
         fun caller() {\n\
             takeIntFn(::inc)\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let ref_expr = find_method_ref(&ctx, "inc");
    let int_ty = kt_int(d);
    let ref_ty = fn_ty(d, None, &[int_ty], int_ty, false);

    let sel_ok = KotlinSelection::among::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeIntFn"),
        &[ref_ty],
        &[ref_expr],
    );
    assert_eq!(sel_ok.applicable().len(), 1);

    let sel_wrong_fn = KotlinSelection::among::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeStrFn"),
        &[ref_ty],
        &[ref_expr],
    );
    assert!(sel_wrong_fn.applicable().is_empty());

    let sel_str = KotlinSelection::among::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeString"),
        &[ref_ty],
        &[ref_expr],
    );
    assert!(sel_str.applicable().is_empty());

    let sel_int = KotlinSelection::among::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeInt"),
        &[ref_ty],
        &[ref_expr],
    );
    assert!(sel_int.applicable().is_empty());
}

#[test]
fn concrete_callable_ref_adapted_by_default_argument_loses_to_direct() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun withDefault(x: Int, y: Int = 1): Int = x\n\
         fun dispatch(f: (Int, Int) -> Int) {}\n\
         fun dispatch(f: (Int) -> Int) {}\n\
         fun caller() {\n\
             dispatch(::withDefault)\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let ref_expr = find_method_ref(&ctx, "withDefault");
    let err = error_ty(d);
    let cands = top_level_candidates(&ctx, sf, "dispatch");
    assert_eq!(cands.len(), 2);

    let adapted_only =
        KotlinSelection::among::<StubWalk>(&ctx, vec![cands[1].clone()], &[err], &[ref_expr]);
    assert_eq!(adapted_only.applicable().len(), 1);

    let combined = KotlinSelection::among::<StubWalk>(&ctx, cands, &[err], &[ref_expr]);
    assert_eq!(combined.applicable().len(), 1);
    assert!(combined.settles_on_first(&ctx));
}

#[test]
fn concrete_callable_ref_adapted_by_unit_coercion_vararg_and_suspend() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun produce(): Int = 1\n\
         fun sum(vararg xs: Int): Int = 0\n\
         fun takeUnit(f: () -> Unit) {}\n\
         fun takeInt(f: () -> Int) {}\n\
         fun takeTwoInts(f: (Int, Int) -> Int) {}\n\
         fun takeSuspend(f: suspend () -> Int) {}\n\
         fun caller() {\n\
             takeUnit(::produce)\n\
             takeTwoInts(::sum)\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let prod_ref = find_method_ref(&ctx, "produce");
    let sum_ref = find_method_ref(&ctx, "sum");
    let err = error_ty(d);

    let unit_cand = top_level_candidates(&ctx, sf, "takeUnit")
        .pop()
        .expect("unit");
    let int_cand = top_level_candidates(&ctx, sf, "takeInt")
        .pop()
        .expect("int");
    assert_eq!(
        KotlinSelection::among::<StubWalk>(&ctx, vec![unit_cand.clone()], &[err], &[prod_ref])
            .applicable()
            .len(),
        1
    );
    let unit_vs_direct =
        KotlinSelection::among::<StubWalk>(&ctx, vec![unit_cand, int_cand], &[err], &[prod_ref]);
    assert_eq!(unit_vs_direct.applicable().len(), 1);
    assert_eq!(
        unit_vs_direct
            .applicable_candidate()
            .expect("winner")
            .method_name
            .as_str(),
        "takeInt"
    );

    let vararg_sel = KotlinSelection::among::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeTwoInts"),
        &[err],
        &[sum_ref],
    );
    assert_eq!(vararg_sel.applicable().len(), 1);

    let susp_cand = top_level_candidates(&ctx, sf, "takeSuspend")
        .pop()
        .expect("suspend");
    let direct_cand = top_level_candidates(&ctx, sf, "takeInt")
        .pop()
        .expect("direct");
    assert_eq!(
        KotlinSelection::among::<StubWalk>(&ctx, vec![susp_cand.clone()], &[err], &[prod_ref])
            .applicable()
            .len(),
        1
    );
    let susp_vs_direct =
        KotlinSelection::among::<StubWalk>(&ctx, vec![susp_cand, direct_cand], &[err], &[prod_ref]);
    assert_eq!(susp_vs_direct.applicable().len(), 1);
    assert_eq!(
        susp_vs_direct
            .applicable_candidate()
            .expect("winner")
            .method_name
            .as_str(),
        "takeInt"
    );
}

#[test]
fn bound_and_unbound_callable_references_on_class_members() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         class Box {\n\
             fun label(): String = \"\"\n\
         }\n\
         fun takeBound(f: () -> String) {}\n\
         fun takeWrongBound(f: () -> Int) {}\n\
         fun takeUnbound(f: (Box) -> String) {}\n\
         fun caller(b: Box) {\n\
             takeBound(b::label)\n\
             takeUnbound(Box::label)\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let mut ctx = top_level_fn_context(d, sf, "caller");
    let box_ty = kt_ty(d, "app", "Box");
    let err = error_ty(d);

    let refs = find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, Expr::MethodRef { method_name, .. } if method_name.as_str() == "label"),
    );
    assert_eq!(refs.len(), 2);
    let bound_ref = refs[0];
    let unbound_ref = refs[1];

    if let Expr::MethodRef {
        receiver: Some(recv),
        ..
    } = ctx.bwsm.body.exprs[bound_ref]
    {
        ctx.in_progress.record_expr(recv, InferTy::Resolved(box_ty));
    } else {
        panic!("expected bound receiver on b::label");
    }

    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeBound"),
            &[err],
            &[bound_ref],
        )
        .applicable()
        .len(),
        1
    );
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeWrongBound"),
            &[err],
            &[bound_ref],
        )
        .applicable()
        .is_empty()
    );
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeUnbound"),
            &[err],
            &[unbound_ref],
        )
        .applicable()
        .len(),
        1
    );
}

#[test]
fn unresolved_callable_reference_falls_through_unknown_to_type_assignability() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun takeFn(f: (Int) -> String) {}\n\
         fun caller() {\n\
             takeFn(::missingFn)\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let missing_ref = find_method_ref(&ctx, "missingFn");
    let int_ty = kt_int(d);
    let str_ty = kt_string(d);

    let ok_ty = fn_ty(d, None, &[int_ty], str_ty, false);
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeFn"),
            &[ok_ty],
            &[missing_ref],
        )
        .applicable()
        .len(),
        1
    );

    let bad_ty = fn_ty(d, None, &[str_ty], int_ty, false);
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeFn"),
            &[bad_ty],
            &[missing_ref],
        )
        .applicable()
        .is_empty()
    );
}

#[test]
fn generic_deferred_callable_ref_uses_partial_solve_and_reports_bound_violation() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun intToStr(n: Int): String = \"\"\n\
         fun <T, R> applyRef(x: T, f: (T) -> R): R = f(x)\n\
         fun <T : Number, R> applyNum(x: T, f: (T) -> R): R = f(x)\n\
         fun fallback(x: String, f: Any) {}\n\
         fun caller() {\n\
             applyRef(1, ::intToStr)\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let (call_id, args) = find_call(&ctx, "applyRef");
    let int_ty = kt_int(d);
    let str_ty = kt_string(d);
    let err = error_ty(d);

    let sel_ok = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "applyRef"),
        call_id,
        &[InferTy::Resolved(int_ty), InferTy::Resolved(err)],
        &args,
        &[],
    );
    assert_eq!(sel_ok.applicable().len(), 1);

    let sel_mismatch = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "applyRef"),
        call_id,
        &[InferTy::Resolved(str_ty), InferTy::Resolved(err)],
        &args,
        &[],
    );
    assert!(sel_mismatch.applicable().is_empty());

    let mut bad_concrete = top_level_candidates(&ctx, sf, "fallback")
        .pop()
        .expect("fallback");
    bad_concrete.params = vec![int_ty, int_ty];
    let num_cand = top_level_candidates(&ctx, sf, "applyNum")
        .pop()
        .expect("applyNum");
    let sel_bound = KotlinSelection::among::<StubWalk>(
        &ctx,
        vec![bad_concrete, num_cand],
        &[str_ty, err],
        &args,
    );
    assert!(sel_bound.applicable().is_empty());
    assert_eq!(
        sel_bound
            .typed_candidate(2)
            .expect("recovery candidate")
            .method_name
            .as_str(),
        "applyNum"
    );
}

#[test]
fn generic_deferred_callable_ref_reflection_and_sam_substitute_inputs_only() {
    let mut db = kotlin_db_with_annotations();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun intLen(n: Int): String = \"\"\n\
         fun interface Mapper<A, B> { fun map(a: A): B }\n\
         fun <T, R> readFn(x: T, p: kotlin.reflect.KFunction1<T, R>): R = p.invoke(x)\n\
         fun <T, R> runSam(x: T, m: Mapper<T, R>): R = m.map(x)\n\
         fun <T, R> onlyRef(f: (T) -> R) {}\n\
         fun caller() {\n\
             readFn(1, ::intLen)\n\
             runSam(1, ::intLen)\n\
             onlyRef(::intLen)\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let int_ty = kt_int(d);
    let str_ty = kt_string(d);
    let err = error_ty(d);

    let (fn_call, fn_args) = find_call(&ctx, "readFn");
    let sel_fn = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "readFn"),
        fn_call,
        &[InferTy::Resolved(int_ty), InferTy::Resolved(err)],
        &fn_args,
        &[],
    );
    assert_eq!(sel_fn.applicable().len(), 1);

    let sel_fn_bad = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "readFn"),
        fn_call,
        &[InferTy::Resolved(str_ty), InferTy::Resolved(err)],
        &fn_args,
        &[],
    );
    assert!(sel_fn_bad.applicable().is_empty());

    let (sam_call, sam_args) = find_call(&ctx, "runSam");
    let sel_sam = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "runSam"),
        sam_call,
        &[InferTy::Resolved(int_ty), InferTy::Resolved(err)],
        &sam_args,
        &[],
    );
    assert_eq!(sel_sam.applicable().len(), 1);

    let sel_sam_bad = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "runSam"),
        sam_call,
        &[InferTy::Resolved(str_ty), InferTy::Resolved(err)],
        &sam_args,
        &[],
    );
    assert!(sel_sam_bad.applicable().is_empty());

    let (only_call, only_args) = find_call(&ctx, "onlyRef");
    let sel_only = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "onlyRef"),
        only_call,
        &[InferTy::Resolved(err)],
        &only_args,
        &[],
    );
    assert_eq!(sel_only.applicable().len(), 1);
}

#[test]
fn callable_ref_to_reflection_kfunction1_target_applies_and_rejects_mismatch() {
    let mut db = kotlin_db_with_annotations();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun inc(x: Int): Int = x\n\
         fun takeKFn(f: kotlin.reflect.KFunction1<Int, Int>) {}\n\
         fun takeWrongKFn(f: kotlin.reflect.KFunction1<String, Int>) {}\n\
         fun caller() {\n\
             takeKFn(::inc)\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let ref_expr = find_method_ref(&ctx, "inc");
    let int_ty = kt_int(d);
    let kfn_ty = kt_applied(
        d,
        "kotlin.reflect",
        "KFunction1",
        &[TypeArg::Invariant(int_ty), TypeArg::Invariant(int_ty)],
    );

    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeKFn"),
            &[kfn_ty],
            &[ref_expr],
        )
        .applicable()
        .len(),
        1
    );
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeWrongKFn"),
            &[kfn_ty],
            &[ref_expr],
        )
        .applicable()
        .is_empty()
    );
}
