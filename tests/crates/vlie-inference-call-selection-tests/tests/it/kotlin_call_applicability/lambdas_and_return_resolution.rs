// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for lambda arity checking (`lambda_arity_fits`), untyped lambda
//! validation (`untyped_lambda_accepts_param` on concrete and post-solve
//! generic parameters), and `@OverloadResolutionByLambdaReturnType`.

use vlie_hir_queries::Expr;
use vlie_inference_call_selection::kotlin_call_selection::KotlinSelection;
use vlie_inference_context::context::LambdaValueExits;
use vlie_type_model::InferTy;

use crate::common::{StubWalk, find_expr, fn_ty};

use super::{
    error_ty, find_call, find_lambda, kotlin_db, kotlin_db_with_annotations, kt_any, kt_int,
    kt_long, kt_string, top_level_candidates, top_level_fn_context,
};

#[test]
fn typed_lambda_arity_mismatch_is_rejected_before_concrete_subtyping() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun takeOne(f: (Int) -> String) {}\n\
         fun takeTwo(f: (Int, Int) -> String) {}\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let int_ty = kt_int(d);
    let str_ty = kt_string(d);
    let one_arg_fn = fn_ty(d, None, &[int_ty], str_ty, false);
    let two_arg_fn = fn_ty(d, None, &[int_ty, int_ty], str_ty, false);

    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeOne"),
            &[one_arg_fn],
            &[],
        )
        .applicable()
        .len(),
        1
    );
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeOne"),
            &[two_arg_fn],
            &[],
        )
        .applicable()
        .is_empty()
    );
    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeTwo"),
            &[one_arg_fn],
            &[],
        )
        .applicable()
        .is_empty()
    );
}

#[test]
fn untyped_lambda_rejected_for_primitive_array_non_object_class_and_non_fun_interfaces() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         interface PlainIface { fun a() }\n\
         interface TwoAbstracts { fun a(); fun b() }\n\
         interface EmptyIface\n\
         fun interface SamOne { fun run(x: Int) }\n\
         fun takeInt(x: Int) {}\n\
         fun takeArr(x: Array<String>) {}\n\
         fun takeStr(x: String) {}\n\
         fun takePlain(x: PlainIface) {}\n\
         fun takeTwo(x: TwoAbstracts) {}\n\
         fun takeEmpty(x: EmptyIface) {}\n\
         fun takeAny(x: Any) {}\n\
         fun takeSam(x: SamOne) {}\n\
         fun caller() { takeAny { it } }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let lambda_expr = find_lambda(&ctx);
    let err = error_ty(d);

    for rejected in [
        "takeInt",
        "takeArr",
        "takeStr",
        "takePlain",
        "takeTwo",
        "takeEmpty",
    ] {
        let sel = KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, rejected),
            &[err],
            &[lambda_expr],
        );
        assert!(
            sel.applicable().is_empty(),
            "untyped lambda should be rejected for `{rejected}`"
        );
    }

    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeAny"),
            &[err],
            &[lambda_expr],
        )
        .applicable()
        .len(),
        1
    );
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeSam"),
            &[err],
            &[lambda_expr],
        )
        .applicable()
        .len(),
        1
    );
}

#[test]
fn untyped_lambda_explicit_parameter_arity_checked_against_concrete_function_param() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun takeOne(f: (Int) -> Int) {}\n\
         fun takeTwo(f: (Int, Int) -> Int) {}\n\
         fun caller() {\n\
             takeTwo { a, b -> a }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let lambda_expr = find_lambda(&ctx);
    let err = error_ty(d);

    assert!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeOne"),
            &[err],
            &[lambda_expr],
        )
        .applicable()
        .is_empty()
    );
    assert_eq!(
        KotlinSelection::among::<StubWalk>(
            &ctx,
            top_level_candidates(&ctx, sf, "takeTwo"),
            &[err],
            &[lambda_expr],
        )
        .applicable()
        .len(),
        1
    );
}

#[test]
fn check_open_generics_rejects_untyped_lambda_when_type_param_solves_to_non_functional() {
    let mut db = kotlin_db();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         fun <T> pairWith(x: T, y: T) {}\n\
         fun caller() {\n\
             pairWith(42) { it }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = top_level_fn_context(d, sf, "caller");
    let (call_id, args) = find_call(&ctx, "pairWith");
    let int_ty = kt_int(d);
    let fn_arg = fn_ty(d, None, &[int_ty], int_ty, false);
    let err = error_ty(d);

    let sel_rejected = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "pairWith"),
        call_id,
        &[InferTy::Resolved(int_ty), InferTy::Resolved(err)],
        &args,
        &[],
    );
    assert!(sel_rejected.applicable().is_empty());

    let sel_ok = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "pairWith"),
        call_id,
        &[InferTy::Resolved(fn_arg), InferTy::Resolved(err)],
        &args,
        &[],
    );
    assert_eq!(sel_ok.applicable().len(), 1);

    let sel_any = KotlinSelection::of_candidates::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "pairWith"),
        call_id,
        &[InferTy::Resolved(kt_any(d)), InferTy::Resolved(err)],
        &args,
        &[],
    );
    assert_eq!(sel_any.applicable().len(), 1);
}

