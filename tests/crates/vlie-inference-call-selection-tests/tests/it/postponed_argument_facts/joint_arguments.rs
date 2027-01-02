// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `joint_argument`, `has_incomplete_result`, and
//! `is_incomplete_result`.

use vlie_hir_queries::Expr;
use vlie_inference_call_selection::postponed_argument_facts::{
    has_incomplete_result, is_incomplete_result, joint_argument,
};
use vlie_inference_context::state::{JoinedKind, LambdaResult};
use vlie_type_model::{InferTy, Nullability, Type, TypeArg};

use crate::common::{StubWalk, applied_ty, find_all_exprs_sorted, find_expr, fn_ty, resolve_class};

use super::{base_paf_db, class_ctx, find_local_by_name, kt_ty, make_nested_call};

fn joint_fixture() -> (vlie_salsa::TestDb, vlie_salsa::SourceFile) {
    let mut db = base_paf_db();
    let (sf, _) = db.add_kotlin(
        "package pafj\n\
         class Host {\n\
             fun branches(a: Int?, b: Int) {\n\
                 val r = a ?: b\n\
             }\n\
             fun lambdas(a: Int?, b: Int) {\n\
                 val l0 = { a ?: b }\n\
                 val l1 = { x: Int, y: String -> a }\n\
                 val l2 = { x -> b }\n\
                 val l3 = { x: Int, y -> a }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    (db, sf)
}

#[test]
fn joint_argument_direct_nested_call_and_plain_untracked_argument() {
    let (db, sf) = joint_fixture();
    let mut ctx = class_ctx(&db, sf, "pafj", "Host", "branches");
    let a = find_local_by_name(&ctx, "a");
    let b = find_local_by_name(&ctx, "b");
    let owner = resolve_class(db.db(), "pafj", "Host");
    let int_ty = kt_ty(&db, "Int", Nullability::NotNull);
    let str_ty = kt_ty(&db, "String", Nullability::NotNull);

    // Untracked argument -> None.
    assert!(joint_argument::<StubWalk>(&ctx, a, int_ty).is_none());

    // Direct entry in `nested_calls` returns `JoinedKind::Call` regardless of `formal`.
    ctx.nested_calls
        .insert(a, make_nested_call(a, owner, str_ty));
    let Some(JoinedKind::Call(call)) = joint_argument::<StubWalk>(&ctx, a, int_ty) else {
        panic!("expected JoinedKind::Call");
    };
    assert_eq!(call.call, a);
    assert_eq!(call.owner, owner);
    assert_eq!(call.ret, str_ty);

    // Sibling `b` is still None.
    assert!(joint_argument::<StubWalk>(&ctx, b, int_ty).is_none());
}

#[test]
fn joint_argument_branch_mixes_nested_calls_concrete_types_and_elvis_targets() {
    let (db, sf) = joint_fixture();
    let mut ctx = class_ctx(&db, sf, "pafj", "Host", "branches");
    let elvis = find_expr(&ctx, |e| matches!(e, Expr::Elvis { .. }));
    let a = find_local_by_name(&ctx, "a");
    let b = find_local_by_name(&ctx, "b");
    let owner = resolve_class(db.db(), "pafj", "Host");
    let int_ty = kt_ty(&db, "Int", Nullability::NotNull);
    let str_ty = kt_ty(&db, "String", Nullability::NotNull);

    ctx.nested_calls
        .insert(a, make_nested_call(a, owner, str_ty));
    ctx.in_progress.record_expr(b, InferTy::Resolved(int_ty));

    let Some(JoinedKind::Branches(branches)) = joint_argument::<StubWalk>(&ctx, elvis, int_ty)
    else {
        panic!("expected JoinedKind::Branches");
    };
    assert_eq!(branches.len(), 2);
    assert!(branches[0].nullable_target);
    match &branches[0].value {
        LambdaResult::Call(call) => {
            assert_eq!(call.call, a);
            assert_eq!(call.ret, str_ty);
        }
        other => panic!("expected LambdaResult::Call, got {other:?}"),
    }
    assert!(!branches[1].nullable_target);
    match &branches[1].value {
        LambdaResult::Type(ty) => assert_eq!(*ty, int_ty),
        other => panic!("expected LambdaResult::Type, got {other:?}"),
    }

    // Also test IntLiteral on leaf `b` resolves through `arg_type` to `kotlin.Int`.
    ctx.in_progress.record_expr(b, InferTy::IntLiteral);
    let Some(JoinedKind::Branches(branches_lit)) = joint_argument::<StubWalk>(&ctx, elvis, int_ty)
    else {
        panic!("expected JoinedKind::Branches");
    };
    match &branches_lit[1].value {
        LambdaResult::Type(ty) => assert_eq!(*ty, int_ty),
        other => panic!("expected Int from IntLiteral, got {other:?}"),
    }
}

#[test]
fn joint_argument_lambda_results_cover_call_branches_type_unit_and_sam_or_non_callback_formal() {
    let (db, sf) = joint_fixture();
    let mut ctx = class_ctx(&db, sf, "pafj", "Host", "lambdas");
    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 4);
    let l0 = lambdas[0];
    let elvis = find_expr(&ctx, |e| matches!(e, Expr::Elvis { .. }));
    let Expr::Elvis {
        expr: elvis_lhs,
        fallback: elvis_rhs,
    } = ctx.bwsm.body.exprs[elvis]
    else {
        panic!("expected Elvis");
    };
    let all_a: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, _)| {
            let b = ctx.resolve_local(id)?;
            (ctx.bwsm.body.bindings[b].name.as_str() == "a").then_some(id)
        })
        .collect();
    let all_b: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, _)| {
            let b = ctx.resolve_local(id)?;
            (ctx.bwsm.body.bindings[b].name.as_str() == "b").then_some(id)
        })
        .collect();
    let other_a = *all_a.iter().find(|&&id| id != elvis_lhs).expect("other a");
    let other_b = *all_b.iter().find(|&&id| id != elvis_rhs).expect("other b");

    let owner = resolve_class(db.db(), "pafj", "Host");
    let int_ty = kt_ty(&db, "Int", Nullability::NotNull);
    let str_ty = kt_ty(&db, "String", Nullability::NotNull);
    let unit_ty = ctx.unit_type();

    // Put `elvis_lhs` and `other_a` in nested_calls; give `elvis_rhs` and `other_b` concrete types.
    ctx.nested_calls
        .insert(elvis_lhs, make_nested_call(elvis_lhs, owner, str_ty));
    ctx.nested_calls
        .insert(other_a, make_nested_call(other_a, owner, int_ty));
    ctx.in_progress
        .record_expr(elvis_rhs, InferTy::Resolved(int_ty));
    ctx.in_progress
        .record_expr(other_b, InferTy::Resolved(str_ty));

    // Register 4 result shapes on `l0`: direct nested call, branch with nested call, plain type, None (Unit).
    ctx.kotlin_joined_lambda_results
        .insert(l0, vec![Some(other_a), Some(elvis), Some(other_b), None]);

    // Non-callback formal (`Int`) -> returns None!
    assert!(joint_argument::<StubWalk>(&ctx, l0, int_ty).is_none());
    assert!(joint_argument::<StubWalk>(&ctx, l0, Type::new_error(db.db())).is_none());

    // Function formal `() -> Int` -> succeeds with all 4 result variants and params = None (empty params).
    let fn_formal = fn_ty(db.db(), None, &[], int_ty, false);
    let Some(JoinedKind::Lambda(jl)) = joint_argument::<StubWalk>(&ctx, l0, fn_formal) else {
        panic!("expected JoinedKind::Lambda for function formal");
    };
    assert!(jl.params.is_none());
    assert_eq!(jl.results.len(), 4);
    assert!(matches!(&jl.results[0], LambdaResult::Call(c) if c.call == other_a));
    match &jl.results[1] {
        LambdaResult::Branches(br) => {
            assert_eq!(br.len(), 2);
            assert!(br[0].nullable_target);
            assert!(matches!(&br[0].value, LambdaResult::Call(c) if c.call == elvis_lhs));
            assert!(!br[1].nullable_target);
            assert!(matches!(&br[1].value, LambdaResult::Type(t) if *t == int_ty));
        }
        other => panic!("expected LambdaResult::Branches, got {other:?}"),
    }
    assert!(matches!(&jl.results[2], LambdaResult::Type(t) if *t == str_ty));
    assert!(matches!(&jl.results[3], LambdaResult::Type(t) if *t == unit_ty));

    // SAM interface formal (`java.util.function.Supplier<Int>`) also succeeds!
    let sup_tid = resolve_class(db.db(), "java.util.function", "Supplier");
    let sam_formal = applied_ty(
        db.db(),
        sup_tid,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let Some(JoinedKind::Lambda(jl_sam)) = joint_argument::<StubWalk>(&ctx, l0, sam_formal) else {
        panic!("expected JoinedKind::Lambda for SAM formal");
    };
    assert_eq!(jl_sam.results.len(), 4);
}

