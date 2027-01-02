// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Implicit and declared parameter dispatch, including captured receiver values.

use vlie_hir_queries::{CapturedIt, ImplicitParam, ParameterlessLambda};
use vlie_inference_call_completion::implicit_parameter_candidates::{self, CallCandidate};
use vlie_inference_call_completion::{extension_applicability, function_value_dispatch};
use vlie_inference_context::state::ImplicitIt;
use vlie_inference_flow_facts::{NarrowTarget, Narrowing};
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback;
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability};

use crate::setup::{binding, call, class, function, kotlin, seed};

#[test]
fn review_implicit_dotted_local_value_records_binding_identity_on_successful_invocation() {
    kotlin(
        "class A; class B; class C; fun test(f: A.(B) -> C, a: A, b: B) = \
         outer { val it = f; a.it(b) }",
        |ctx| {
            let (_, outer_args) = call(ctx, "outer");
            let (expr, args) = call(ctx, "it");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            let declaration = binding(ctx, "it");
            let value = function(ctx, Some(a), &[b], c, Nullability::NotNull);
            ctx.binding_types
                .insert(declaration, InferTy::Resolved(value));
            ctx.implicit_its.insert(
                outer_args[0],
                Some(ImplicitIt {
                    lambda: ParameterlessLambda::Own(outer_args[0]),
                    ty: None,
                }),
            );
            seed(ctx, args[0], b);
            let supplied = [InferTy::Resolved(b)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "it",
                args: &args,
                arg_tys: &supplied,
                type_args: &[],
                pass: Pass::Declared,
            };
            let candidates = implicit_parameter_candidates::candidates_at(
                ctx,
                ctx.bwsm.scopes.scope_of(expr),
                ParameterlessLambda::Own(outer_args[0]),
            );
            assert!(matches!(candidates.first(),
                Some(CallCandidate::Declared(ResolvedName::Local(id))) if *id == declaration));
            let candidate = &candidates[0];
            assert_eq!(
                candidate.value::<InferenceWalk>(ctx, expr),
                Some(InferTy::Resolved(value))
            );
            assert!(candidate.is_recovery_candidate::<InferenceWalk>(ctx, expr));
            assert!(candidate.applies::<InferenceWalk>(ctx, &request, a));
            ctx.record_lowering_facts = true;
            assert_eq!(
                candidate.invoke::<InferenceWalk>(ctx, &request, a, ArityFallback::Refused),
                Some(InferTy::Resolved(c)),
            );
            assert_eq!(ctx.value_callees.get(&expr), Some(&(ctx.func, declaration)));
            assert_eq!(ctx.call_arg_targets[&expr], vec![(args[0], b)]);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_implicit_dotted_local_declared_function_is_dispatched_through_extension_selection() {
    kotlin(
        "class A; class B; class C; fun test(a: A, b: B) = outer { \
         fun A.it(b: B): C { return C() }\n a.it(b) }",
        |ctx| {
            let (_, outer_args) = call(ctx, "outer");
            let (expr, args) = call(ctx, "it");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            let declaration = binding(ctx, "it");
            let value = function(ctx, Some(a), &[b], c, Nullability::NotNull);
            ctx.binding_types
                .insert(declaration, InferTy::Resolved(value));
            ctx.implicit_its.insert(
                outer_args[0],
                Some(ImplicitIt {
                    lambda: ParameterlessLambda::Own(outer_args[0]),
                    ty: None,
                }),
            );
            seed(ctx, args[0], b);
            let supplied = [InferTy::Resolved(b)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "it",
                args: &args,
                arg_tys: &supplied,
                type_args: &[],
                pass: Pass::Declared,
            };
            let candidates = implicit_parameter_candidates::candidates_at(
                ctx,
                ctx.bwsm.scopes.scope_of(expr),
                ParameterlessLambda::Own(outer_args[0]),
            );
            assert!(matches!(candidates.first(),
                Some(CallCandidate::Declared(ResolvedName::Local(id))) if *id == declaration));
            let candidate = &candidates[0];
            assert!(candidate.applies::<InferenceWalk>(ctx, &request, a));
            // No intrinsic invocation of a declaration; ordinary extension
            // selection owns the function's parameter mapping and result.
            assert_eq!(
                candidate.invoke::<InferenceWalk>(ctx, &request, a, ArityFallback::Refused,),
                None
            );
            assert!(!ctx.value_callees.contains_key(&expr));
            let (name, ty) = extension_applicability::type_extension_call::<InferenceWalk>(
                ctx, &request, a, true,
            )
            .expect("declared extension");
            assert_eq!(name, ResolvedName::Local(declaration));
            assert_eq!(ty, InferTy::Resolved(c));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_implicit_snapshot_nullability_marks_successful_smartcast_of_bare_callable() {
    kotlin(
        "class A; class B; fun test(a: A) = outer { it(a) }",
        |ctx| {
            let (_, outer_args) = call(ctx, "outer");
            let (expr, args) = call(ctx, "it");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let nonnull = function(ctx, None, &[a], b, Nullability::NotNull);
            let nullable = nonnull.or_null(ctx.db);
            let lambda = ParameterlessLambda::Own(outer_args[0]);
            let implicit = ImplicitIt {
                lambda,
                ty: Some(nullable),
            };
            let target = NarrowTarget::ImplicitIt(lambda);
            seed(ctx, args[0], a);
            ctx.record_lowering_facts = true;
            ctx.refinements.narrow_target(&target, Narrowing::NotNull);
            let snapshot = ctx.refinements.freeze_point();
            ctx.callee_facts.insert(expr, snapshot);
            let arg_tys = [InferTy::Resolved(a)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "it",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            let candidate = CallCandidate::Implicit(implicit);
            assert_eq!(
                candidate.value::<InferenceWalk>(ctx, expr),
                Some(InferTy::Resolved(nonnull)),
            );
            assert_eq!(
                function_value_dispatch::implicit_it_call::<InferenceWalk>(
                    ctx,
                    &request,
                    implicit,
                    None,
                    ArityFallback::Refused,
                ),
                Some(InferTy::Resolved(b)),
            );
            assert!(ctx.smart_casts.contains(&expr));
            assert_eq!(ctx.smart_cast_declared_types[&expr], (nullable, nonnull));
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert_eq!(ctx.call_arg_targets[&expr], vec![(args[0], a)]);
        },
    );
}

#[test]
fn review_implicit_snapshot_nullability_allows_dotted_callable_after_narrowing() {
    kotlin(
        "class A; class B; class C; fun test(a: A, b: B) = outer { a.it(b) }",
        |ctx| {
            let (_, outer_args) = call(ctx, "outer");
            let (expr, args) = call(ctx, "it");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            let nonnull = function(ctx, Some(a), &[b], c, Nullability::NotNull);
            let nullable = nonnull.or_null(ctx.db);
            let lambda = ParameterlessLambda::Own(outer_args[0]);
            let implicit = ImplicitIt {
                lambda,
                ty: Some(nullable),
            };
            let candidate = CallCandidate::Implicit(implicit);
            seed(ctx, args[0], b);
            ctx.record_lowering_facts = true;
            let arg_tys = [InferTy::Resolved(b)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "it",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            assert!(!candidate.applies::<InferenceWalk>(ctx, &request, a));
            assert_eq!(
                candidate.invoke::<InferenceWalk>(ctx, &request, a, ArityFallback::Refused,),
                None
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
            ctx.refinements
                .narrow_target(&NarrowTarget::ImplicitIt(lambda), Narrowing::NotNull);
            let snapshot = ctx.refinements.freeze_point();
            ctx.callee_facts.insert(expr, snapshot);
            assert!(candidate.applies::<InferenceWalk>(ctx, &request, a));
            assert_eq!(
                candidate.invoke::<InferenceWalk>(ctx, &request, a, ArityFallback::Refused,),
                Some(InferTy::Resolved(c))
            );
            assert!(ctx.smart_casts.contains(&expr));
            assert_eq!(ctx.smart_cast_declared_types[&expr], (nullable, nonnull));
            assert_eq!(ctx.call_arg_targets[&expr], vec![(args[0], b)]);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_implicit_hidden_captured_parameter_does_not_read_named_enclosing_smartcast() {
    kotlin(
        "class A; class B; class C; fun test(a: A, b: B) = a.it(b)",
        |ctx| {
            let (expr, args) = call(ctx, "it");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            let nonnull = function(ctx, Some(a), &[b], c, Nullability::NotNull);
            let nullable = nonnull.or_null(ctx.db);
            ctx.enclosing_it = ImplicitParam::Typed(nullable);
            ctx.enclosing_it_calls = Box::new([
                CapturedIt::Parameter {
                    param: ImplicitParam::Typed(nullable),
                    read: true,
                },
                CapturedIt::Parameter {
                    param: ImplicitParam::Typed(nullable),
                    read: false,
                },
            ]);
            ctx.refinements.narrow_target(
                &NarrowTarget::ImplicitIt(ParameterlessLambda::Enclosing),
                Narrowing::NotNull,
            );
            let snapshot = ctx.refinements.freeze_point();
            ctx.callee_facts.insert(expr, snapshot);
            seed(ctx, args[0], b);
            let arg_tys = [InferTy::Resolved(b)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "it",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            let candidates = implicit_parameter_candidates::candidates_at(
                ctx,
                ctx.bwsm.scopes.scope_of(expr),
                ParameterlessLambda::Enclosing,
            );
            assert!(
                matches!(candidates.as_slice(), [CallCandidate::Implicit(it), CallCandidate::Captured(ImplicitParam::Typed(ty))]
            if it.lambda == ParameterlessLambda::Enclosing && *ty == nullable)
            );
            let current = &candidates[0];
            let hidden = &candidates[1];
            assert_eq!(
                current.value::<InferenceWalk>(ctx, expr),
                Some(InferTy::Resolved(nonnull))
            );
            assert_eq!(
                hidden.value::<InferenceWalk>(ctx, expr),
                Some(InferTy::Resolved(nullable))
            );
            assert!(current.applies::<InferenceWalk>(ctx, &request, a));
            assert!(!hidden.applies::<InferenceWalk>(ctx, &request, a));
            assert_eq!(
                hidden.invoke::<InferenceWalk>(ctx, &request, a, ArityFallback::Refused,),
                None
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_implicit_dotted_local_parameter_with_unresolved_type_has_recovery_but_no_applicability() {
    kotlin(
        "class A; class B; fun test(a: A, b: B) = outer { val it = missing(); a.it(b) }",
        |ctx| {
            let (_, outer_args) = call(ctx, "outer");
            let (expr, args) = call(ctx, "it");
            let declaration = binding(ctx, "it");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let variable = ctx.table.fresh_var();
            ctx.binding_types.insert(declaration, variable.clone());
            ctx.implicit_its.insert(
                outer_args[0],
                Some(ImplicitIt {
                    lambda: ParameterlessLambda::Own(outer_args[0]),
                    ty: None,
                }),
            );
            seed(ctx, args[0], b);
            let arg_tys = [InferTy::Resolved(b)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "it",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            let candidate = CallCandidate::Declared(ResolvedName::Local(declaration));
            assert_eq!(candidate.value::<InferenceWalk>(ctx, expr), Some(variable));
            assert!(candidate.is_recovery_candidate::<InferenceWalk>(ctx, expr));
            assert!(!candidate.applies::<InferenceWalk>(ctx, &request, a));
            assert_eq!(
                candidate.invoke::<InferenceWalk>(ctx, &request, a, ArityFallback::Refused),
                None,
            );
            assert!(!ctx.value_callees.contains_key(&expr));
            assert_eq!(
                candidate.invoke::<InferenceWalk>(ctx, &request, a, ArityFallback::Allowed),
                Some(ctx.error_ty()),
            );
            assert_eq!(ctx.value_callees.get(&expr), Some(&(ctx.func, declaration)));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_implicit_captured_unknown_and_absent_are_not_applicable_but_only_unknown_names_it() {
    kotlin("class A; fun test(a: A) = a.it()", |ctx| {
        let (expr, args) = call(ctx, "it");
        let a = class(ctx, "A");
        let scope = ctx.bwsm.scopes.scope_of(expr);
        ctx.enclosing_it_calls = Box::new([
            CapturedIt::Parameter {
                param: ImplicitParam::Absent,
                read: true,
            },
            CapturedIt::Parameter {
                param: ImplicitParam::Unknown,
                read: true,
            },
        ]);
        let candidates = implicit_parameter_candidates::candidates_at(
            ctx,
            scope,
            ParameterlessLambda::Enclosing,
        );
        assert!(
            matches!(candidates.as_slice(), [CallCandidate::Implicit(it)]
            if it.ty.is_none() && it.lambda == ParameterlessLambda::Enclosing)
        );
        let candidate = &candidates[0];
        let request = ReceiverCall {
            expr_id: expr,
            method_name: "it",
            args: &args,
            arg_tys: &[],
            type_args: &[],
            pass: Pass::Declared,
        };
        assert_eq!(candidate.value::<InferenceWalk>(ctx, expr), None);
        assert!(!candidate.applies::<InferenceWalk>(ctx, &request, a));
        assert!(candidate.is_recovery_candidate::<InferenceWalk>(ctx, expr));
        assert_eq!(
            candidate.invoke::<InferenceWalk>(ctx, &request, a, ArityFallback::Refused,),
            None
        );
        assert_eq!(
            candidate.invoke::<InferenceWalk>(ctx, &request, a, ArityFallback::Allowed,),
            Some(ctx.error_ty())
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
    });
}

#[test]
fn review_implicit_captured_receiver_function_does_not_lose_argument_type_constraint() {
    kotlin(
        "class A; class B; class C; fun test(a: A, b: B) = a.it(b)",
        |ctx| {
            let (expr, args) = call(ctx, "it");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            let shape = function(ctx, Some(a), &[b], c, Nullability::NotNull);
            let candidate = CallCandidate::Captured(ImplicitParam::Typed(shape));
            seed(ctx, args[0], a);
            let wrong_tys = [InferTy::Resolved(a)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "it",
                args: &args,
                arg_tys: &wrong_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            assert!(candidate.is_recovery_candidate::<InferenceWalk>(ctx, expr));
            assert!(!candidate.applies::<InferenceWalk>(ctx, &request, a));
            assert_eq!(
                candidate.invoke::<InferenceWalk>(ctx, &request, a, ArityFallback::Refused,),
                None
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
            seed(ctx, args[0], b);
            let right_tys = [InferTy::Resolved(b)];
            let request = ReceiverCall {
                arg_tys: &right_tys,
                ..request
            };
            assert!(candidate.applies::<InferenceWalk>(ctx, &request, a));
            assert_eq!(
                candidate.invoke::<InferenceWalk>(ctx, &request, a, ArityFallback::Refused,),
                Some(InferTy::Resolved(c))
            );
            assert!(
                !ctx.value_callees.contains_key(&expr),
                "a captured implicit parameter has no resolved binding identity"
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}
