// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for diamond creation diagnosis (`diagnose_diamond_selection`, `as_created`,
//! `record_diamond_invocation`) and `record_invocation` (varargs elements, unchecked args,
//! diamond arg exclusion, unchecked bounds, lowering facts, and checked-arg merging).

use vlie_diagnostics::DiagnosticKind;
use vlie_inference_candidate_preparation::candidate_diagnostics::{
    diagnose_call_application, record_invocation,
};
use vlie_inference_context::state::{Applicability, CallArguments, CallSelection, Phase, Site};
use vlie_inference_overload_applicability::overload_selection::CallSelectionOps as _;
use vlie_item_tree::CONSTRUCTOR_NAME;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, PrimitiveType, Type, TypeArg};

use super::{
    candidates_at_site, diag_kinds, find_call, find_new, java_class_ty, java_db, java_generic_ty,
    member_names_for, receiver_site,
};
use crate::common;

#[test]
fn diamond_applicable_constructor_resolves_as_created_and_merges_prior_arg_targets() {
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
    let created = java_generic_ty(db.db(), "p", "Box", &[TypeArg::Invariant(str_ty)]);
    let arg_tys = [InferTy::Resolved(str_ty)];
    let lists = candidates_at_site(&ctx, &cands, receiver_site(created));
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);

    // Seed prior_arg_targets with one matching leaf (to overwrite) and one extra leaf (to preserve).
    let obj_ty = java_class_ty(db.db(), "java.lang", "Object");
    ctx.call_arg_targets
        .insert(new_expr, vec![(args[0], str_ty), (new_expr, obj_ty)]);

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
        Some(created),
    );
    assert_eq!(diag.applicability, Applicability::Applies);
    let selected = diag.selected.expect("expected created constructor");
    assert_eq!(selected.params, vec![str_ty]);
    assert!(ctx.in_progress.invocations.contains_key(&new_expr));
    let targets = ctx
        .call_arg_targets
        .get(&new_expr)
        .expect("expected lowering call_arg_targets");
    assert!(targets.contains(&(args[0], str_ty)));
    assert!(targets.contains(&(new_expr, obj_ty)));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn diamond_default_constructor_with_non_member_candidate_returns_none_selected() {
    let (db, sf) = java_db(
        "package p;\n\
         class Empty<T> {\n\
             void caller() { new Empty<>(); }\n\
         }\n",
    );
    let empty_tid = common::resolve_class(db.db(), "p", "Empty");
    let caller_idx = common::member_index_named(db.db(), empty_tid, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (new_expr, args) = find_new(&ctx);
    let obj_ty = java_class_ty(db.db(), "java.lang", "Object");
    let created = java_generic_ty(db.db(), "p", "Empty", &[TypeArg::Invariant(obj_ty)]);
    // Synthetic default constructor represented by a Type candidate (no declared member).
    let synth_name = ResolvedName::Type(empty_tid);
    let synth_cand =
        common::make_candidate(synth_name.clone(), CONSTRUCTOR_NAME, Vec::new(), created);
    let sel = CallSelection::of_candidates(&ctx, vec![synth_cand], &[], &args, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        new_expr,
        "Empty",
        &[synth_name],
        &sel,
        &CallArguments {
            exprs: &args,
            types: &[],
        },
        Some(created),
    );
    assert_eq!(diag.applicability, Applicability::Applies);
    assert!(diag.selected.is_none());
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn diamond_selection_failure_with_multiple_constructors_emits_j10001() {
    let (db, sf) = java_db(
        "package p;\n\
         class Box<T> {\n\
             Box(int n) {}\n\
             Box(T item, int n) {}\n\
             void caller() { new Box<>(\"bad\"); }\n\
         }\n",
    );
    let box_tid = common::resolve_class(db.db(), "p", "Box");
    let caller_idx = common::member_index_named(db.db(), box_tid, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (new_expr, args) = find_new(&ctx);
    let cands = member_names_for(db.db(), box_tid, CONSTRUCTOR_NAME);
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let created = java_generic_ty(db.db(), "p", "Box", &[TypeArg::Invariant(str_ty)]);
    let arg_tys = [InferTy::Resolved(str_ty)];
    let lists = candidates_at_site(&ctx, &cands, receiver_site(created));
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);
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
        Some(created),
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::DiamondInferenceFailure]
    );
}

