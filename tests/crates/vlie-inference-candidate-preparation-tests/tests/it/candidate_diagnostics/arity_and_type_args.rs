// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for erroneous-argument suppression, explicit type argument count/bound errors
//! (`J11007`, `J11011`), and argument count mismatches (`J11001`, `J11005`, `J11002`).

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_candidate_preparation::candidate_diagnostics::diagnose_call_application;
use vlie_inference_context::state::{Applicability, CallArguments, CallSelection, TypeArgFit};
use vlie_inference_overload_applicability::overload_selection::CallSelectionOps as _;
use vlie_type_model::InferTy;

use super::{diag_kinds, find_call, java_class_ty, java_db, member_names_for};
use crate::common;

#[test]
fn erroneous_argument_suppresses_inapplicable_overload_diagnostics() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void f(String s, int n) {}\n\
             void caller() { f(missing, 1); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "f");
    let candidates = member_names_for(db.db(), a, "f");
    let err_ty = ctx.error_ty();
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [err_ty, InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
    assert!(sel.applicable().1.is_empty());
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "f",
        &candidates,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn explicit_type_arguments_outside_bounds_emits_j11011() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             <T extends Number> void box(T t) {}\n\
             void caller() { this.<String>box(\"x\"); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "box");
    let candidates = member_names_for(db.db(), a, "box");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[str_ty]);
    assert_eq!(sel.lists[0].type_arg_fit, TypeArgFit::OutsideBounds);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "box",
        &candidates,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::ExplicitTypeArgumentsOutsideBounds]
    );
}

#[test]
fn wrong_number_of_method_type_arguments_emits_j11007_with_counts() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             <T> void id(T t) {}\n\
             void caller() { this.<String, Integer>id(\"x\"); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "id");
    let candidates = member_names_for(db.db(), a, "id");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let int_ty = java_class_ty(db.db(), "java.lang", "Integer");
    let arg_tys = [InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_call(
        &ctx,
        &candidates,
        &arg_tys,
        &args,
        true,
        None,
        &[str_ty, int_ty],
    );
    assert_eq!(sel.lists[0].type_arg_fit, TypeArgFit::WrongCount);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "id",
        &candidates,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::WrongNumberOfMethodTypeArguments]
    );
    let d = &ctx.in_progress.diagnostics[0];
    assert_eq!(d.args[0].as_str(), "id");
    assert_eq!(d.args[1].as_str(), "1");
    assert_eq!(d.args[2].as_str(), "2");
}

#[test]
fn wrong_type_arg_count_as_lone_survivor_beside_different_arity_overload_emits_j11007() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             <T> void id(T t) {}\n\
             void id(int a, int b) {}\n\
             void caller() { this.<String, Integer>id(\"x\"); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "id");
    let candidates = member_names_for(db.db(), a, "id");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let int_ty = java_class_ty(db.db(), "java.lang", "Integer");
    let arg_tys = [InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_call(
        &ctx,
        &candidates,
        &arg_tys,
        &args,
        true,
        None,
        &[str_ty, int_ty],
    );
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "id",
        &candidates,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::WrongNumberOfMethodTypeArguments]
    );
}

#[test]
fn wrong_type_arg_count_beside_same_arity_inapplicable_overload_emits_j11002() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             <T> void id(T t) {}\n\
             void id(Integer n) {}\n\
             void caller() { this.<String, Integer>id(\"x\"); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "id");
    let candidates = member_names_for(db.db(), a, "id");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let int_ty = java_class_ty(db.db(), "java.lang", "Integer");
    let arg_tys = [InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_call(
        &ctx,
        &candidates,
        &arg_tys,
        &args,
        true,
        None,
        &[str_ty, int_ty],
    );
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "id",
        &candidates,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::NoApplicableOverload]);
}

