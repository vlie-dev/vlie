// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Receiver-miss classification and return-type recovery.

use vlie_declaration_index::KotlinApiUseSite;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_call_completion::call_result_completion::receiver_miss;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_lookup::call_site::ReceiverAccess;
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability, TypeKind};

use crate::setup::{binding, call, class, function, kotlin};

#[test]
fn receiver_miss_generic_extension_with_explicit_witness_recovers_concrete_result() {
    kotlin(
        "class A; class B; class C; fun <T> A.pick(): T = TODO(); fun test(b: B) = b.pick<C>()",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            let Expr::Call { type_args, .. } = &ctx.bwsm.body.exprs[expr] else {
                panic!("call")
            };
            assert_eq!(type_args.len(), 1);
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &[],
                type_args,
                pass: Pass::Final,
            };
            let miss = receiver_miss::<InferenceWalk>(ctx, expr, "pick", b, ReceiverAccess::Call);
            assert_eq!(
                miss.diagnostic(),
                DiagnosticKind::KUnresolvedReferenceWrongReceiver
            );
            assert_eq!(
                miss.recovered_result(ctx, &request),
                Some(InferTy::Resolved(c))
            );
            assert!(
                !ctx.in_progress.method_type_args.contains_key(&expr),
                "recovery does not publish an actual invocation"
            );
            assert!(
                ctx.in_progress.diagnostics.is_empty(),
                "classification leaves reporting to the caller"
            );
        },
    );
}

#[test]
fn receiver_miss_generic_extension_without_witness_keeps_unknown_result_parameter() {
    kotlin(
        "class A; class B; class Box<T>; fun <T> A.pick(): Box<T> = TODO(); \
         fun test(b: B) = b.pick()",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let b = class(ctx, "B");
            let boxed = class(ctx, "Box");
            let TypeKind::Applied { base, .. } = *boxed.kind(ctx.db) else {
                panic!("Box")
            };
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Final,
            };
            let miss = receiver_miss::<InferenceWalk>(ctx, expr, "pick", b, ReceiverAccess::Call);
            assert_eq!(
                miss.diagnostic(),
                DiagnosticKind::KUnresolvedReferenceWrongReceiver
            );
            let Some(InferTy::Resolved(result)) = miss.recovered_result(ctx, &request) else {
                panic!("recovery of declared container");
            };
            assert!(
                matches!(result.kind(ctx.db), TypeKind::Applied { base: actual, args, .. }
                if *actual == base && args.iter().any(|arg| matches!(arg,
                    vlie_type_model::TypeArg::Invariant(ty) if ty.has_error(ctx.db))))
            );
            assert!(ctx.in_progress.method_type_args.is_empty());
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn receiver_miss_property_lookup_considers_extension_property_but_call_lookup_does_not() {
    kotlin(
        "class A; class B; val A.alias: B get() = B(); fun test(b: B) = b.alias",
        |ctx| {
            let expr = ctx
                .bwsm
                .body
                .exprs
                .iter()
                .find_map(|(id, expr)| match expr {
                    Expr::FieldAccess { name, .. } if name.as_str() == "alias" => Some(id),
                    _ => None,
                })
                .expect("extension property read");
            let b = class(ctx, "B");
            for use_site in [KotlinApiUseSite::Read, KotlinApiUseSite::Reference] {
                let miss = receiver_miss::<InferenceWalk>(
                    ctx,
                    expr,
                    "alias",
                    b,
                    ReceiverAccess::Property(use_site),
                );
                assert_eq!(
                    miss.diagnostic(),
                    DiagnosticKind::KUnresolvedReferenceWrongReceiver,
                    "{use_site:?}",
                );
            }
            let miss = receiver_miss::<InferenceWalk>(ctx, expr, "alias", b, ReceiverAccess::Call);
            assert_eq!(miss.diagnostic(), DiagnosticKind::KUnresolvedReference);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn receiver_miss_deduplicates_same_arity_receiver_function_values_in_nested_scopes() {
    kotlin(
        "class A; class B; class C; class D; \
         fun test(a: A, f: B.() -> C, inner: B.() -> D) = scope { \
         val f = inner\n a.f() }",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            let d = class(ctx, "D");
            let outer = binding(ctx, "f");
            let inner = ctx
                .bwsm
                .body
                .bindings
                .iter()
                .find_map(|(id, binding)| (binding.name == "f" && id != outer).then_some(id))
                .expect("shadowing local");
            ctx.binding_types.insert(
                outer,
                InferTy::Resolved(function(ctx, Some(b), &[], c, Nullability::NotNull)),
            );
            ctx.binding_types.insert(
                inner,
                InferTy::Resolved(function(ctx, Some(b), &[], d, Nullability::NotNull)),
            );
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Final,
            };
            let miss = receiver_miss::<InferenceWalk>(ctx, expr, "f", a, ReceiverAccess::Call);
            assert_eq!(
                miss.diagnostic(),
                DiagnosticKind::KUnresolvedReferenceWrongReceiver
            );
            // Both candidates refer to the same canonical Function1.invoke.
            // Recovery retains the last occurrence in the ordered tower.
            assert_eq!(
                miss.recovered_result(ctx, &call),
                Some(InferTy::Resolved(c))
            );
        },
    );
}

#[test]
fn receiver_miss_distinguishes_different_arity_receiver_function_values() {
    kotlin(
        "class A; class B; class C; class D; \
         fun test(a: A, f: B.() -> C, inner: B.(A) -> D) = scope { \
         val f = inner\n a.f() }",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            let d = class(ctx, "D");
            let outer = binding(ctx, "f");
            let inner = ctx
                .bwsm
                .body
                .bindings
                .iter()
                .find_map(|(id, binding)| (binding.name == "f" && id != outer).then_some(id))
                .expect("shadowing local");
            ctx.binding_types.insert(
                outer,
                InferTy::Resolved(function(ctx, Some(b), &[], c, Nullability::NotNull)),
            );
            ctx.binding_types.insert(
                inner,
                InferTy::Resolved(function(ctx, Some(b), &[a], d, Nullability::NotNull)),
            );
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Final,
            };
            let miss = receiver_miss::<InferenceWalk>(ctx, expr, "f", a, ReceiverAccess::Call);
            assert_eq!(miss.diagnostic(), DiagnosticKind::KInapplicableCandidate);
            assert_eq!(miss.recovered_result(ctx, &request), None);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn receiver_miss_declared_extension_and_function_value_are_distinct_candidates() {
    kotlin(
        "class A; class B; class C; fun B.f(): C = C(); \
         fun test(a: A, f: B.() -> C) = a.f()",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            let local = binding(ctx, "f");
            ctx.binding_types.insert(
                local,
                InferTy::Resolved(function(ctx, Some(b), &[], c, Nullability::NotNull)),
            );
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Final,
            };
            let miss = receiver_miss::<InferenceWalk>(ctx, expr, "f", a, ReceiverAccess::Call);
            assert_eq!(miss.diagnostic(), DiagnosticKind::KInapplicableCandidate);
            assert_eq!(miss.recovered_result(ctx, &request), None);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}