#[test]
fn diamond_single_constructor_wrong_arity_emits_j10001() {
    let (db, sf) = java_db(
        "package p;\n\
         class Box<T> {\n\
             Box(int n, T item) {}\n\
             void caller() { new Box<>(1); }\n\
         }\n",
    );
    let box_tid = common::resolve_class(db.db(), "p", "Box");
    let caller_idx = common::member_index_named(db.db(), box_tid, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (new_expr, args) = find_new(&ctx);
    let cands = member_names_for(db.db(), box_tid, CONSTRUCTOR_NAME);
    let obj_ty = java_class_ty(db.db(), "java.lang", "Object");
    let created = java_generic_ty(db.db(), "p", "Box", &[TypeArg::Invariant(obj_ty)]);
    let arg_tys = [InferTy::IntLiteral];
    let lists = candidates_at_site(&ctx, &cands, receiver_site(created));
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);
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
        Some(created),
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::DiamondInferenceFailure]
    );
}

#[test]
fn diamond_single_constructor_concrete_param_mismatch_emits_j11003() {
    let (db, sf) = java_db(
        "package p;\n\
         class Box<T> {\n\
             Box(int count, T item) {}\n\
             void caller() { new Box<>(\"bad\", \"ok\"); }\n\
         }\n",
    );
    let box_tid = common::resolve_class(db.db(), "p", "Box");
    let caller_idx = common::member_index_named(db.db(), box_tid, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (new_expr, args) = find_new(&ctx);
    let cands = member_names_for(db.db(), box_tid, CONSTRUCTOR_NAME);
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let created = java_generic_ty(db.db(), "p", "Box", &[TypeArg::Invariant(str_ty)]);
    let arg_tys = [InferTy::Resolved(str_ty), InferTy::Resolved(str_ty)];
    let lists = candidates_at_site(&ctx, &cands, receiver_site(created));
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);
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
        Some(created),
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::ArgumentTypeMismatch]);
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(args[0])
    );
}

#[test]
fn diamond_single_varargs_constructor_concrete_tail_mismatch_emits_j11004() {
    let (db, sf) = java_db(
        "package p;\n\
         class Box<T> {\n\
             Box(T item, int... dims) {}\n\
             void caller() { new Box<>(\"ok\", 1, \"bad\"); }\n\
         }\n",
    );
    let box_tid = common::resolve_class(db.db(), "p", "Box");
    let caller_idx = common::member_index_named(db.db(), box_tid, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (new_expr, args) = find_new(&ctx);
    let cands = member_names_for(db.db(), box_tid, CONSTRUCTOR_NAME);
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let created = java_generic_ty(db.db(), "p", "Box", &[TypeArg::Invariant(str_ty)]);
    let arg_tys = [
        InferTy::Resolved(str_ty),
        InferTy::IntLiteral,
        InferTy::Resolved(str_ty),
    ];
    let lists = candidates_at_site(&ctx, &cands, receiver_site(created));
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);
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
        Some(created),
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::VarargsArgumentMismatch]
    );
}

#[test]
fn diamond_single_constructor_type_param_mismatch_emits_j10001() {
    let (db, sf) = java_db(
        "package p;\n\
         class NumBox<T extends Number> {\n\
             NumBox(T item) {}\n\
             void caller() { new NumBox<>(\"notANum\"); }\n\
         }\n",
    );
    let box_tid = common::resolve_class(db.db(), "p", "NumBox");
    let caller_idx = common::member_index_named(db.db(), box_tid, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (new_expr, args) = find_new(&ctx);
    let cands = member_names_for(db.db(), box_tid, CONSTRUCTOR_NAME);
    let num_ty = java_class_ty(db.db(), "java.lang", "Number");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let created = java_generic_ty(db.db(), "p", "NumBox", &[TypeArg::Invariant(num_ty)]);
    let arg_tys = [InferTy::Resolved(str_ty)];
    let lists = candidates_at_site(&ctx, &cands, receiver_site(created));
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        new_expr,
        "NumBox",
        &cands,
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
fn diamond_with_unchecked_raw_argument_records_unchecked_invocation() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.List;\n\
         class Holder<T> {\n\
             Holder(List<T> items) {}\n\
             void caller(List raw) { new Holder<>(raw); }\n\
         }\n",
    );
    let holder = common::resolve_class(db.db(), "p", "Holder");
    let caller_idx = common::member_index_named(db.db(), holder, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (new_expr, args) = find_new(&ctx);
    let cands = member_names_for(db.db(), holder, CONSTRUCTOR_NAME);
    let raw_list = java_class_ty(db.db(), "java.util", "List");
    let obj_ty = java_class_ty(db.db(), "java.lang", "Object");
    let created = java_generic_ty(db.db(), "p", "Holder", &[TypeArg::Invariant(obj_ty)]);
    let arg_tys = [InferTy::Resolved(raw_list)];
    let lists = candidates_at_site(&ctx, &cands, receiver_site(created));
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        new_expr,
        "Holder",
        &cands,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        Some(created),
    );
    assert_eq!(diag.applicability, Applicability::Applies);
    let inv = ctx
        .in_progress
        .invocations
        .get(&new_expr)
        .expect("expected diamond invocation");
    assert!(inv.is_unchecked());
}

