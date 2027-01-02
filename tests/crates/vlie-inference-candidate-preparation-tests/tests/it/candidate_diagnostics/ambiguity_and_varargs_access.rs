// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `diagnose_call_application` specificity winners, ambiguity detection
//! (`J11006`), unknown-input suppression, functional ambiguity preservation, and
//! variable-arity element accessibility (`J11014`).

use vlie_diagnostics::DiagnosticKind;
use vlie_inference_candidate_preparation::candidate_diagnostics::diagnose_call_application;
use vlie_inference_context::state::{Applicability, CallArguments, CallSelection, Phase};
use vlie_inference_overload_applicability::overload_selection::CallSelectionOps as _;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type};

use super::{
    candidates_at_site, diag_kinds, find_call, java_class_ty, java_db, java_multi_db,
    member_names_for, receiver_site,
};
use crate::common;

#[test]
fn unique_most_specific_overload_resolves_without_ambiguity() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void pick(Object o) {}\n\
             void pick(CharSequence cs) {}\n\
             void pick(String s) {}\n\
             void caller() { pick(\"hello\"); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "pick");
    let candidates = member_names_for(db.db(), a, "pick");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "pick",
        &candidates,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::Applies);
    let selected = diag.selected.expect("expected String overload");
    assert_eq!(selected.params, vec![str_ty]);
    assert!(diag.fixed_arity_varargs.is_some());
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn ambiguous_null_call_emits_ambiguous_method_invocation() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void pick(String s) {}\n\
             void pick(Integer i) {}\n\
             void caller() { pick(null); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "pick");
    let candidates = member_names_for(db.db(), a, "pick");
    let null_ty = Type::new_never(db.db(), Nullability::Nullable);
    let arg_tys = [InferTy::Resolved(null_ty)];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "pick",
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
    assert!(diag.fixed_arity_varargs.is_none());
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::AmbiguousMethodInvocation]
    );
    assert_eq!(ctx.in_progress.diagnostics[0].args[0].as_str(), "pick");
    assert_eq!(
        ctx.in_progress.diagnostics[0].range,
        ctx.invocation_range(call_expr)
    );
    assert!(!ctx.in_progress.invocations.contains_key(&call_expr));
}

#[test]
fn ambiguous_primitive_widening_pair_emits_ambiguous_diagnostic() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void pair(int a, long b) {}\n\
             void pair(long a, int b) {}\n\
             void caller() { pair(1, 2); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "pair");
    let candidates = member_names_for(db.db(), a, "pair");
    let int_ty = common::prim_ty(db.db(), PrimitiveType::Int);
    let arg_tys = [InferTy::Resolved(int_ty), InferTy::Resolved(int_ty)];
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
    assert_eq!(diag.applicability, Applicability::Applies);
    assert!(diag.selected.is_none());
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::AmbiguousMethodInvocation]
    );
}

#[test]
fn ambiguous_unrelated_interfaces_emits_ambiguous_diagnostic() {
    let (db, sf) = java_db(
        "package p;\n\
         interface Left {}\n\
         interface Right {}\n\
         class Both implements Left, Right {}\n\
         class Host {\n\
             void handle(Left l) {}\n\
             void handle(Right r) {}\n\
             void caller(Both b) { handle(b); }\n\
         }\n",
    );
    let host = common::resolve_class(db.db(), "p", "Host");
    let caller_idx = common::member_index_named(db.db(), host, "caller");
    let mut ctx = common::context_for(db.db(), sf, 3, caller_idx);
    let (call_expr, args) = find_call(&ctx, "handle");
    let candidates = member_names_for(db.db(), host, "handle");
    let both_ty = java_class_ty(db.db(), "p", "Both");
    let arg_tys = [InferTy::Resolved(both_ty)];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "handle",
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
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::AmbiguousMethodInvocation]
    );
}

