// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Invocation of nominal and structural function values across applicability
//! and recovery, preserving call and lowering facts.

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_call_completion::{call_result_completion, function_value_dispatch};
use vlie_inference_context::{
    context::{LambdaReceiver, UnstableSmartcast},
    pcla::bind_receiver,
};
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use crate::setup::{call, class, function, kotlin, seed};

#[test]
fn review_value_member_invoke_precedes_extension_but_falls_back_if_arguments_do_not_match() {
    kotlin(
        "class A; class B; class Near; class Far; class F { operator fun invoke(a: A): Near = Near() }; \
         operator fun F.invoke(b: B): Far = Far(); fun test(f: F, a: A) = f(a)",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let near = class(ctx, "Near");
            let far = class(ctx, "Far");
            let f = class(ctx, "F");
            let TypeKind::Applied { base, .. } = f.kind(ctx.db) else {
                panic!("F class");
            };
            for (actual, own, result) in [(a, true, near), (b, false, far)] {
                seed(ctx, args[0], actual);
                ctx.invoked_operators.remove(&expr);
                ctx.in_progress.call_resolutions.insert(expr, None);
                let actual_tys = [InferTy::Resolved(actual)];
                let request = ReceiverCall {
                    expr_id: expr,
                    method_name: "f",
                    args: &args,
                    arg_tys: &actual_tys,
                    type_args: &[],
                    pass: Pass::Declared,
                };
                assert_eq!(
                    function_value_dispatch::invokes_itself::<InferenceWalk>(ctx, &request, f),
                    own,
                    "{actual:?}",
                );
                assert_eq!(
                    function_value_dispatch::invoked_by_extension::<InferenceWalk>(
                        ctx, &request, f
                    ),
                    !own,
                    "{actual:?}",
                );
                assert!(function_value_dispatch::invoke_applicable::<InferenceWalk>(
                    ctx, &request, f
                ));
                assert_eq!(
                    function_value_dispatch::value_call::<InferenceWalk>(ctx, &request, f),
                    Some(InferTy::Resolved(result)),
                    "{actual:?}",
                );
                assert!(
                    ctx.in_progress
                        .call_resolutions
                        .get(expr)
                        .is_some_and(Option::is_none)
                );
                let (owner, _) = ctx.invoked_operators[&expr];
                assert_eq!(owner == *base, own, "{actual:?}");
                assert!(ctx.in_progress.diagnostics.is_empty(), "{actual:?}");
            }
        },
    );
}

#[test]
fn review_value_nominal_invoke_without_operator_modifier_retains_typed_recovery() {
    kotlin(
        "class A; class B; class F { fun invoke(a: A): B = B() }; \
         fun test(f: F, a: A) = f(a)",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let f = class(ctx, "F");
            seed(ctx, args[0], a);
            ctx.in_progress.call_resolutions.insert(expr, None);
            let arg_tys = [InferTy::Resolved(a)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Final,
            };
            assert_eq!(
                function_value_dispatch::value_call::<InferenceWalk>(ctx, &request, f),
                Some(InferTy::Resolved(b)),
            );
            let TypeKind::Applied { base, .. } = f.kind(ctx.db) else {
                panic!("F class");
            };
            assert!(matches!(ctx.invoked_operators.get(&expr), Some((owner, _)) if owner == base));
            assert!(
                ctx.in_progress
                    .call_resolutions
                    .get(expr)
                    .is_some_and(Option::is_none)
            );
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            let diagnostic = &ctx.in_progress.diagnostics[0];
            assert_eq!(diagnostic.kind, DiagnosticKind::KOperatorModifierRequired);
            assert_eq!(diagnostic.range, ctx.expr_diagnostic_range(expr));
        },
    );
}