#[test]
fn single_non_generic_arity_mismatch_formats_singular_and_plural_phrases() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void one(int x) {}\n\
             void two(int x, int y) {}\n\
             void caller() {\n\
                 one();\n\
                 two(1);\n\
                 one(1, 2);\n\
             }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);

    let calls = common::find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Call { .. }));
    assert_eq!(calls.len(), 3);

    // 1. one() -> expected "1 argument", actual "0 were"
    let one_cands = member_names_for(db.db(), a, "one");
    let sel0 = CallSelection::of_call(&ctx, &one_cands, &[], &[], true, None, &[]);
    let d0 = diagnose_call_application(
        &mut ctx,
        calls[0],
        "one",
        &one_cands,
        &sel0,
        &CallArguments {
            exprs: &[],
            types: &[],
        },
        None,
    );
    assert_eq!(d0.applicability, Applicability::NoneApplies);

    // 2. two(1) -> expected "2 arguments", actual "1 was"
    let two_cands = member_names_for(db.db(), a, "two");
    let args1 = match &ctx.bwsm.body.exprs[calls[1]] {
        vlie_hir_queries::Expr::Call { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    let tys1 = [InferTy::IntLiteral];
    let sel1 = CallSelection::of_call(&ctx, &two_cands, &tys1, &args1, true, None, &[]);
    let _ = diagnose_call_application(
        &mut ctx,
        calls[1],
        "two",
        &two_cands,
        &sel1,
        &CallArguments {
            exprs: &args1,
            types: &tys1,
        },
        None,
    );

    // 3. one(1, 2) -> expected "1 argument", actual "2 were"
    let args2 = match &ctx.bwsm.body.exprs[calls[2]] {
        vlie_hir_queries::Expr::Call { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    let tys2 = [InferTy::IntLiteral, InferTy::IntLiteral];
    let sel2 = CallSelection::of_call(&ctx, &one_cands, &tys2, &args2, true, None, &[]);
    let _ = diagnose_call_application(
        &mut ctx,
        calls[2],
        "one",
        &one_cands,
        &sel2,
        &CallArguments {
            exprs: &args2,
            types: &tys2,
        },
        None,
    );

    assert_eq!(
        diag_kinds(&ctx),
        vec![
            DiagnosticKind::InvalidArgumentCount,
            DiagnosticKind::InvalidArgumentCount,
            DiagnosticKind::InvalidArgumentCount,
        ]
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        ["one", "1 argument", "0 were"]
    );
    assert_eq!(
        ctx.in_progress.diagnostics[1].args.as_ref(),
        ["two", "2 arguments", "1 was"]
    );
    assert_eq!(
        ctx.in_progress.diagnostics[2].args.as_ref(),
        ["one", "1 argument", "2 were"]
    );
}

#[test]
fn generic_arity_mismatch_without_explicit_type_args_emits_j11005() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             <T> void pair(T a, T b) {}\n\
             void caller() { pair(\"onlyOne\"); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "pair");
    let candidates = member_names_for(db.db(), a, "pair");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "pair",
        &candidates,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::InferenceArgLengthMismatch]
    );
}

#[test]
fn generic_arity_mismatch_with_explicit_type_args_emits_j11001() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             <T> void pair(T a, T b) {}\n\
             void caller() { this.<String>pair(\"onlyOne\"); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "pair");
    let candidates = member_names_for(db.db(), a, "pair");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[str_ty]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "pair",
        &candidates,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::InvalidArgumentCount]);
}

#[test]
fn generic_wrong_arity_beside_non_generic_wrong_arity_stays_lone_survivor_j11005() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             <T> void m(T a, T b) {}\n\
             void m(int a, int b, int c) {}\n\
             void caller() { m(\"one\"); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "m");
    let candidates = member_names_for(db.db(), a, "m");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "m",
        &candidates,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::InferenceArgLengthMismatch]
    );
}

#[test]
fn multiple_non_generic_wrong_arities_fall_through_to_no_applicable_overload() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void m(int a) {}\n\
             void m(int a, int b) {}\n\
             void caller() { m(); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "m");
    let candidates = member_names_for(db.db(), a, "m");
    let sel = CallSelection::of_call(&ctx, &candidates, &[], &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "m",
        &candidates,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &[],
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::NoApplicableOverload]);
}
