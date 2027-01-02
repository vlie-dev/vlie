// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for single generic concrete-param/varargs/bound mismatches (`J11003`, `J11004`,
//! `J10003`), non-varargs mismatches compact/verbose/anonymous (`J11003`, `J11015`),
//! varargs element mismatches (`J11004`), and multi-overload fallback (`J11002`).

use vlie_diagnostics::DiagnosticKind;
use vlie_inference_candidate_preparation::candidate_diagnostics::diagnose_call_application;
use vlie_inference_context::state::{Applicability, CallArguments, CallSelection, Site};
use vlie_inference_overload_applicability::overload_selection::CallSelectionOps as _;
use vlie_item_tree::CONSTRUCTOR_NAME;
use vlie_type_model::{InferTy, PrimitiveType, Type, TypeArg};

use super::{
    candidates_at_site, diag_kinds, find_call, find_new, find_new_anon, java_class_ty, java_db,
    java_db_verbose, java_generic_ty, member_names_for, receiver_site,
};
use crate::common;

#[test]
fn single_generic_candidate_rejects_concrete_param_with_j11003() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             <T> void tag(int id, T payload) {}\n\
             void caller() { tag(\"notAnInt\", \"ok\"); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "tag");
    let candidates = member_names_for(db.db(), a, "tag");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [InferTy::Resolved(str_ty), InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "tag",
        &candidates,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::ArgumentTypeMismatch]);
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.expr_diagnostic_range(args[0])
    );
}

#[test]
fn single_generic_varargs_candidate_rejects_concrete_tail_element_with_j11004() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             <T> void batch(T first, int... counts) {}\n\
             void caller() { batch(\"ok\", 1, \"bad\"); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "batch");
    let candidates = member_names_for(db.db(), a, "batch");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [
        InferTy::Resolved(str_ty),
        InferTy::IntLiteral,
        InferTy::Resolved(str_ty),
    ];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "batch",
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
        vec![DiagnosticKind::VarargsArgumentMismatch]
    );
    assert_eq!(ctx.in_progress.diagnostics[0].args[0].as_str(), "3");
}

