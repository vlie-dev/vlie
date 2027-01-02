// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Selected function value and lambda return constraints at result boundaries.

use vlie_diagnostics::DiagnosticKind;
use vlie_inference_call_completion::call_result_completion::{
    local_extension, record_lambda_return_postponed_bindings, type_value_call,
};
use vlie_inference_constraints::{Bound, BoundKind, BoundSource};
use vlie_inference_context::{InferenceContext, context::DeferredAssignabilityKind};
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_lookup::call_site::function_invoke_candidate;
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind};

use crate::setup::{binding, call, class, function, kotlin, seed};

fn postponed<'db>(ctx: &InferenceContext<'db>, id: InferVarId, n: Nullability) -> Type<'db> {
    Type::new(
        ctx.db,
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        n,
    )
}

#[test]
fn local_extension_default_parameter_retains_full_declared_signature_for_lowering() {
    kotlin(
        "class A; class B; class C; fun test(a: A) { \
         fun A.pick(b: B = B()): C { return C() }; a.pick() }",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let local = binding(ctx, "pick");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            let signature = function(ctx, Some(a), &[b], c, Nullability::NotNull);
            ctx.binding_types
                .insert(local, InferTy::Resolved(signature));
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Declared,
            };
            let candidate = local_extension::<InferenceWalk>(ctx, local, &call, Some(a))
                .expect("local extension with default argument");
            assert!(candidate.params.is_empty());
            assert_eq!(candidate.extended, Some(a));
            assert_eq!(candidate.called_on, Some(a));
            assert_eq!(
                candidate
                    .kotlin_mapping
                    .as_ref()
                    .expect("default mapping")
                    .omitted_defaults,
                1
            );
            let result = type_value_call::<InferenceWalk>(ctx, &call, &candidate);
            assert_eq!(result, InferTy::Resolved(c));
            assert!(!ctx.intrinsic_signatures.contains_key(&expr));
            assert!(!ctx.call_arg_targets.contains_key(&expr));

            ctx.record_lowering_facts = true;
            let result = type_value_call::<InferenceWalk>(ctx, &call, &candidate);
            assert_eq!(result, InferTy::Resolved(c));
            let signature = ctx.intrinsic_signatures[&expr];
            assert!(matches!(signature.kind(ctx.db),
                TypeKind::Function { receiver: Some(actual), params, ret, .. }
                    if *actual == a && params.as_ref() == [b] && *ret == c));
            assert!(ctx.call_arg_targets[&expr].is_empty());
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn selected_suspending_function_value_retains_suspend_and_flattens_receiver() {
    kotlin(
        "class A; class B; class C; fun test(a: A, b: B, f: suspend A.(B) -> C) = a.f(b)",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            let value = Type::new(
                ctx.db,
                TypeKind::Function {
                    receiver: Some(a),
                    params: Box::new([b]),
                    ret: c,
                    suspend: true,
                },
                Nullability::NotNull,
            );
            let mut selected = function_invoke_candidate(ctx, value, vec![b], c);
            selected.called_on = Some(value);
            selected.extended = Some(a);
            seed(ctx, args[0], b);
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &[InferTy::Resolved(b)],
                type_args: &[],
                pass: Pass::Declared,
            };
            ctx.record_lowering_facts = true;
            let result = type_value_call::<InferenceWalk>(ctx, &call, &selected);
            assert_eq!(result, InferTy::Resolved(c));
            assert_eq!(ctx.call_arg_targets[&expr], vec![(args[0], b)]);
            let signature = ctx.intrinsic_signatures[&expr];
            assert!(matches!(signature.kind(ctx.db), TypeKind::Function {
                receiver: None, params, ret, suspend: true,
            } if params.as_ref() == [a, b] && *ret == c));
            assert!(!ctx.kotlin_invocations.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn function_value_argument_with_open_type_records_reverse_bound_and_deferred_check() {
    kotlin(
        "class A; class B; fun test(f: (A) -> B) = outer { f(value()) }",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let (outer, _) = call(ctx, "outer");
            let id = ctx.pcla.variable(outer, 0);
            let variable = postponed(ctx, id, Nullability::NotNull);
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let callable = function(ctx, None, &[a], b, Nullability::NotNull);
            let selected = function_invoke_candidate(ctx, callable, vec![a], b);
            seed(ctx, args[0], variable);
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &[InferTy::Resolved(variable)],
                type_args: &[],
                pass: Pass::Declared,
            };
            ctx.record_lowering_facts = true;
            let result = type_value_call::<InferenceWalk>(ctx, &call, &selected);
            assert_eq!(result, InferTy::Resolved(b));
            let bounds: Vec<_> = ctx.pcla.bounds(id).collect();
            assert!(
                bounds
                    .iter()
                    .any(|bound| bound.kind == BoundKind::Upper && bound.ty == a)
            );
            let checks = &ctx.postponed_assignability[&id];
            assert_eq!(checks.len(), 1);
            assert_eq!(checks[0].actual, variable);
            assert_eq!(checks[0].expected, a);
            assert_eq!(checks[0].expr, args[0]);
            assert!(matches!(
                checks[0].kind, DeferredAssignabilityKind::Argument(call) if call == expr
            ));
            assert_eq!(ctx.call_arg_targets[&expr], vec![(args[0], a)]);
            assert_eq!(ctx.expr_ty(args[0]), InferTy::Resolved(variable));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn function_value_recovery_rejects_bounds_that_conflict_with_previous_builder_use() {
    kotlin(
        "class A; class B; fun test(f: (B) -> B) = outer { f(value()) }",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let (outer, _) = call(ctx, "outer");
            let id = ctx.pcla.variable(outer, 0);
            let variable = postponed(ctx, id, Nullability::NotNull);
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            assert!(
                ctx.pcla
                    .record(ctx.db, id, Bound::lower(a, BoundSource::Receiver), args[0])
            );
            seed(ctx, args[0], variable);
            let callable = function(ctx, None, &[b], b, Nullability::NotNull);
            let selected = function_invoke_candidate(ctx, callable, vec![b], b);
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &[InferTy::Resolved(variable)],
                type_args: &[],
                pass: Pass::Final,
            };
            for _ in 0..2 {
                let result = type_value_call::<InferenceWalk>(ctx, &call, &selected);
                assert_eq!(result, InferTy::Resolved(b));
                let bounds: Vec<_> = ctx.pcla.bounds(id).collect();
                assert!(
                    bounds
                        .iter()
                        .any(|bound| bound.kind == BoundKind::Lower && bound.ty == a)
                );
                assert!(
                    !bounds
                        .iter()
                        .any(|bound| bound.kind == BoundKind::Upper && bound.ty == b)
                );
                assert!(
                    ctx.postponed_assignability
                        .get(&id)
                        .is_none_or(Vec::is_empty)
                );
                assert_eq!(ctx.in_progress.diagnostics.len(), 1);
                assert_eq!(
                    ctx.in_progress.diagnostics[0].kind,
                    DiagnosticKind::KInapplicableCandidate
                );
                assert_eq!(
                    ctx.in_progress.diagnostics[0].range,
                    ctx.expr_diagnostic_range(expr)
                );
                assert!(ctx.in_progress.reported_calls.contains(&expr));
            }
        },
    );
}

#[test]
fn function_value_formal_with_postponed_parameter_gathers_lower_bound_from_actual() {
    kotlin("class A; class B; fun test(a: A) = outer { f(a) }", |ctx| {
        let (expr, args) = call(ctx, "f");
        let (outer, _) = call(ctx, "outer");
        let id = ctx.pcla.variable(outer, 0);
        let variable = postponed(ctx, id, Nullability::NotNull);
        let a = class(ctx, "A");
        let b = class(ctx, "B");
        let callable = function(ctx, None, &[variable], b, Nullability::NotNull);
        let selected = function_invoke_candidate(ctx, callable, vec![variable], b);
        seed(ctx, args[0], a);
        let call = ReceiverCall {
            expr_id: expr,
            method_name: "f",
            args: &args,
            arg_tys: &[InferTy::Resolved(a)],
            type_args: &[],
            pass: Pass::Declared,
        };
        let result = type_value_call::<InferenceWalk>(ctx, &call, &selected);
        assert_eq!(result, InferTy::Resolved(b));
        let bounds: Vec<_> = ctx.pcla.bounds(id).collect();
        assert!(
            bounds
                .iter()
                .any(|bound| bound.kind == BoundKind::Lower && bound.ty == a)
        );
        assert!(
            ctx.postponed_assignability
                .get(&id)
                .is_none_or(Vec::is_empty),
            "a concrete argument needs no reverse assignability replay"
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
        assert!(
            !ctx.intrinsic_signatures.contains_key(&expr),
            "bound recording is active without lowering"
        );
    });
}

#[test]
fn lambda_return_bound_removes_nullable_occurrence_nullability() {
    kotlin("class A; fun test(a: A?) = build { a }", |ctx| {
        let (expr, args) = call(ctx, "build");
        let lambda = args[0];
        let id = ctx.pcla.variable(expr, 0);
        let expected = postponed(ctx, id, Nullability::Nullable);
        let a = class(ctx, "A");
        let actual = a.or_null(ctx.db);
        record_lambda_return_postponed_bindings::<InferenceWalk>(ctx, lambda, expected, actual);
        let bounds: Vec<_> = ctx.pcla.bounds(id).collect();
        assert_eq!(bounds.len(), 1);
        assert_eq!(bounds[0].kind, BoundKind::Lower);
        assert_eq!(bounds[0].ty, a);
        assert!(ctx.in_progress.diagnostics.is_empty());
        assert!(ctx.postponed_assignability.is_empty());
    });
}

#[test]
fn lambda_return_bindings_follow_container_declaration_variance() {
    kotlin(
        "class A; class Inv<T>; class Out<out T>; class In<in T>; \
         fun test() = build { missing() }",
        |ctx| {
            let (expr, args) = call(ctx, "build");
            let lambda = args[0];
            let a = class(ctx, "A");
            for (index, name, expected_kind) in [
                (0, "Inv", BoundKind::Equal),
                (1, "Out", BoundKind::Lower),
                (2, "In", BoundKind::Upper),
            ] {
                let id = ctx.pcla.variable(expr, index);
                let variable = postponed(ctx, id, Nullability::NotNull);
                let container = class(ctx, name);
                let TypeKind::Applied { base, .. } = *container.kind(ctx.db) else {
                    panic!("container");
                };
                let wrap = |arg| {
                    Type::new(
                        ctx.db,
                        TypeKind::Applied {
                            base,
                            args: Box::new([TypeArg::Invariant(arg)]),
                            outer: None,
                        },
                        Nullability::NotNull,
                    )
                };
                let expected = wrap(variable);
                let actual = wrap(a);
                record_lambda_return_postponed_bindings::<InferenceWalk>(
                    ctx, lambda, expected, actual,
                );
                let bounds: Vec<_> = ctx.pcla.bounds(id).collect();
                assert_eq!(bounds.len(), 1, "{name}");
                assert_eq!(bounds[0].kind, expected_kind, "{name}");
                assert_eq!(bounds[0].ty, a, "{name}");
            }
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn lambda_return_bindings_ignore_unresolved_result_without_erasing_previous_bound() {
    kotlin("class A; fun test(a: A) = build { a }", |ctx| {
        let (expr, args) = call(ctx, "build");
        let lambda = args[0];
        let id = ctx.pcla.variable(expr, 0);
        let variable = postponed(ctx, id, Nullability::NotNull);
        let a = class(ctx, "A");
        record_lambda_return_postponed_bindings::<InferenceWalk>(ctx, lambda, variable, a);
        let error = Type::new_error(ctx.db);
        record_lambda_return_postponed_bindings::<InferenceWalk>(ctx, lambda, variable, error);
        let bounds: Vec<_> = ctx.pcla.bounds(id).collect();
        assert_eq!(bounds.len(), 1);
        assert_eq!(bounds[0].kind, BoundKind::Lower);
        assert_eq!(bounds[0].ty, a);
        assert!(ctx.in_progress.diagnostics.is_empty());
    });
}