#[test]
fn joint_argument_lambda_param_extraction_covers_explicit_partial_implicit_and_mismatch_shapes() {
    let (db, sf) = joint_fixture();
    let mut ctx = class_ctx(&db, sf, "pafj", "Host", "lambdas");
    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let l1 = lambdas[1]; // { x: Int, y: String -> a }
    let l2 = lambdas[2]; // { x -> b }
    let l3 = lambdas[3]; // { x: Int, y -> a }
    let int_ty = kt_ty(&db, "Int", Nullability::NotNull);
    let str_ty = kt_ty(&db, "String", Nullability::NotNull);
    let err_ty = Type::new_error(db.db());
    let fn_formal = fn_ty(db.db(), None, &[int_ty, str_ty], int_ty, false);

    ctx.kotlin_joined_lambda_results.insert(l1, vec![None]);
    ctx.kotlin_joined_lambda_results.insert(l2, vec![None]);
    ctx.kotlin_joined_lambda_results.insert(l3, vec![None]);

    // 1. Fully explicit lambda `l1` with matching Function expr_ty -> Some([Int, String]).
    let l1_ty = fn_ty(db.db(), None, &[int_ty, str_ty], int_ty, false);
    ctx.in_progress.record_expr(l1, InferTy::Resolved(l1_ty));
    let Some(JoinedKind::Lambda(jl1)) = joint_argument::<StubWalk>(&ctx, l1, fn_formal) else {
        panic!("expected JoinedKind::Lambda for l1");
    };
    assert_eq!(jl1.params, Some(vec![int_ty, str_ty]));

    // 2. Explicit lambda `l1` with mismatched fn_params length -> params: None.
    let wrong_arity_ty = fn_ty(db.db(), None, &[int_ty], int_ty, false);
    ctx.in_progress
        .record_expr(l1, InferTy::Resolved(wrong_arity_ty));
    let Some(JoinedKind::Lambda(jl1_wrong)) = joint_argument::<StubWalk>(&ctx, l1, fn_formal)
    else {
        panic!("expected JoinedKind::Lambda");
    };
    assert!(jl1_wrong.params.is_none());

    // 3. Explicit lambda `l1` with non-Function expr_ty (`String`) -> params: None.
    ctx.in_progress.record_expr(l1, InferTy::Resolved(str_ty));
    let Some(JoinedKind::Lambda(jl1_nonfn)) = joint_argument::<StubWalk>(&ctx, l1, fn_formal)
    else {
        panic!("expected JoinedKind::Lambda");
    };
    assert!(jl1_nonfn.params.is_none());

    // 4. Explicit lambda `l1` with unsolved Var expr_ty -> params: None.
    let v = ctx.table.fresh_var();
    ctx.in_progress.record_expr(l1, v);
    let Some(JoinedKind::Lambda(jl1_var)) = joint_argument::<StubWalk>(&ctx, l1, fn_formal) else {
        panic!("expected JoinedKind::Lambda");
    };
    assert!(jl1_var.params.is_none());

    // 5. Implicitly typed lambda `l2` (`{ x -> b }`) -> params: None even with Function expr_ty.
    let l2_ty = fn_ty(db.db(), None, &[int_ty], int_ty, false);
    ctx.in_progress.record_expr(l2, InferTy::Resolved(l2_ty));
    let Some(JoinedKind::Lambda(jl2)) = joint_argument::<StubWalk>(&ctx, l2, fn_formal) else {
        panic!("expected JoinedKind::Lambda for l2");
    };
    assert!(jl2.params.is_none());

    // 6. Partially typed lambda `l3` (`{ x: Int, y -> a }`) -> written param keeps type, unwritten becomes Error!
    let l3_ty = fn_ty(db.db(), None, &[int_ty, str_ty], int_ty, false);
    ctx.in_progress.record_expr(l3, InferTy::Resolved(l3_ty));
    let Some(JoinedKind::Lambda(jl3)) = joint_argument::<StubWalk>(&ctx, l3, fn_formal) else {
        panic!("expected JoinedKind::Lambda for l3");
    };
    assert_eq!(jl3.params, Some(vec![int_ty, err_ty]));

    // 7. Non-lambda expression registered in `kotlin_joined_lambda_results` -> params: None.
    let non_lambda = find_local_by_name(&ctx, "b");
    ctx.kotlin_joined_lambda_results
        .insert(non_lambda, vec![None]);
    let Some(JoinedKind::Lambda(jl_nl)) = joint_argument::<StubWalk>(&ctx, non_lambda, fn_formal)
    else {
        panic!("expected JoinedKind::Lambda for non-lambda entry");
    };
    assert!(jl_nl.params.is_none());
}

