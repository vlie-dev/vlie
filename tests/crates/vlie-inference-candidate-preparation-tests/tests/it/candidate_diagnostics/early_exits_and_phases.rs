// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `diagnose_call_application` early exits (Kotlin body, void args, missing
//! args, empty pool), `lone_candidate_lambdas`, and Strict/Loose/Variable/polymorphic
//! applicable-candidate resolution.

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_candidate_preparation::candidate_diagnostics::diagnose_call_application;
use vlie_inference_context::state::{Applicability, CallArguments, CallSelection, Phase, Site};
use vlie_inference_overload_applicability::overload_selection::CallSelectionOps as _;
use vlie_type_model::{InferTy, Nullability, Type};

use super::{
    candidates_at_site, diag_kinds, find_call, java_class_ty, java_db, kotlin_db, member_names_for,
};
use crate::common;

#[test]
fn kotlin_body_skips_java_call_diagnosis_and_returns_applies() {
    let (db, sf) = kotlin_db(
        "package p\n\
         class Host {\n\
             fun helper(x: Int) {}\n\
             fun caller() { helper(1) }\n\
         }\n",
    );
    let host = common::resolve_class(db.db(), "p", "Host");
    let caller_idx = common::member_index_named(db.db(), host, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "helper");
    let candidates = member_names_for(db.db(), host, "helper");
    let empty_sel = CallSelection {
        lists: Vec::new(),
        accessible: None,
        type_args: Vec::new(),
        pertinent: Vec::new(),
        applicable: None,
        best: None,
        has_unique_best: false,
        undecided: false,
    };
    let arg_tys = [InferTy::IntLiteral];
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "helper",
        &candidates,
        &empty_sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::Applies);
    assert!(diag.selected.is_none());
    assert!(diag.fixed_arity_varargs.is_none());
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn void_argument_emits_void_not_allowed_and_stops_diagnosis() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void sink(int x) {}\n\
             void nope() {}\n\
             void caller() { sink(nope()); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "sink");
    let candidates = member_names_for(db.db(), a, "sink");
    let arg_tys = [InferTy::Resolved(Type::new_unit(db.db()))];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "sink",
        &candidates,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert!(diag.selected.is_none());
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::JVoidNotAllowedHere]);
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(args[0])
    );
}

#[test]
fn multiple_void_arguments_each_emit_void_not_allowed() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void pair(int x, int y) {}\n\
             void v1() {}\n\
             void v2() {}\n\
             void caller() { pair(v1(), v2()); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "pair");
    let candidates = member_names_for(db.db(), a, "pair");
    let unit = InferTy::Resolved(Type::new_unit(db.db()));
    let arg_tys = [unit.clone(), unit];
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
        vec![
            DiagnosticKind::JVoidNotAllowedHere,
            DiagnosticKind::JVoidNotAllowedHere,
        ]
    );
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(args[0])
    );
    assert_eq!(
        ctx.in_progress.diagnostics[1].range,
        ctx.expr_diagnostic_range(args[1])
    );
}

#[test]
fn void_argument_short_circuits_arity_mismatch_diagnostics() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void pair(int x, int y) {}\n\
             void nope() {}\n\
             void caller() { pair(nope()); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "pair");
    let candidates = member_names_for(db.db(), a, "pair");
    let arg_tys = [InferTy::Resolved(Type::new_unit(db.db()))];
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
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::JVoidNotAllowedHere]);
}