#[test]
fn record_invocation_ignores_non_member_candidates() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void caller() { foo(); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "foo");
    let unit = Type::new_unit(db.db());
    let cand = common::make_candidate(ResolvedName::Type(a), "foo", Vec::new(), unit);
    record_invocation(&mut ctx, call_expr, &cand, Phase::Strict, &args, &[], &[]);
    assert!(!ctx.in_progress.invocations.contains_key(&call_expr));
}

#[test]
fn record_invocation_sets_vararg_element_only_in_variable_phase() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void join(int prefix, String... rest) {}\n\
             void caller(String[] arr) {\n\
                 join(1, arr);\n\
                 join(2, \"a\", \"b\");\n\
                 join(3);\n\
             }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let calls = common::find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, vlie_hir_queries::Expr::Call { method_name, .. } if method_name.as_str() == "join"),
    );
    assert_eq!(calls.len(), 3);

    let cands = member_names_for(db.db(), a, "join");
    let sig = &candidates_at_site(&ctx, &cands, Site::ImplicitSelf)[0];
    let int_ty = common::prim_ty(db.db(), PrimitiveType::Int);
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let str_arr = common::array_ty(db.db(), str_ty);

    let args0 = match &ctx.bwsm.body.exprs[calls[0]] {
        vlie_hir_queries::Expr::Call { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    record_invocation(
        &mut ctx,
        calls[0],
        sig,
        Phase::Strict,
        &args0,
        &[int_ty, str_arr],
        &[],
    );
    assert_eq!(ctx.in_progress.invocations[&calls[0]].vararg_element, None);

    let args1 = match &ctx.bwsm.body.exprs[calls[1]] {
        vlie_hir_queries::Expr::Call { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    record_invocation(
        &mut ctx,
        calls[1],
        sig,
        Phase::Variable,
        &args1,
        &[int_ty, str_ty, str_ty],
        &[],
    );
    assert_eq!(
        ctx.in_progress.invocations[&calls[1]].vararg_element,
        Some(str_ty)
    );

    let args2 = match &ctx.bwsm.body.exprs[calls[2]] {
        vlie_hir_queries::Expr::Call { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    record_invocation(
        &mut ctx,
        calls[2],
        sig,
        Phase::Variable,
        &args2,
        &[int_ty],
        &[],
    );
    assert_eq!(
        ctx.in_progress.invocations[&calls[2]].vararg_element,
        Some(str_ty)
    );
}

#[test]
fn record_invocation_tracks_unchecked_raw_args_and_excludes_diamond_args() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.ArrayList;\n\
         import java.util.List;\n\
         class A {\n\
             void consume(List<String> a, List<String> b) {}\n\
             void caller(List raw) { consume(raw, new ArrayList<>()); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "consume");
    let cands = member_names_for(db.db(), a, "consume");
    let sig = &candidates_at_site(&ctx, &cands, Site::ImplicitSelf)[0];
    let raw_list = java_class_ty(db.db(), "java.util", "List");
    let raw_arr = java_class_ty(db.db(), "java.util", "ArrayList");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let list_str = java_generic_ty(db.db(), "java.util", "List", &[TypeArg::Invariant(str_ty)]);

    record_invocation(
        &mut ctx,
        call_expr,
        sig,
        Phase::Strict,
        &args,
        &[raw_list, raw_arr],
        &[],
    );
    let inv = &ctx.in_progress.invocations[&call_expr];
    assert!(inv.is_unchecked());
    assert_eq!(inv.unchecked_args, vec![(args[0], list_str)]);
}

#[test]
fn record_invocation_lowering_facts_toggle_controls_signature_and_arg_targets() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             String greet(String name, int count) { return name; }\n\
             void caller() {\n\
                 greet(\"a\", 1);\n\
                 greet(\"b\", 2);\n\
             }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let calls = common::find_all_exprs_sorted(
        &ctx,
        |e| matches!(e, vlie_hir_queries::Expr::Call { method_name, .. } if method_name.as_str() == "greet"),
    );
    let cands = member_names_for(db.db(), a, "greet");
    let sig = &candidates_at_site(&ctx, &cands, Site::ImplicitSelf)[0];
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let int_ty = common::prim_ty(db.db(), PrimitiveType::Int);

    // Default `record_lowering_facts == false`.
    let args0 = match &ctx.bwsm.body.exprs[calls[0]] {
        vlie_hir_queries::Expr::Call { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    record_invocation(
        &mut ctx,
        calls[0],
        sig,
        Phase::Strict,
        &args0,
        &[str_ty, int_ty],
        &[],
    );
    let inv0 = &ctx.in_progress.invocations[&calls[0]];
    assert!(inv0.signature_parameters.is_none());
    assert!(inv0.signature_result.is_none());
    assert!(!ctx.call_arg_targets.contains_key(&calls[0]));

    // With `record_lowering_facts == true`.
    ctx.record_lowering_facts = true;
    let args1 = match &ctx.bwsm.body.exprs[calls[1]] {
        vlie_hir_queries::Expr::Call { args, .. } => args.to_vec(),
        _ => unreachable!(),
    };
    record_invocation(
        &mut ctx,
        calls[1],
        sig,
        Phase::Strict,
        &args1,
        &[str_ty, int_ty],
        &[],
    );
    let inv1 = &ctx.in_progress.invocations[&calls[1]];
    assert_eq!(
        inv1.signature_parameters.as_deref(),
        Some([str_ty, int_ty].as_slice())
    );
    assert_eq!(inv1.signature_result, Some(str_ty));
    assert_eq!(
        ctx.call_arg_targets.get(&calls[1]),
        Some(&vec![(args1[0], str_ty), (args1[1], int_ty)])
    );
}

#[test]
fn record_invocation_sets_unchecked_bound_and_merges_deduped_checked_args() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.List;\n\
         class A {\n\
             <T extends Comparable<T>> void sort(T item, List<String> list) {}\n\
             void caller(Comparable rawCmp, List rawList) {\n\
                 sort(rawCmp, rawList);\n\
             }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "sort");
    let cands = member_names_for(db.db(), a, "sort");
    let sig = &candidates_at_site(&ctx, &cands, Site::ImplicitSelf)[0];
    let raw_cmp = java_class_ty(db.db(), "java.lang", "Comparable");
    let raw_list = java_class_ty(db.db(), "java.util", "List");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let list_str = java_generic_ty(db.db(), "java.util", "List", &[TypeArg::Invariant(str_ty)]);

    // Pre-populate unchecked_checked_args with one duplicate (args[1]) and one new entry (args[0]).
    ctx.unchecked_checked_args
        .insert(call_expr, vec![(args[1], list_str), (args[0], raw_cmp)]);
    ctx.unchecked_reduction_invocations.insert(call_expr);

    record_invocation(
        &mut ctx,
        call_expr,
        sig,
        Phase::Strict,
        &args,
        &[raw_cmp, raw_list],
        &[raw_cmp],
    );
    let inv = &ctx.in_progress.invocations[&call_expr];
    assert!(inv.unchecked_bound);
    assert!(inv.method_type_params.is_some());
    assert!(inv.is_unchecked());
    // args[1] must appear only once (deduplicated), and args[0] must be merged in.
    assert_eq!(inv.unchecked_args.len(), 2);
    assert_eq!(inv.unchecked_args[0], (args[1], list_str));
    assert_eq!(inv.unchecked_args[1], (args[0], raw_cmp));
}