#[test]
fn overload_resolution_by_lambda_return_type_adapts_untyped_integer_literal_exits() {
    let mut db = kotlin_db_with_annotations();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         @OverloadResolutionByLambdaReturnType\n\
         fun takeLongAnnotated(f: () -> Long) {}\n\
         fun takeLongPlain(f: () -> Long) {}\n\
         @OverloadResolutionByLambdaReturnType\n\
         fun takeStringAnnotated(f: () -> String) {}\n\
         fun caller() {\n\
             takeLongAnnotated { 1 }\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let mut ctx = top_level_fn_context(d, sf, "caller");
    let lambda_expr = find_lambda(&ctx);
    let lit_expr = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    let int_ty = kt_int(d);
    let long_ty = kt_long(d);
    let lambda_int_fn = fn_ty(d, None, &[], int_ty, false);

    ctx.in_progress.record_expr(lit_expr, InferTy::IntLiteral);
    ctx.lambda_value_exits.insert(
        lambda_expr,
        LambdaValueExits {
            returns: Vec::new(),
            tails: vec![lit_expr],
            frame_target: None,
        },
    );

    // Annotated numeric target adapts () -> Int to () -> Long.
    let sel_annotated = KotlinSelection::among::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeLongAnnotated"),
        &[lambda_int_fn],
        &[lambda_expr],
    );
    assert_eq!(sel_annotated.applicable().len(), 1);

    // Unannotated target does not adapt.
    let sel_plain = KotlinSelection::among::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeLongPlain"),
        &[lambda_int_fn],
        &[lambda_expr],
    );
    assert!(sel_plain.applicable().is_empty());

    // Annotated non-numeric target `() -> String` does not adapt integer literal exit.
    let sel_str = KotlinSelection::among::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeStringAnnotated"),
        &[lambda_int_fn],
        &[lambda_expr],
    );
    assert!(sel_str.applicable().is_empty());

    // Pre-existing `frame_target` blocks adaptation.
    ctx.lambda_value_exits.insert(
        lambda_expr,
        LambdaValueExits {
            returns: Vec::new(),
            tails: vec![lit_expr],
            frame_target: Some(InferTy::Resolved(long_ty)),
        },
    );
    let sel_framed = KotlinSelection::among::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeLongAnnotated"),
        &[lambda_int_fn],
        &[lambda_expr],
    );
    assert!(sel_framed.applicable().is_empty());

    // Empty `expressions` slice disables lambda_return_resolution.
    ctx.lambda_value_exits.insert(
        lambda_expr,
        LambdaValueExits {
            returns: Vec::new(),
            tails: vec![lit_expr],
            frame_target: None,
        },
    );
    let sel_no_expr = KotlinSelection::among::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeLongAnnotated"),
        &[lambda_int_fn],
        &[],
    );
    assert!(sel_no_expr.applicable().is_empty());
}

#[test]
fn overload_resolution_by_lambda_return_type_does_not_adapt_anonymous_fun_expression() {
    let mut db = kotlin_db_with_annotations();
    let (sf, _) = db.add_kotlin(
        "package app\n\
         @OverloadResolutionByLambdaReturnType\n\
         fun takeLongAnnotated(f: () -> Long) {}\n\
         fun caller() {\n\
             takeLongAnnotated(fun(): Int = 1)\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let mut ctx = top_level_fn_context(d, sf, "caller");
    let fn_expr = find_lambda(&ctx);
    let lit_expr = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    let int_ty = kt_int(d);
    let lambda_int_fn = fn_ty(d, None, &[], int_ty, false);

    ctx.in_progress.record_expr(lit_expr, InferTy::IntLiteral);
    ctx.lambda_value_exits.insert(
        fn_expr,
        LambdaValueExits {
            returns: Vec::new(),
            tails: vec![lit_expr],
            frame_target: None,
        },
    );

    // Explicitly typed `fun(): Int` expression is never converted by contextual_lambda_type.
    let sel = KotlinSelection::among::<StubWalk>(
        &ctx,
        top_level_candidates(&ctx, sf, "takeLongAnnotated"),
        &[lambda_int_fn],
        &[fn_expr],
    );
    assert!(sel.applicable().is_empty());
}
