// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Receiver applicability and projected result types.

use vlie_inference_call_completion::{
    bare_call_applicability, invocation_and_lambda_attribution, kotlin_receiver_completion,
};
use vlie_inference_context::state::CallCandidates;
use vlie_inference_flow_facts::{NarrowTarget, Narrowing};
use vlie_inference_invocation_checks::receiver_and_constructor_selection::SelectionLookup;
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback;
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::setup::{binding, call, class, function, kotlin};

#[test]
fn kotlin_star_projected_receiver_gives_nullable_unbounded_result() {
    kotlin(
        "interface Producer<out T> { fun get(): T }\n\
         interface Bounded<out T : Any> { fun get(): T }\n\
         fun test(p: Producer<*>) = p.get()",
        |ctx| {
            let (expr, args) = call(ctx, "get");
            let receiver_call = ReceiverCall {
                expr_id: expr,
                method_name: "get",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Declared,
            };
            for (name, nullability) in [
                ("Producer", Nullability::Nullable),
                ("Bounded", Nullability::NotNull),
            ] {
                let nominal = class(ctx, name);
                let TypeKind::Applied { base, .. } = *nominal.kind(ctx.db) else {
                    panic!("generic receiver");
                };
                let projection = Type::new(
                    ctx.db,
                    TypeKind::Applied {
                        base,
                        args: Box::new([TypeArg::Star]),
                        outer: None,
                    },
                    Nullability::NotNull,
                );
                let lookup = SelectionLookup::at_site(ctx, &receiver_call, projection)
                    .expect("receiver lookup");
                let Some(InferTy::Resolved(result)) =
                    kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                        ctx,
                        &lookup,
                        ArityFallback::Refused,
                    )
                else {
                    panic!("{name} getter");
                };
                assert_eq!(result.nullability(ctx.db), nullability, "{name}");
                assert!(
                    result.is_bare(ctx.db, vlie_salsa::WellKnownType::KotlinAny),
                    "{name}"
                );
            }
        },
    );
}

#[test]
fn nullable_local_callable_does_not_shadow_an_applicable_farther_function() {
    kotlin(
        r#"
            interface F<out R> { operator fun invoke(): R }
            class A
            fun f(): A = A()
            fun test(f: F<*>?) = f()
        "#,
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Final,
            };
            let a = class(ctx, "A");
            let f = binding(ctx, "f");
            let local = ResolvedName::Local(f);
            let TypeKind::Applied {
                base: nominal_owner,
                ..
            } = class(ctx, "F").kind(ctx.db)
            else {
                panic!("function class");
            };
            let nominal = Type::new(
                ctx.db,
                TypeKind::Applied {
                    base: *nominal_owner,
                    outer: None,
                    args: Box::new([TypeArg::Star]),
                },
                Nullability::Nullable,
            );
            let structural = function(ctx, None, &[], a, Nullability::Nullable);
            let reached = Reached::declared(local.clone());
            let target = NarrowTarget::Local(f);
            for (label, ty) in [("nominal", nominal), ("structural", structural)] {
                ctx.refinements.clear_target(&target);
                ctx.binding_types.insert(f, InferTy::Resolved(ty));
                assert!(
                    !bare_call_applicability::is_applicable::<InferenceWalk>(ctx, &call, &reached,),
                    "{label}"
                );
                let selected = bare_call_applicability::callees::<InferenceWalk>(ctx, &call);
                assert!(selected.applicable, "{label}");
                assert_eq!(selected.names.len(), 1, "{label}");
                let top_level = selected.names[0].name.clone();
                assert!(
                    matches!(top_level, ResolvedName::TopLevelFn { .. }),
                    "{label}"
                );
                let CallCandidates::Functions(shapes) =
                    invocation_and_lambda_attribution::call_candidates::<InferenceWalk>(
                        ctx,
                        expr,
                        None,
                        "f",
                        &args,
                        &[],
                    )
                else {
                    panic!("farther function: {label}");
                };
                assert_eq!(shapes.len(), 1, "{label}");
                assert_eq!(shapes[0].name, top_level, "{label}");
                ctx.refinements.narrow_target(&target, Narrowing::NotNull);
                assert!(
                    bare_call_applicability::is_applicable::<InferenceWalk>(ctx, &call, &reached,),
                    "{label} after null guard"
                );
                let selected = bare_call_applicability::callees::<InferenceWalk>(ctx, &call);
                assert!(selected.applicable, "{label} after null guard");
                assert_eq!(selected.names.len(), 1, "{label} after null guard");
                assert_eq!(selected.names[0].name, local, "{label} after null guard");
                let CallCandidates::Functions(shapes) =
                    invocation_and_lambda_attribution::call_candidates::<InferenceWalk>(
                        ctx,
                        expr,
                        None,
                        "f",
                        &args,
                        &[],
                    )
                else {
                    panic!("nearer value: {label}");
                };
                assert_eq!(shapes.len(), 1, "{label} after null guard");
                assert_ne!(shapes[0].name, top_level, "{label} after null guard");
            }
        },
    );
}

#[test]
fn nullable_local_callable_remains_a_recovery_candidate_without_a_farther_function() {
    kotlin("class A; fun test(f: (() -> A)?) = f()", |ctx| {
        let (expr, args) = call(ctx, "f");
        let a = class(ctx, "A");
        let f = binding(ctx, "f");
        let ty = function(ctx, None, &[], a, Nullability::Nullable);
        ctx.binding_types.insert(f, InferTy::Resolved(ty));
        let call = ReceiverCall {
            expr_id: expr,
            method_name: "f",
            args: &args,
            arg_tys: &[],
            type_args: &[],
            pass: Pass::Final,
        };
        let selected = bare_call_applicability::callees::<InferenceWalk>(ctx, &call);
        assert!(!selected.applicable);
        assert_eq!(selected.names.len(), 1);
        assert_eq!(selected.names[0].name, ResolvedName::Local(f));
        let CallCandidates::Functions(shapes) = invocation_and_lambda_attribution::call_candidates::<
            InferenceWalk,
        >(ctx, expr, None, "f", &args, &[]) else {
            panic!("recovery call candidate");
        };
        assert_eq!(shapes.len(), 1);
        assert_eq!(shapes[0].name, ResolvedName::Local(f));
    });
}

#[test]
fn scoped_nullable_receiver_invoke_remains_applicable_to_a_nullable_local() {
    kotlin(
        r#"
            class F
            class A
            fun f(): A = A()
            fun test(f: F?) {
                operator fun F?.invoke(): A = A()
                f()
            }
        "#,
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let f = binding(ctx, "f");
            let ty = class(ctx, "F").with_top_nullability(ctx.db, Nullability::Nullable);
            let invoke = binding(ctx, "invoke");
            let signature = function(ctx, Some(ty), &[], a, Nullability::NotNull);
            ctx.binding_types.insert(f, InferTy::Resolved(ty));
            ctx.binding_types
                .insert(invoke, InferTy::Resolved(signature));
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Final,
            };
            let selected = bare_call_applicability::callees::<InferenceWalk>(ctx, &call);
            assert!(selected.applicable);
            assert_eq!(selected.names.len(), 1);
            assert_eq!(selected.names[0].name, ResolvedName::Local(f));
        },
    );
}
