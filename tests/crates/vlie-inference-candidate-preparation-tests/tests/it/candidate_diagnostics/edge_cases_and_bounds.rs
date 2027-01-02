// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Boundary and corner-case tests for `candidate_diagnostics`: raw-type erased generic
//! methods, direct array arguments to varargs, `Pat::Missing` lambda recovery, non-generic
//! neither-compatible lambdas, `TypeArgFit::OutsideBounds` without written witnesses,
//! diamond error-type preservation, verbose inaccessible folding, and varargs unchecked tails.

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, Pat};
use vlie_inference_candidate_preparation::candidate_diagnostics::{
    callback_shapes_fit, diagnose_call_application, record_invocation,
};
use vlie_inference_context::state::{
    Applicability, CallArguments, CallSelection, Phase, Site, TypeArgFit,
};
use vlie_inference_overload_applicability::overload_selection::CallSelectionOps as _;
use vlie_item_tree::CONSTRUCTOR_NAME;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, PrimitiveType, Type, TypeArg};

use super::{
    candidates_at_site, diag_kinds, find_call, find_new, java_class_ty, java_db, java_generic_ty,
    java_multi_db, member_names_for, receiver_site,
};
use crate::common;

#[test]
fn generic_method_reached_through_raw_type_reports_j11001_not_j11005_on_arity_mismatch() {
    let (db, sf) = java_db(
        "package p;\n\
         class Box<T> {\n\
             <U> void pair(U a, U b) {}\n\
             void caller(Box raw) { raw.pair(\"onlyOne\"); }\n\
         }\n",
    );
    let box_tid = common::resolve_class(db.db(), "p", "Box");
    let caller_idx = common::member_index_named(db.db(), box_tid, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "pair");
    let cands = member_names_for(db.db(), box_tid, "pair");
    let raw_box = java_class_ty(db.db(), "p", "Box");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [InferTy::Resolved(str_ty)];
    let lists = candidates_at_site(&ctx, &cands, receiver_site(raw_box));
    assert!(
        !lists[0].is_generic(),
        "raw-type generic method must be erased to non-generic"
    );
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "pair",
        &cands,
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
fn direct_array_argument_to_varargs_candidate_skips_element_mismatch_and_emits_j11002() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void fmt(int tag, String... parts) {}\n\
             void caller(String[] arr) { fmt(1, arr); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "fmt");
    let cands = member_names_for(db.db(), a, "fmt");
    let lists = candidates_at_site(&ctx, &cands, Site::ImplicitSelf);
    let int_ty = common::prim_ty(db.db(), PrimitiveType::Int);
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let str_arr = common::array_ty(db.db(), str_ty);
    let arg_tys = [InferTy::Resolved(int_ty), InferTy::Resolved(str_arr)];
    // Force an empty applicable selection so we exercise the `direct_array` guard directly.
    let sel = CallSelection {
        lists,
        accessible: None,
        type_args: Vec::new(),
        pertinent: vec![int_ty, str_arr],
        applicable: None,
        best: None,
        has_unique_best: false,
        undecided: false,
    };
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "fmt",
        &cands,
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
fn polymorphic_signature_without_functional_arg_falls_through_to_j11002() {
    let (db, sf) = java_db(
        "package p;\n\
         class Handle {\n\
             Object invoke(Object... args) { return null; }\n\
             void caller() { invoke(1, \"x\"); }\n\
         }\n",
    );
    let handle = common::resolve_class(db.db(), "p", "Handle");
    let caller_idx = common::member_index_named(db.db(), handle, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "invoke");
    let cands = member_names_for(db.db(), handle, "invoke");
    let mut lists = candidates_at_site(&ctx, &cands, Site::ImplicitSelf);
    lists[0].polymorphic_signature = true;
    let int_ty = common::prim_ty(db.db(), PrimitiveType::Int);
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [InferTy::Resolved(int_ty), InferTy::Resolved(str_ty)];
    let sel = CallSelection {
        lists,
        accessible: None,
        type_args: Vec::new(),
        pertinent: vec![int_ty, str_ty],
        applicable: None,
        best: None,
        has_unique_best: false,
        undecided: false,
    };
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "invoke",
        &cands,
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
fn varargs_candidate_with_too_few_arguments_emits_j11001_with_fixed_arity_count() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void log(String fmt, int level, Object... args) {}\n\
             void caller() { log(\"msg\"); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "log");
    let cands = member_names_for(db.db(), a, "log");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_call(&ctx, &cands, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "log",
        &cands,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::InvalidArgumentCount]);
    assert_eq!(
        ctx.in_progress.diagnostics[0].args.as_ref(),
        ["log", "2 arguments", "1 was"]
    );
}

#[test]
fn generic_varargs_candidate_with_too_few_arguments_emits_j11005() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             <T> void log(T head, int level, T... tail) {}\n\
             void caller() { log(\"onlyHead\"); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "log");
    let cands = member_names_for(db.db(), a, "log");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_call(&ctx, &cands, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "log",
        &cands,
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
fn single_non_generic_neither_compatible_lambda_is_not_reported_by_potential_applicability() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.Supplier;\n\
         class Host {\n\
             void take(Supplier<String> s) {}\n\
             void caller(boolean flag) {\n\
                 take(() -> { if (flag) return \"a\"; else return; });\n\
             }\n\
         }\n",
    );
    let host = common::resolve_class(db.db(), "p", "Host");
    let caller_idx = common::member_index_named(db.db(), host, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "take");
    let cands = member_names_for(db.db(), host, "take");
    let arg_tys = [ctx.error_ty()];
    let sel = CallSelection::of_call(&ctx, &cands, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "take",
        &cands,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    // Left for the congruence check: `lone_candidate_lambdas` stays populated, no J10007 here,
    // and applicability stays `Applies` so typing runs the lambda congruence check.
    assert!(ctx.lone_candidate_lambdas.contains(&args[0]));
    assert!(
        !diag_kinds(&ctx).contains(&DiagnosticKind::LambdaBodyNeitherValueNorVoidCompatible),
        "single non-generic candidate must not emit J10007 in potential applicability"
    );
    assert_eq!(diag.applicability, Applicability::Applies);
}

#[test]
fn diamond_selection_failure_with_non_member_single_candidate_emits_j10001() {
    let (db, sf) = java_db(
        "package p;\n\
         class Box<T> {\n\
             void caller() { new Box<>(\"bad\"); }\n\
         }\n",
    );
    let box_tid = common::resolve_class(db.db(), "p", "Box");
    let caller_idx = common::member_index_named(db.db(), box_tid, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (new_expr, args) = find_new(&ctx);
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let created = java_generic_ty(db.db(), "p", "Box", &[TypeArg::Invariant(str_ty)]);
    let synth_name = ResolvedName::Type(box_tid);
    let synth_cand =
        common::make_candidate(synth_name.clone(), CONSTRUCTOR_NAME, Vec::new(), created);
    let arg_tys = [InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_candidates(&ctx, vec![synth_cand], &arg_tys, &args, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        new_expr,
        "Box",
        &[synth_name],
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        Some(created),
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::DiamondInferenceFailure]
    );
}

#[test]
fn diamond_invocation_with_error_created_type_keeps_open_arg_targets() {
    let (db, sf) = java_db(
        "package p;\n\
         class Box<T> {\n\
             Box(T item) {}\n\
             void caller() { new Box<>(\"hi\"); }\n\
         }\n",
    );
    let box_tid = common::resolve_class(db.db(), "p", "Box");
    let caller_idx = common::member_index_named(db.db(), box_tid, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    ctx.record_lowering_facts = true;
    let (new_expr, args) = find_new(&ctx);
    let cands = member_names_for(db.db(), box_tid, CONSTRUCTOR_NAME);
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let err_created = java_generic_ty(
        db.db(),
        "p",
        "Box",
        &[TypeArg::Invariant(Type::new_error(db.db()))],
    );
    assert!(err_created.has_error(db.db()));
    let arg_tys = [InferTy::Resolved(str_ty)];
    let (_, lists) =
        vlie_inference_candidate_preparation::candidate_preparation::diamond_constructor_candidates(
            &ctx, box_tid, false, None,
        )
        .expect("diamond ctors");
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);
    ctx.call_arg_targets
        .insert(new_expr, vec![(args[0], str_ty)]);
    let diag = diagnose_call_application(
        &mut ctx,
        new_expr,
        "Box",
        &cands,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        Some(err_created),
    );
    assert_eq!(diag.applicability, Applicability::Applies);
    assert!(diag.selected.is_some());
    assert_eq!(
        ctx.call_arg_targets.get(&new_expr),
        Some(&vec![(args[0], str_ty)])
    );
}

#[test]
fn verbose_mode_folds_inaccessible_method_beside_different_arity_public_overload() {
    let (db, sfs) = java_multi_db(
        &[
            "package lib;\n\
             public class Service {\n\
                 private void send(String s) {}\n\
                 public void send(String a, String b) {}\n\
             }\n",
            "package app;\n\
             import lib.Service;\n\
             public class Client {\n\
                 void caller(Service svc) { svc.send(\"one\"); }\n\
             }\n",
        ],
        true,
    );
    let svc = common::resolve_class(db.db(), "lib", "Service");
    let client = common::resolve_class(db.db(), "app", "Client");
    let caller_idx = common::member_index_named(db.db(), client, "caller");
    let mut ctx = common::context_for(db.db(), sfs[1], 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "send");
    let cands = member_names_for(db.db(), svc, "send");
    let svc_ty = java_class_ty(db.db(), "lib", "Service");
    let lists = candidates_at_site(&ctx, &cands, receiver_site(svc_ty));
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);

    let call_range = ctx.expr_diagnostic_range(call_expr);
    ctx.in_progress.diagnostics.push(Diagnostic::with_args(
        DiagnosticKind::InaccessibleMember,
        call_range,
        [
            SmolStr::new("send"),
            SmolStr::new("private"),
            SmolStr::new("Service"),
        ],
    ));

    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "send",
        &cands,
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
fn record_invocation_handles_varargs_unchecked_tail_and_non_mentioning_generic() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.List;\n\
         class A {\n\
             <T> T produce(int tag) { return null; }\n\
             void takeMany(List<String>... lists) {}\n\
             void caller(List raw, List<String> typed) {\n\
                 produce(1);\n\
                 takeMany(typed, raw);\n\
             }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);

    let (prod_call, prod_args) = find_call(&ctx, "produce");
    let prod_cands = member_names_for(db.db(), a, "produce");
    let prod_sig = &candidates_at_site(&ctx, &prod_cands, Site::ImplicitSelf)[0];
    let int_ty = common::prim_ty(db.db(), PrimitiveType::Int);
    record_invocation(
        &mut ctx,
        prod_call,
        prod_sig,
        Phase::Strict,
        &prod_args,
        &[int_ty],
        &[],
    );
    let prod_inv = &ctx.in_progress.invocations[&prod_call];
    // Generic method whose params do NOT mention `T` has `method_type_params: None`.
    assert!(prod_inv.method_type_params.is_none());
    assert!(!prod_inv.is_unchecked());

    let (many_call, many_args) = find_call(&ctx, "takeMany");
    let many_cands = member_names_for(db.db(), a, "takeMany");
    let many_sig = &candidates_at_site(&ctx, &many_cands, Site::ImplicitSelf)[0];
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let list_str = java_generic_ty(db.db(), "java.util", "List", &[TypeArg::Invariant(str_ty)]);
    let raw_list = java_class_ty(db.db(), "java.util", "List");
    record_invocation(
        &mut ctx,
        many_call,
        many_sig,
        Phase::Variable,
        &many_args,
        &[list_str, raw_list],
        &[],
    );
    let many_inv = &ctx.in_progress.invocations[&many_call];
    assert_eq!(many_inv.vararg_element, Some(list_str));
    assert!(many_inv.is_unchecked());
    assert_eq!(many_inv.unchecked_args, vec![(many_args[1], list_str)]);
}

#[test]
fn outside_bounds_without_written_type_args_emits_inferred_type_violates_bounds() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             <T extends Number> void box(T t) {}\n\
             void caller() { box(\"x\"); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "box");
    let cands = member_names_for(db.db(), a, "box");
    let mut lists = candidates_at_site(&ctx, &cands, Site::ImplicitSelf);
    lists[0].type_arg_fit = TypeArgFit::OutsideBounds;
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [InferTy::Resolved(str_ty)];
    let sel = CallSelection {
        lists,
        accessible: None,
        type_args: Vec::new(),
        pertinent: vec![str_ty],
        applicable: None,
        best: None,
        has_unique_best: false,
        undecided: false,
    };
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "box",
        &cands,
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
        vec![DiagnosticKind::InferredTypeViolatesBounds]
    );
}

#[test]
fn generic_class_constructor_argument_mismatch_uses_uncaptured_argument_path() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.List;\n\
         class Wrap<T> {\n\
             Wrap(List<String> items) {}\n\
             void caller(List<Integer> ints) { new Wrap<String>(ints); }\n\
         }\n",
    );
    let wrap = common::resolve_class(db.db(), "p", "Wrap");
    let caller_idx = common::member_index_named(db.db(), wrap, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (new_expr, args) = find_new(&ctx);
    let cands = member_names_for(db.db(), wrap, CONSTRUCTOR_NAME);
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let int_ty = java_class_ty(db.db(), "java.lang", "Integer");
    let wrap_str = java_generic_ty(db.db(), "p", "Wrap", &[TypeArg::Invariant(str_ty)]);
    let list_int = java_generic_ty(db.db(), "java.util", "List", &[TypeArg::Invariant(int_ty)]);
    let lists = candidates_at_site(&ctx, &cands, receiver_site(wrap_str));
    let arg_tys = [InferTy::Resolved(list_int)];
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        new_expr,
        "Wrap",
        &cands,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::ArgumentTypeMismatch]);
}

#[test]
fn lambda_with_missing_param_pattern_is_not_judged_for_arity_fault() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.function.Consumer;\n\
         class Host {\n\
             void run(Consumer<String> c) {}\n\
             void caller() { run((a, ) -> {}); }\n\
         }\n",
    );
    let host = common::resolve_class(db.db(), "p", "Host");
    let caller_idx = common::member_index_named(db.db(), host, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "run");
    let has_missing_pat = matches!(
        &ctx.bwsm.body.exprs[args[0]],
        Expr::Lambda { params, .. }
            if params.iter().any(|&p| matches!(ctx.bwsm.body.pats[p], Pat::Missing))
    );
    let cands = member_names_for(db.db(), host, "run");
    let arg_tys = [ctx.error_ty()];
    let sel = CallSelection::of_call(&ctx, &cands, &arg_tys, &args, true, None, &[]);
    let _ = diagnose_call_application(
        &mut ctx,
        call_expr,
        "run",
        &cands,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    if has_missing_pat {
        assert!(
            !diag_kinds(&ctx).contains(&DiagnosticKind::LambdaParameterTypesMismatch),
            "lambda with Pat::Missing must not emit LambdaParameterTypesMismatch"
        );
    }
    let lists = candidates_at_site(&ctx, &cands, Site::ImplicitSelf);
    assert_eq!(
        callback_shapes_fit(&ctx, &lists[0], &lists[0].params, &args),
        !sel.applicable().1.is_empty()
    );
}

#[test]
fn non_call_new_expression_skips_inaccessible_beside_inapplicable_folding() {
    let (db, sfs) = java_multi_db(
        &[
            "package lib;\n\
             public class Item {\n\
                 private Item(String s) {}\n\
                 public Item(Integer n) {}\n\
             }\n",
            "package app;\n\
             import lib.Item;\n\
             public class Client {\n\
                 void caller() { new Item(\"hi\"); }\n\
             }\n",
        ],
        false,
    );
    let item = common::resolve_class(db.db(), "lib", "Item");
    let client = common::resolve_class(db.db(), "app", "Client");
    let caller_idx = common::member_index_named(db.db(), client, "caller");
    let mut ctx = common::context_for(db.db(), sfs[1], 0, caller_idx);
    let (new_expr, args) = find_new(&ctx);
    let cands = member_names_for(db.db(), item, CONSTRUCTOR_NAME);
    let item_ty = java_class_ty(db.db(), "lib", "Item");
    let lists = candidates_at_site(&ctx, &cands, receiver_site(item_ty));
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);

    let range = ctx.expr_diagnostic_range(new_expr);
    ctx.in_progress.diagnostics.push(Diagnostic::with_args(
        DiagnosticKind::InaccessibleMember,
        range,
        [
            SmolStr::new("Item"),
            SmolStr::new("private"),
            SmolStr::new("Item"),
        ],
    ));
    let diag = diagnose_call_application(
        &mut ctx,
        new_expr,
        "Item",
        &cands,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    // Because `expr_id` is `Expr::New` (not `Expr::Call`), `report_inaccessible_beside_inapplicable`
    // is skipped and the pre-existing `InaccessibleMember` diagnostic is untouched.
    assert_eq!(diag.applicability, Applicability::Applies);
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::InaccessibleMember]);
}

#[test]
fn all_accessible_candidates_skip_inaccessible_folding_even_when_chose_accessible_is_false() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             public void f(String s) {}\n\
             public void f(Integer i) {}\n\
             void caller() { f(\"ok\"); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "f");
    let cands = member_names_for(db.db(), a, "f");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_call(&ctx, &cands, &arg_tys, &args, true, None, &[]);
    assert!(!sel.chose_accessible());
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "f",
        &cands,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::Applies);
    assert!(diag.selected.is_some());
    assert!(ctx.in_progress.diagnostics.is_empty());
}