#[test]
fn is_incomplete_result_and_has_incomplete_result_cover_all_combinations() {
    let (db, sf) = joint_fixture();
    let mut ctx = class_ctx(&db, sf, "pafj", "Host", "lambdas");
    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let l0 = lambdas[0];
    let l1 = lambdas[1];
    let elvis = find_expr(&ctx, |e| matches!(e, Expr::Elvis { .. }));
    let Expr::Elvis {
        expr: elvis_lhs,
        fallback: elvis_rhs,
    } = ctx.bwsm.body.exprs[elvis]
    else {
        panic!("expected Elvis");
    };
    let owner = resolve_class(db.db(), "pafj", "Host");
    let int_ty = kt_ty(&db, "Int", Nullability::NotNull);

    // Nothing in nested_calls or kotlin_joined_lambda_results yet.
    assert!(!is_incomplete_result::<StubWalk>(&ctx, elvis_lhs));
    assert!(!is_incomplete_result::<StubWalk>(&ctx, elvis));
    assert!(!has_incomplete_result::<StubWalk>(&ctx, l0));

    // Empty and None-only entries in kotlin_joined_lambda_results -> false.
    ctx.kotlin_joined_lambda_results.insert(l0, vec![]);
    assert!(!has_incomplete_result::<StubWalk>(&ctx, l0));
    ctx.kotlin_joined_lambda_results.insert(l0, vec![None]);
    assert!(!has_incomplete_result::<StubWalk>(&ctx, l0));
    ctx.kotlin_joined_lambda_results
        .insert(l0, vec![Some(elvis_rhs), Some(elvis)]);
    assert!(!has_incomplete_result::<StubWalk>(&ctx, l0));

    // Adding `elvis_lhs` to `nested_calls` makes both `elvis_lhs` and `elvis` incomplete.
    ctx.nested_calls
        .insert(elvis_lhs, make_nested_call(elvis_lhs, owner, int_ty));
    assert!(is_incomplete_result::<StubWalk>(&ctx, elvis_lhs));
    assert!(is_incomplete_result::<StubWalk>(&ctx, elvis));
    assert!(!is_incomplete_result::<StubWalk>(&ctx, elvis_rhs));

    // Lambda referencing the branch `elvis` is now incomplete.
    assert!(has_incomplete_result::<StubWalk>(&ctx, l0));

    // Lambda directly referencing `elvis_lhs` alongside `None` and complete `elvis_rhs` is incomplete.
    ctx.kotlin_joined_lambda_results
        .insert(l1, vec![None, Some(elvis_rhs), Some(elvis_lhs)]);
    assert!(has_incomplete_result::<StubWalk>(&ctx, l1));

    // Lambda referencing only `elvis_rhs` (complete) is NOT incomplete.
    ctx.kotlin_joined_lambda_results
        .insert(l1, vec![None, Some(elvis_rhs)]);
    assert!(!has_incomplete_result::<StubWalk>(&ctx, l1));
}