#[test]
fn error_argument_suppresses_ambiguity_diagnostic() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void assertThat(Boolean b) {}\n\
             void assertThat(Integer i) {}\n\
             void caller() { assertThat(unknown); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "assertThat");
    let candidates = member_names_for(db.db(), a, "assertThat");
    let arg_tys = [ctx.error_ty()];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "assertThat",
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
    assert!(diag.fixed_arity_varargs.is_none());
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn error_parameter_on_sibling_overload_suppresses_ambiguity() {
    let (db, sf) = java_db(
        "package p;\n\
         class A {\n\
             void isRecord(String s) {}\n\
             void isRecord(MissingExternalType m) {}\n\
             void caller(String s) { isRecord(s); }\n\
         }\n",
    );
    let a = common::resolve_class(db.db(), "p", "A");
    let caller_idx = common::member_index_named(db.db(), a, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "isRecord");
    let candidates = member_names_for(db.db(), a, "isRecord");
    let str_ty = java_class_ty(db.db(), "java.lang", "String");
    let arg_tys = [InferTy::Resolved(str_ty)];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "isRecord",
        &candidates,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::Applies);
    assert!(diag.fixed_arity_varargs.is_none());
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn ambiguous_lambda_overloads_do_not_suppress_ambiguity() {
    let (db, sf) = java_db(
        "package p;\n\
         @FunctionalInterface interface FnA { void go(); }\n\
         @FunctionalInterface interface FnB { void go(); }\n\
         class Host {\n\
             void run(FnA a) {}\n\
             void run(FnB b) {}\n\
             void caller() { run(() -> {}); }\n\
         }\n",
    );
    let host = common::resolve_class(db.db(), "p", "Host");
    let caller_idx = common::member_index_named(db.db(), host, "caller");
    let mut ctx = common::context_for(db.db(), sf, 2, caller_idx);
    let (call_expr, args) = find_call(&ctx, "run");
    let candidates = member_names_for(db.db(), host, "run");
    let arg_tys = [ctx.error_ty()];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "run",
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
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::AmbiguousMethodInvocation]
    );
}

#[test]
fn single_applicable_candidate_with_lambda_records_invocation_despite_placeholder_error() {
    let (db, sf) = java_db(
        "package p;\n\
         class Host {\n\
             void run(Runnable r) {}\n\
             void caller() { run(() -> {}); }\n\
         }\n",
    );
    let host = common::resolve_class(db.db(), "p", "Host");
    let caller_idx = common::member_index_named(db.db(), host, "caller");
    let mut ctx = common::context_for(db.db(), sf, 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "run");
    let candidates = member_names_for(db.db(), host, "run");
    let arg_tys = [ctx.error_ty()];
    let sel = CallSelection::of_call(&ctx, &candidates, &arg_tys, &args, true, None, &[]);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "run",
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
    assert!(ctx.in_progress.invocations.contains_key(&call_expr));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn inaccessible_varargs_element_in_variable_phase_emits_j11014() {
    let (db, sfs) = java_multi_db(
        &[
            "package lib;\n\
             class Hidden {}\n\
             public class Api {\n\
                 public static void accept(Hidden... items) {}\n\
             }\n",
            "package app;\n\
             import lib.Api;\n\
             public class Client {\n\
                 void caller() { Api.accept(); }\n\
             }\n",
        ],
        false,
    );
    let api = common::resolve_class(db.db(), "lib", "Api");
    let client = common::resolve_class(db.db(), "app", "Client");
    let caller_idx = common::member_index_named(db.db(), client, "caller");
    let mut ctx = common::context_for(db.db(), sfs[1], 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "accept");
    let candidates = member_names_for(db.db(), api, "accept");
    let api_ty = java_class_ty(db.db(), "lib", "Api");
    let lists = candidates_at_site(&ctx, &candidates, receiver_site(api_ty));
    let sel = CallSelection::of_candidates(&ctx, lists, &[], &args, &[]);
    assert_eq!(sel.applicable().0, Phase::Variable);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "accept",
        &candidates,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &[],
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::Applies);
    assert!(diag.selected.is_some());
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::InaccessibleVarargsType]
    );
    assert_eq!(ctx.in_progress.diagnostics[0].args[0].as_str(), "Hidden");
    assert_eq!(ctx.in_progress.diagnostics[0].args[1].as_str(), "accept");
}