#[test]
fn single_generic_candidate_defers_type_param_mismatch_to_inference() {
    let (db, sf) = java_db(
        "package p;\n\
         import java.util.List;\n\
         class A {\n\
             <T> void copy(List<T> dst, T elem) {}\n\
             void caller(List<String> list) { copy(list, \"x\"); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "copy");
    let candidates = member_names_for(db.db(), a, "copy");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let int_ty = java_class_ty(db.db(), "java.lang", "Integer");
    let list_str = java_generic_ty(db.db(), "java.util", "List", &[TypeArg::Invariant(str_ty)]);
    let arg_tys = [InferTy::Resolved(list_str), InferTy::Resolved(int_ty)];
    // Construct a selection with no applicable candidates so we reach the generic-candidate branch.
    let lists = candidates_at_site(&ctx, &candidates, Site::ImplicitSelf);
    let sel = CallSelection {
        lists,
        accessible: None,
        type_args: Vec::new(),
        pertinent: vec![list_str, int_ty],
        applicable: None,
        best: None,
        has_unique_best: false,
        undecided: false,
    };
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "copy",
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
fn generic_constructor_bound_violation_emits_j10003() {
    let (db, sf) = java_db(
        "package p;\n\
         class NumBox {\n\
             <T extends Number> NumBox(T value) {}\n\
             void caller() { new NumBox(\"bad\"); }\n\
         }\n",
    );
    let num_box = common::resolve_class(db.db(), "p", "NumBox");
    let caller_idx = common::member_index_named(db.db(), num_box, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (new_expr, args) = find_new(&ctx);
    let candidates = member_names_for(db.db(), num_box, CONSTRUCTOR_NAME);
    let box_ty = java_class_ty(db.db(), "p", "NumBox");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [InferTy::Resolved(str_ty)];
    let lists = candidates_at_site(&ctx, &candidates, receiver_site(box_ty));
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        new_expr,
        "NumBox",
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
        vec![DiagnosticKind::InferredTypeViolatesBounds]
    );
}

#[test]
fn generic_constructor_bound_violation_with_boxed_primitive_emits_j10003() {
    let (db, sf) = java_db(
        "package p;\n\
         class TextBox {\n\
             <T extends CharSequence> TextBox(T value) {}\n\
             void caller() { new TextBox(42); }\n\
         }\n",
    );
    let text_box = common::resolve_class(db.db(), "p", "TextBox");
    let caller_idx = common::member_index_named(db.db(), text_box, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (new_expr, args) = find_new(&ctx);
    let candidates = member_names_for(db.db(), text_box, CONSTRUCTOR_NAME);
    let box_ty = java_class_ty(db.db(), "p", "TextBox");
    let arg_tys = [InferTy::IntLiteral];
    let lists = candidates_at_site(&ctx, &candidates, receiver_site(box_ty));
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        new_expr,
        "TextBox",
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
        vec![DiagnosticKind::InferredTypeViolatesBounds]
    );
}

#[test]
fn generic_constructor_within_bound_succeeds_cleanly() {
    let (db, sf) = java_db(
        "package p;\n\
         class NumBox {\n\
             <T extends Number> NumBox(T value) {}\n\
             void caller() { new NumBox(42); }\n\
         }\n",
    );
    let num_box = common::resolve_class(db.db(), "p", "NumBox");
    let caller_idx = common::member_index_named(db.db(), num_box, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (new_expr, args) = find_new(&ctx);
    let candidates = member_names_for(db.db(), num_box, CONSTRUCTOR_NAME);
    let box_ty = java_class_ty(db.db(), "p", "NumBox");
    let arg_tys = [InferTy::IntLiteral];
    let lists = candidates_at_site(&ctx, &candidates, receiver_site(box_ty));
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        new_expr,
        "NumBox",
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
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn single_non_vararg_type_mismatch_uses_arg_range_in_compact_and_call_range_in_verbose() {
    let src = "package p;\n\
               class A {\n\
                   void accept(int a, String b) {}\n\
                   void caller() { accept(1, 2); }\n\
               }\n";
    let (db_c, sf_c) = java_db(src);
    let a_c = common::resolve_class(db_c.db(), "p", "A");
    let caller_c = common::member_index_named(db_c.db(), a_c, "caller");
    let mut ctx_c = common::context_for(db_c.db(), sf_c, 0, caller_c);
    let (call_c, args_c) = find_call(&ctx_c, "accept");
    let cands_c = member_names_for(db_c.db(), a_c, "accept");
    let tys_c = [InferTy::IntLiteral, InferTy::IntLiteral];
    let sel_c = CallSelection::of_call(&ctx_c, &cands_c, &tys_c, &args_c, true, None, &[]);
    let d_c = diagnose_call_application(
        &mut ctx_c,
        call_c,
        "accept",
        &cands_c,
        &sel_c,
        &CallArguments {
            exprs: &args_c,
            types: &tys_c,
        },
        None,
    );
    assert_eq!(d_c.applicability, Applicability::NoneApplies);
    assert_eq!(
        diag_kinds(&ctx_c),
        vec![DiagnosticKind::ArgumentTypeMismatch]
    );
    assert_eq!(
        ctx_c.in_progress.diagnostics[0].range,
        ctx_c.expr_diagnostic_range(args_c[1])
    );
    assert_eq!(ctx_c.in_progress.diagnostics[0].args[0].as_str(), "2");

    let (db_v, sf_v) = java_db_verbose(src);
    let a_v = common::resolve_class(db_v.db(), "p", "A");
    let caller_v = common::member_index_named(db_v.db(), a_v, "caller");
    let mut ctx_v = common::context_for(db_v.db(), sf_v, 0, caller_v);
    let (call_v, args_v) = find_call(&ctx_v, "accept");
    let cands_v = member_names_for(db_v.db(), a_v, "accept");
    let tys_v = [InferTy::IntLiteral, InferTy::IntLiteral];
    let sel_v = CallSelection::of_call(&ctx_v, &cands_v, &tys_v, &args_v, true, None, &[]);
    let d_v = diagnose_call_application(
        &mut ctx_v,
        call_v,
        "accept",
        &cands_v,
        &sel_v,
        &CallArguments {
            exprs: &args_v,
            types: &tys_v,
        },
        None,
    );
    assert_eq!(d_v.applicability, Applicability::NoneApplies);
    assert_eq!(
        diag_kinds(&ctx_v),
        vec![DiagnosticKind::ArgumentTypeMismatch]
    );
    assert_eq!(
        ctx_v.in_progress.diagnostics[0].range,
        ctx_v.invocation_range(call_v)
    );
}

#[test]
fn anonymous_class_constructor_mismatch_echoes_j11015_in_compact_only() {
    let src = "package p;\n\
               class Base {\n\
                   Base(String s) {}\n\
                   void caller() { new Base(42) {}; }\n\
               }\n";
    let (db_c, sf_c) = java_db(src);
    let base_c = common::resolve_class(db_c.db(), "p", "Base");
    let caller_c = common::member_index_named(db_c.db(), base_c, "caller");
    let mut ctx_c = common::context_for(db_c.db(), sf_c, 0, caller_c);
    let (anon_c, args_c) = find_new_anon(&ctx_c);
    let cands_c = member_names_for(db_c.db(), base_c, CONSTRUCTOR_NAME);
    let base_ty_c = java_class_ty(db_c.db(), "p", "Base");
    let lists_c = candidates_at_site(&ctx_c, &cands_c, receiver_site(base_ty_c));
    let tys_c = [InferTy::IntLiteral];
    let sel_c = CallSelection::of_candidates(&ctx_c, lists_c, &tys_c, &args_c, &[]);
    let _ = diagnose_call_application(
        &mut ctx_c,
        anon_c,
        "Base",
        &cands_c,
        &sel_c,
        &CallArguments {
            exprs: &args_c,
            types: &tys_c,
        },
        None,
    );
    assert_eq!(
        diag_kinds(&ctx_c),
        vec![
            DiagnosticKind::ArgumentTypeMismatch,
            DiagnosticKind::AnonymousClassConstructorNotFound,
        ]
    );

    let (db_v, sf_v) = java_db_verbose(src);
    let base_v = common::resolve_class(db_v.db(), "p", "Base");
    let caller_v = common::member_index_named(db_v.db(), base_v, "caller");
    let mut ctx_v = common::context_for(db_v.db(), sf_v, 0, caller_v);
    let (anon_v, args_v) = find_new_anon(&ctx_v);
    let cands_v = member_names_for(db_v.db(), base_v, CONSTRUCTOR_NAME);
    let base_ty_v = java_class_ty(db_v.db(), "p", "Base");
    let lists_v = candidates_at_site(&ctx_v, &cands_v, receiver_site(base_ty_v));
    let tys_v = [InferTy::IntLiteral];
    let sel_v = CallSelection::of_candidates(&ctx_v, lists_v, &tys_v, &args_v, &[]);
    let _ = diagnose_call_application(
        &mut ctx_v,
        anon_v,
        "Base",
        &cands_v,
        &sel_v,
        &CallArguments {
            exprs: &args_v,
            types: &tys_v,
        },
        None,
    );
    assert_eq!(
        diag_kinds(&ctx_v),
        vec![DiagnosticKind::ArgumentTypeMismatch]
    );
    assert_eq!(
        ctx_v.in_progress.diagnostics[0].range,
        ctx_v.creation_head_range(anon_v)
    );
}

#[test]
fn single_varargs_candidate_tail_mismatch_emits_j11004() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void fmt(int tag, String... parts) {}\n\
             void caller() { fmt(1, \"ok\", 99); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "fmt");
    let candidates = member_names_for(db.db(), a, "fmt");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [
        InferTy::IntLiteral,
        InferTy::Resolved(str_ty),
        InferTy::IntLiteral,
    ];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "fmt",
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
        vec![DiagnosticKind::VarargsArgumentMismatch]
    );
    let d = &ctx.in_progress.diagnostics[0];
    assert_eq!(d.args[0].as_str(), "3");
    assert_eq!(d.args[1].as_str(), "fmt");
}

#[test]
fn single_varargs_candidate_fixed_param_mismatch_falls_through_to_j11002() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void fmt(int tag, String... parts) {}\n\
             void caller() { fmt(\"bad\", \"ok\"); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "fmt");
    let candidates = member_names_for(db.db(), a, "fmt");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [InferTy::Resolved(str_ty), InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "fmt",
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
fn polymorphic_signature_with_lambda_argument_emits_varargs_mismatch_j11004() {
    let (db, sf) = java_db(
        "package p;\n\
         class Handle {\n\
             Object invoke(Object... args) { return null; }\n\
             void caller() { invoke(1, () -> {}); }\n\
         }\n",
    );
    let handle = common::resolve_class(db.db(), "p", "Handle");
    let caller_idx = common::member_index_named(db.db(), handle, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "invoke");
    let candidates = member_names_for(db.db(), handle, "invoke");
    let mut lists = candidates_at_site(&ctx, &candidates, Site::ImplicitSelf);
    lists[0].polymorphic_signature = true;
    let arg_tys = [InferTy::IntLiteral, ctx.error_ty()];
    let sel = CallSelection {
        lists,
        accessible: None,
        type_args: Vec::new(),
        pertinent: vec![
            common::prim_ty(db.db(), PrimitiveType::Int),
            Type::new_error(db.db()),
        ],
        applicable: None,
        best: None,
        has_unique_best: false,
        undecided: false,
    };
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
    assert_eq!(diag.applicability, Applicability::NoneApplies);
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::VarargsArgumentMismatch]
    );
    assert_eq!(ctx.in_progress.diagnostics[0].args[0].as_str(), "2");
}

#[test]
fn varargs_survivor_beside_different_arity_overload_falls_through_to_j11002() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void f(int a, int b) {}\n\
             void f(String... parts) {}\n\
             void caller() { f(42); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "f");
    let candidates = member_names_for(db.db(), a, "f");
    let arg_tys = [InferTy::IntLiteral];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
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
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::NoApplicableOverload]);
}

#[test]
fn lone_non_vararg_survivor_beside_different_arity_overload_emits_j11003() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void parse(String s) {}\n\
             void parse(String s, int radix) {}\n\
             void caller() { parse(42); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "parse");
    let candidates = member_names_for(db.db(), a, "parse");
    let arg_tys = [InferTy::IntLiteral];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "parse",
        &candidates,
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
fn multiple_same_arity_inapplicable_overloads_emit_j11002() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void f(String s) {}\n\
             void f(Double d) {}\n\
             void caller() { f(true); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "f");
    let candidates = member_names_for(db.db(), a, "f");
    let bool_ty = common::prim_ty(db.db(), PrimitiveType::Boolean);
    let arg_tys = [InferTy::Resolved(bool_ty)];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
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
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::NoApplicableOverload]);
    assert_eq!(ctx.in_progress.diagnostics[0].args[0].as_str(), "f");
}

#[test]
fn error_parameter_on_single_non_vararg_candidate_is_skipped_and_next_checked() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void f(UnknownParam u, String s) {}\n\
             void caller() { f(null, 42); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "f");
    let candidates = member_names_for(db.db(), a, "f");
    let null_ty = Type::new_never(db.db(), vlie_type_model::Nullability::Nullable);
    let arg_tys = [InferTy::Resolved(null_ty), InferTy::IntLiteral];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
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
    assert_eq!(diag_kinds(&ctx), vec![DiagnosticKind::ArgumentTypeMismatch]);
    assert_eq!(ctx.in_progress.diagnostics[0].args[0].as_str(), "2");
}