#[test]
fn review_value_generic_nominal_invoke_publishes_explicit_type_argument_and_operator_fact() {
    kotlin(
        "class A; class F { operator fun <T> invoke(t: T): T = t }; \
         fun test(f: F, a: A) = f<A>(a)",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let f = class(ctx, "F");
            let Expr::Call { type_args, .. } = &ctx.bwsm.body.exprs[expr] else {
                panic!("generic invoke call");
            };
            let type_args = type_args.clone();
            assert_eq!(type_args.len(), 1);
            seed(ctx, args[0], a);
            ctx.record_lowering_facts = true;
            let arg_tys = [InferTy::Resolved(a)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &type_args,
                pass: Pass::Declared,
            };
            assert!(function_value_dispatch::invokes_itself::<InferenceWalk>(
                ctx, &request, f
            ));
            assert_eq!(
                function_value_dispatch::value_call::<InferenceWalk>(ctx, &request, f),
                Some(InferTy::Resolved(a)),
            );
            let TypeKind::Applied { base, .. } = f.kind(ctx.db) else {
                panic!("F class");
            };
            assert!(matches!(ctx.invoked_operators.get(&expr), Some((owner, _)) if owner == base));
            assert!(matches!(ctx.in_progress.method_type_args.get(&expr),
                Some((_, types)) if types == &[a]));
            assert_eq!(ctx.call_arg_targets[&expr], vec![(args[0], a)]);
            assert!(ctx.in_progress.call_resolutions.get(expr).is_none());
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_value_generic_nominal_invoke_infers_its_own_type_parameter_from_arguments() {
    kotlin(
        "class A; class B; class F { operator fun <T> invoke(t: T): T = t }; \
         fun test(f: F, a: A) = f(a)",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let f = class(ctx, "F");
            ctx.record_lowering_facts = true;
            for actual in [a, b] {
                seed(ctx, args[0], actual);
                ctx.in_progress.method_type_args.remove(&expr);
                let arg_tys = [InferTy::Resolved(actual)];
                let request = ReceiverCall {
                    expr_id: expr,
                    method_name: "f",
                    args: &args,
                    arg_tys: &arg_tys,
                    type_args: &[],
                    pass: Pass::Declared,
                };
                let result = function_value_dispatch::value_call::<InferenceWalk>(ctx, &request, f);
                assert_eq!(result, Some(InferTy::Resolved(actual)), "{actual:?}");
                assert!(
                    matches!(ctx.in_progress.method_type_args.get(&expr),
                    Some((_, types)) if types == &[actual]),
                    "{actual:?}"
                );
                assert_eq!(ctx.call_arg_targets[&expr], vec![(args[0], actual)]);
                assert!(ctx.invoked_operators.contains_key(&expr));
                assert!(ctx.in_progress.diagnostics.is_empty(), "{actual:?}");
            }
        },
    );
}

#[test]
fn review_value_explicit_witness_rejects_an_argument_outside_its_instantiation() {
    kotlin(
        "open class A; class B : A(); class Other; class F { operator fun <T : A> invoke(t: T): T = t }; \
         fun test(f: F, b: B) = f<B>(b)",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let b = class(ctx, "B");
            let other = class(ctx, "Other");
            let f = class(ctx, "F");
            let Expr::Call { type_args, .. } = &ctx.bwsm.body.exprs[expr] else {
                panic!("generic invoke call");
            };
            let type_args = type_args.clone();
            seed(ctx, args[0], other);
            let wrong_tys = [InferTy::Resolved(other)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &wrong_tys,
                type_args: &type_args,
                pass: Pass::Declared,
            };
            assert!(!function_value_dispatch::invokes_itself::<InferenceWalk>(
                ctx, &request, f
            ));
            assert!(!function_value_dispatch::invoke_applicable::<InferenceWalk>(ctx, &request, f));
            assert_eq!(
                function_value_dispatch::value_call::<InferenceWalk>(ctx, &request, f),
                None
            );
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert!(!ctx.invoked_operators.contains_key(&expr));
            seed(ctx, args[0], b);
            let correct_tys = [InferTy::Resolved(b)];
            let request = ReceiverCall {
                arg_tys: &correct_tys,
                ..request
            };
            assert!(function_value_dispatch::invokes_itself::<InferenceWalk>(
                ctx, &request, f
            ));
            assert_eq!(
                function_value_dispatch::value_call::<InferenceWalk>(ctx, &request, f),
                Some(InferTy::Resolved(b)),
            );
            assert!(matches!(ctx.in_progress.method_type_args.get(&expr),
                Some((_, types)) if types == &[b]));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_value_nominal_class_without_invoke_is_not_an_applicable_candidate() {
    kotlin("class A; class F; fun test(f: F, a: A) = f(a)", |ctx| {
        let (expr, args) = call(ctx, "f");
        let a = class(ctx, "A");
        let f = class(ctx, "F");
        seed(ctx, args[0], a);
        let arg_tys = [InferTy::Resolved(a)];
        let request = ReceiverCall {
            expr_id: expr,
            method_name: "f",
            args: &args,
            arg_tys: &arg_tys,
            type_args: &[],
            pass: Pass::Final,
        };
        assert!(!function_value_dispatch::invokes_itself::<InferenceWalk>(
            ctx, &request, f
        ));
        assert!(!function_value_dispatch::invoked_by_extension::<
            InferenceWalk,
        >(ctx, &request, f));
        assert!(!function_value_dispatch::invoke_applicable::<InferenceWalk>(ctx, &request, f));
        assert_eq!(
            function_value_dispatch::value_call::<InferenceWalk>(ctx, &request, f),
            None
        );
        assert!(!function_value_dispatch::diagnose_function_value_arity::<
            InferenceWalk,
        >(ctx, &request, f,));
        assert!(!ctx.invoked_operators.contains_key(&expr));
        assert!(ctx.in_progress.diagnostics.is_empty());
        call_result_completion::report_refused_value::<InferenceWalk>(
            ctx,
            &request,
            &InferTy::Resolved(f),
        );
        assert_eq!(ctx.in_progress.diagnostics.len(), 1);
        assert_eq!(
            ctx.in_progress.diagnostics[0].kind,
            DiagnosticKind::KFunctionExpected
        );
    });
}

#[test]
fn review_value_function_receiver_argument_mapping_needs_written_or_implicit_receiver() {
    kotlin(
        "class A; class B; class C; fun test(b: B) = outer { f(b) }",
        |ctx| {
            let (_, outer_args) = call(ctx, "outer");
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            let value = function(ctx, Some(a), &[b], c, Nullability::NotNull);
            seed(ctx, args[0], b);
            ctx.record_lowering_facts = true;
            let arg_tys = [InferTy::Resolved(b)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            assert!(!function_value_dispatch::invokes_itself::<InferenceWalk>(
                ctx, &request, value
            ));
            assert_eq!(
                function_value_dispatch::value_call::<InferenceWalk>(ctx, &request, value),
                None
            );
            assert!(!ctx.call_arg_targets.contains_key(&expr));
            let scope = ctx
                .bwsm
                .scopes
                .lambda_scopes(ctx.bwsm.scopes.scope_of(expr))
                .next()
                .expect("lambda scope");
            bind_receiver(
                ctx,
                scope,
                LambdaReceiver {
                    lambda: outer_args[0],
                    ty: b,
                },
            );
            assert!(!function_value_dispatch::invokes_itself::<InferenceWalk>(
                ctx, &request, value
            ));
            assert_eq!(
                function_value_dispatch::value_call::<InferenceWalk>(ctx, &request, value),
                None
            );
            bind_receiver(
                ctx,
                scope,
                LambdaReceiver {
                    lambda: outer_args[0],
                    ty: a,
                },
            );
            assert!(function_value_dispatch::invokes_itself::<InferenceWalk>(
                ctx, &request, value
            ));
            assert_eq!(
                function_value_dispatch::value_call::<InferenceWalk>(ctx, &request, value),
                Some(InferTy::Resolved(c)),
            );
            assert_eq!(ctx.call_arg_targets[&expr], vec![(args[0], b)]);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_value_settlement_distinguishes_written_receiver_from_remaining_parameters() {
    kotlin(
        "open class A; class B : A(); open class P; class Q : P(); \
         fun test(b: B, q: Q) = f(b, q)",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let p = class(ctx, "P");
            let q = class(ctx, "Q");
            ctx.record_lowering_facts = true;
            seed(ctx, args[0], b);
            seed(ctx, args[1], q);
            for (expr, declared) in args.iter().zip([a, p]) {
                let report = vlie_diagnostics::Diagnostic::new(
                    DiagnosticKind::KUnsafeCall,
                    ctx.expr_range(*expr),
                );
                ctx.in_progress
                    .unstable_smartcasts
                    .insert(*expr, UnstableSmartcast { declared, report });
            }
            // The receiver's declared type suffices, but the parameter needs
            // the narrowed type. They must be settled independently.
            function_value_dispatch::settle_function_value_args::<InferenceWalk>(
                ctx,
                expr,
                &args,
                Some(a),
                &[q],
            );
            assert_eq!(ctx.expr_ty(args[0]), InferTy::Resolved(a));
            assert_eq!(ctx.expr_ty(args[1]), InferTy::Resolved(q));
            assert!(!ctx.in_progress.unstable_smartcasts.contains_key(&args[0]));
            assert!(ctx.in_progress.unstable_smartcasts.contains_key(&args[1]));
            assert_eq!(
                ctx.call_arg_targets[&expr],
                vec![(args[0], a), (args[1], q)]
            );
            // A re-attribution under the widened target can now settle the
            // parameter as well. The recording must replace the prior target.
            function_value_dispatch::settle_function_value_args::<InferenceWalk>(
                ctx,
                expr,
                &args,
                Some(a),
                &[p],
            );
            assert_eq!(ctx.expr_ty(args[1]), InferTy::Resolved(p));
            assert!(!ctx.in_progress.unstable_smartcasts.contains_key(&args[1]));
            assert_eq!(
                ctx.call_arg_targets[&expr],
                vec![(args[0], a), (args[1], p)]
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_value_intersection_with_receiver_function_preserves_invocation_signature() {
    kotlin(
        "interface Marker; class A; class B; class C; fun test(a: A, b: B) = a.f(b)",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            let marker = class(ctx, "Marker");
            let extension = function(ctx, Some(a), &[b], c, Nullability::NotNull);
            let value = Type::new(
                ctx.db,
                TypeKind::Intersection(Box::new([marker, extension])),
                Nullability::NotNull,
            );
            seed(ctx, args[0], b);
            ctx.record_lowering_facts = true;
            let arg_tys = [InferTy::Resolved(b)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            assert_eq!(
            function_value_dispatch::extension_value_call::<InferenceWalk>(
                ctx, &request, Some(&InferTy::Resolved(value)), a,
                vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback::Refused,
            ),
            Some(InferTy::Resolved(c)),
        );
            assert_eq!(ctx.call_arg_targets[&expr], vec![(args[0], b)]);
            assert!(matches!(ctx.intrinsic_signatures[&expr].kind(ctx.db),
            TypeKind::Function { receiver: None, params, ret, .. }
            if params.as_ref() == [a, b] && *ret == c));
            let nullable = value.or_null(ctx.db);
            assert!(function_value_dispatch::extension_value_call::<InferenceWalk>(
            ctx, &request, Some(&InferTy::Resolved(nullable)), a,
            vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback::Refused,
        ).is_none());
            assert_eq!(
            function_value_dispatch::extension_value_call::<InferenceWalk>(
                ctx, &request, Some(&InferTy::Resolved(nullable)), a,
                vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback::Allowed,
            ),
            Some(InferTy::Resolved(c)),
        );
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KUnsafeImplicitInvokeCall
            );
        },
    );
}

#[test]
fn review_value_unknown_callee_does_not_create_operator_resolution_or_diagnostic() {
    kotlin("class A; fun test(a: A) = f(a)", |ctx| {
        let (expr, args) = call(ctx, "f");
        let a = class(ctx, "A");
        let error = Type::new_error(ctx.db);
        seed(ctx, args[0], a);
        let arg_tys = [InferTy::Resolved(a)];
        let request = ReceiverCall {
            expr_id: expr,
            method_name: "f",
            args: &args,
            arg_tys: &arg_tys,
            type_args: &[],
            pass: Pass::Final,
        };
        assert!(!function_value_dispatch::invokes_itself::<InferenceWalk>(
            ctx, &request, error
        ));
        assert_eq!(
            function_value_dispatch::value_call::<InferenceWalk>(ctx, &request, error),
            None
        );
        call_result_completion::report_refused_value::<InferenceWalk>(
            ctx,
            &request,
            &InferTy::Resolved(error),
        );
        assert!(!ctx.invoked_operators.contains_key(&expr));
        assert!(!ctx.intrinsic_signatures.contains_key(&expr));
        assert!(ctx.in_progress.call_resolutions.get(expr).is_none());
        assert!(ctx.in_progress.diagnostics.is_empty());
    });
}