#[test]
fn inaccessible_varargs_element_passed_as_array_in_strict_phase_does_not_emit_j11014() {
    let (db, sfs) = java_multi_db(
        &[
            "package lib;\n\
             class Hidden {}\n\
             public class Api {\n\
                 public static void accept(Hidden... items) {}\n\
             }\n",
            "package app;\n\
             import lib.Api;\n\
             public class Client {\n\
                 void caller() { Api.accept(null); }\n\
             }\n",
        ],
        false,
    );
    let api = common::resolve_class(db.db(), "lib", "Api");
    let client = common::resolve_class(db.db(), "app", "Client");
    let caller_idx = common::member_index_named(db.db(), client, "caller");
    let mut ctx = common::context_for(db.db(), sfs[1], 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "accept");
    let candidates = member_names_for(db.db(), api, "accept");
    let api_ty = java_class_ty(db.db(), "lib", "Api");
    let lists = candidates_at_site(&ctx, &candidates, receiver_site(api_ty));
    let null_ty = Type::new_never(db.db(), Nullability::Nullable);
    let arg_tys = [InferTy::Resolved(null_ty)];
    let sel = CallSelection::of_candidates(&ctx, lists, &arg_tys, &args, &[]);
    assert_eq!(sel.applicable().0, Phase::Strict);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "accept",
        &candidates,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &arg_tys,
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::Applies);
    assert!(diag.fixed_arity_varargs.is_some());
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn accessible_varargs_element_in_same_package_emits_no_j11014() {
    let (db, sf) = java_db(
        "package lib;\n\
         class PackageLocal {}\n\
         public class Api {\n\
             public static void accept(PackageLocal... items) {}\n\
             void caller() { accept(); }\n\
         }\n",
    );
    let api = common::resolve_class(db.db(), "lib", "Api");
    let caller_idx = common::member_index_named(db.db(), api, "caller");
    let mut ctx = common::context_for(db.db(), sf, 1, caller_idx);
    let (call_expr, args) = find_call(&ctx, "accept");
    let candidates = member_names_for(db.db(), api, "accept");
    let sel = CallSelection::of_call(&ctx, &candidates, &[], &args, true, None, &[]);
    assert_eq!(sel.applicable().0, Phase::Variable);
    let diag = diagnose_call_application(
        &mut ctx,
        call_expr,
        "accept",
        &candidates,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &[],
        },
        None,
    );
    assert_eq!(diag.applicability, Applicability::Applies);
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn nested_array_inaccessible_varargs_element_unwraps_and_emits_j11014() {
    let (db, sfs) = java_multi_db(
        &[
            "package lib;\n\
             class Hidden {}\n\
             public class Api {\n\
                 public static void accept(Hidden[]... matrix) {}\n\
             }\n",
            "package app;\n\
             import lib.Api;\n\
             public class Client {\n\
                 void caller() { Api.accept(); }\n\
             }\n",
        ],
        false,
    );
    let api = common::resolve_class(db.db(), "lib", "Api");
    let client = common::resolve_class(db.db(), "app", "Client");
    let caller_idx = common::member_index_named(db.db(), client, "caller");
    let mut ctx = common::context_for(db.db(), sfs[1], 0, caller_idx);
    let (call_expr, args) = find_call(&ctx, "accept");
    let candidates = member_names_for(db.db(), api, "accept");
    let api_ty = java_class_ty(db.db(), "lib", "Api");
    let lists = candidates_at_site(&ctx, &candidates, receiver_site(api_ty));
    let sel = CallSelection::of_candidates(&ctx, lists, &[], &args, &[]);
    assert_eq!(sel.applicable().0, Phase::Variable);
    let _ = diagnose_call_application(
        &mut ctx,
        call_expr,
        "accept",
        &candidates,
        &sel,
        &CallArguments {
            exprs: &args,
            types: &[],
        },
        None,
    );
    assert_eq!(
        diag_kinds(&ctx),
        vec![DiagnosticKind::InaccessibleVarargsType]
    );
    assert_eq!(ctx.in_progress.diagnostics[0].args[0].as_str(), "Hidden");
}