#[test]
fn missing_argument_from_parse_recovery_short_circuits_cleanly() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void take(int x, int y) {}\n\
             void caller() { take(1, ); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "take");
    assert!(
        args.iter()
            .any(|&arg| matches!(ctx.bwsm.body.exprs[arg], Expr::Missing)),
        "expected trailing comma to produce Expr::Missing"
    );
    let candidates = member_names_for(db.db(), a, "take");
    let arg_tys: Vec<InferTy<'_>> = args
        .iter()
        .map(|&arg| {
            if matches!(ctx.bwsm.body.exprs[arg], Expr::Missing) {
                ctx.error_ty()
            } else {
                InferTy::IntLiteral
            }
        })
        .collect();
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "take",
        &candidates,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::Applies);
    assert!(diag.selected.is_none());
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn empty_candidate_pool_returns_applies_without_diagnostics() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void caller() { ghost(1); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "ghost");
    let arg_tys = [InferTy::IntLiteral];
    let sel = CallSelection::of_candidates(&ctx, Vec::new(), &arg_tys, &args, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "ghost",
        &[],
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::Applies);
    assert!(diag.selected.is_none());
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn lone_candidate_records_lambda_arguments_but_overloaded_does_not() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.Consumer;\n\
         class A {\n\
             void single(Consumer<String> c, int n) {}\n\
             void multi(Consumer<String> c) {}\n\
             void multi(Runnable r) {}\n\
             void caller() {\n\
                 single(s -> {}, 1);\n\
                 multi(() -> {});\n\
             }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);

    let (single_call, single_args) = find_call(&ctx, "single");
    let single_cands = member_names_for(db.db(), a, "single");
    let single_tys = [ctx.error_ty(), InferTy::IntLiteral];
    let single_sel = CallSelection::of_call(
        &ctx,
        &single_cands,
        &single_tys,
        &single_args,
        true,
        None,
        &[],
    );
    let single_diag = diagnose_call_application(
        &mut ctx,
        single_call,
        "single",
        &single_cands,
        &single_sel,
        &CallArguments {
            exprs: &single_args,
            types: &single_tys,
        },
        None,
    );
    assert_eq!(single_diag.applicability, Applicability::Applies);
    assert!(ctx.lone_candidate_lambdas.contains(&single_args[0]));
    assert!(!ctx.lone_candidate_lambdas.contains(&single_args[1]));

    let (multi_call, multi_args) = find_call(&ctx, "multi");
    let multi_cands = member_names_for(db.db(), a, "multi");
    let multi_tys = [ctx.error_ty()];
    let multi_sel =
        CallSelection::of_call(&ctx, &multi_cands, &multi_tys, &multi_args, true, None, &[]);
    let _ = diagnose_call_application(
        &mut ctx,
        multi_call,
        "multi",
        &multi_cands,
        &multi_sel,
        &CallArguments {
            exprs: &multi_args,
            types: &multi_tys,
        },
        None,
    );
    assert!(!ctx.lone_candidate_lambdas.contains(&multi_args[0]));
}

#[test]
fn single_applicable_strict_candidate_records_invocation_and_fixed_varargs_slot() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             String greet(String name) { return name; }\n\
             void caller() { greet(\"hi\"); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "greet");
    let candidates = member_names_for(db.db(), a, "greet");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "greet",
        &candidates,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::Applies);
    let selected = diag.selected.expect("expected selected candidate");
    assert_eq!(selected.method_name.as_str(), "greet");
    assert!(diag.fixed_arity_varargs.is_some());
    assert!(ctx.in_progress.diagnostics.is_empty());
    let inv = ctx
        .in_progress
        .invocations
        .get(&call_expr)
        .expect("expected recorded invocation");
    assert_eq!(inv.member.0, a);
    assert!(inv.vararg_element.is_none());
    assert!(!inv.is_unchecked());
}

#[test]
fn loose_boxing_phase_selects_candidate_and_keeps_fixed_arity_varargs_check() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void boxIt(Integer n) {}\n\
             void caller() { boxIt(7); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "boxIt");
    let candidates = member_names_for(db.db(), a, "boxIt");
    let arg_tys = [InferTy::IntLiteral];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
    assert_eq!(sel.applicable().0, Phase::Loose);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "boxIt",
        &candidates,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::Applies);
    assert!(diag.selected.is_some());
    assert!(diag.fixed_arity_varargs.is_some());
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn variable_arity_phase_omits_fixed_arity_varargs_and_records_vararg_element() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void join(String... parts) {}\n\
             void caller() { join(\"a\", \"b\"); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "join");
    let candidates = member_names_for(db.db(), a, "join");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [InferTy::Resolved(str_ty), InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
    assert_eq!(sel.applicable().0, Phase::Variable);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "join",
        &candidates,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::Applies);
    assert!(diag.selected.is_some());
    assert!(diag.fixed_arity_varargs.is_none());
    let inv = ctx
        .in_progress
        .invocations
        .get(&call_expr)
        .expect("expected variable-arity invocation");
    assert_eq!(inv.vararg_element, Some(str_ty));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn polymorphic_signature_candidate_suppresses_fixed_arity_varargs_check() {
    let (db, sf) = java_db(
        "package p;\n\
         class Handle {\n\
             Object invoke(Object... args) { return null; }\n\
             void caller() { invoke(null); }\n\
         }\n",
    );
    let handle = common::resolve_class(db.db(), "p", "Handle");
    let caller_idx = common::member_index_named(db.db(), handle, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "invoke");
    let candidates = member_names_for(db.db(), handle, "invoke");
    let mut lists = candidates_at_site(&ctx, &candidates, Site::ImplicitSelf);
    assert_eq!(lists.len(), 1);
    lists[0].polymorphic_signature = true;
    let null_ty = Type::new_never(db.db(), Nullability::Nullable);
    let arg_tys = [InferTy::Resolved(null_ty)];
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);
    assert_eq!(sel.applicable().0, Phase::Strict);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "invoke",
        &candidates,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::Applies);
    assert!(diag.selected.is_some());
    assert!(diag.fixed_arity_varargs.is_none());
    let inv = ctx
        .in_progress
        .invocations
        .get(&call_expr)
        .expect("expected polymorphic invocation");
    assert!(inv.polymorphic_signature);
}
