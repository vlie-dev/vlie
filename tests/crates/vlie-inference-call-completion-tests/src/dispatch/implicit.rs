// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn captured_implicit_parameter_recovery_depends_on_receiver_function_shape() {
    kotlin("class A; fun test(x: A) = x.it()", |ctx| {
        let (expr, args) = call(ctx, "it");
        let a = class(ctx, "A");
        let extension = function(ctx, Some(a), &[], a, Nullability::NotNull);
        let ordinary = function(ctx, None, &[a], a, Nullability::NotNull);
        let error = Type::new_error(ctx.db);
        for (param, value, recovery, applies) in [
            (
                ImplicitParam::Typed(extension),
                Some(InferTy::Resolved(extension)),
                true,
                true,
            ),
            (
                ImplicitParam::Typed(ordinary),
                Some(InferTy::Resolved(ordinary)),
                false,
                false,
            ),
            (
                ImplicitParam::Typed(a),
                Some(InferTy::Resolved(a)),
                false,
                false,
            ),
            (
                ImplicitParam::Typed(error),
                Some(InferTy::Resolved(error)),
                true,
                false,
            ),
            (ImplicitParam::Absent, None, true, false),
            (ImplicitParam::Unknown, None, true, false),
        ] {
            let candidate = CallCandidate::Captured(param);
            assert_eq!(
                candidate.value::<InferenceWalk>(ctx, expr),
                value,
                "{param:?}"
            );
            assert_eq!(
                candidate.is_recovery_candidate::<InferenceWalk>(ctx, expr),
                recovery,
                "{param:?}"
            );
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "it",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Declared,
            };
            assert_eq!(
                candidate.applies::<InferenceWalk>(ctx, &call, a),
                applies,
                "{param:?}"
            );
            let expected = if applies {
                Some(InferTy::Resolved(a))
            } else if recovery {
                Some(ctx.error_ty())
            } else {
                None
            };
            assert_eq!(
                candidate.invoke::<InferenceWalk>(ctx, &call, a, ArityFallback::Allowed),
                expected,
                "{param:?}"
            );
        }
        assert!(implicit_parameter_candidates::call_candidates(ctx, expr).is_empty());
    });
}

#[test]
fn implicit_parameter_candidates_interleave_declared_bindings_and_lambda_parameters() {
    kotlin(
        "class A; class B; fun test(it: A, x: A, callback: A.(A) -> B) = outer { inner { val it = \
            callback; x.it(x) } }",
        |ctx| {
            let (_, outer_args) = call(ctx, "outer");
            let (_, inner_args) = call(ctx, "inner");
            let (expr, args) = call(ctx, "it");
            let outer = outer_args[0];
            let inner = inner_args[0];
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let extension = function(ctx, Some(a), &[a], b, Nullability::NotNull);
            let parameter = binding(ctx, "it");
            let local = ctx
                .bwsm
                .body
                .bindings
                .iter()
                .find_map(|(id, data)| (data.name == "it" && id != parameter).then_some(id))
                .expect("local it");
            ctx.binding_types.insert(parameter, InferTy::Resolved(a));
            ctx.binding_types
                .insert(local, InferTy::Resolved(extension));
            ctx.implicit_its.insert(
                outer,
                Some(ImplicitIt {
                    lambda: ParameterlessLambda::Own(outer),
                    ty: Some(extension),
                }),
            );
            ctx.implicit_its.insert(
                inner,
                Some(ImplicitIt {
                    lambda: ParameterlessLambda::Own(inner),
                    ty: Some(a),
                }),
            );
            seed(ctx, args[0], a);
            let arg_tys = [InferTy::Resolved(a)];
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "it",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            let candidates = implicit_parameter_candidates::call_candidates(ctx, expr);
            assert!(
                matches!(candidates.as_slice(), [CallCandidate::Declared(ResolvedName::Local(local_id)), CallCandidate::Implicit(inner_it), CallCandidate::Implicit(outer_it), CallCandidate::Declared(ResolvedName::Local(parameter_id))] if *local_id == local && *parameter_id == parameter && inner_it.lambda == ParameterlessLambda::Own(inner) && outer_it.lambda == ParameterlessLambda::Own(outer))
            );
            assert_eq!(
                candidates
                    .iter()
                    .map(|candidate| candidate.applies::<InferenceWalk>(ctx, &call, a))
                    .collect::<Vec<_>>(),
                vec![true, false, true, false]
            );
            assert_eq!(
                candidates[0].invoke::<InferenceWalk>(ctx, &call, a, ArityFallback::Refused),
                Some(InferTy::Resolved(b))
            );
            assert_eq!(ctx.value_callees.get(&expr), Some(&(ctx.func, local)));
            ctx.value_callees.remove(&expr);
            assert_eq!(
                candidates[1].invoke::<InferenceWalk>(ctx, &call, a, ArityFallback::Refused),
                None
            );
            assert_eq!(
                candidates[2].invoke::<InferenceWalk>(ctx, &call, a, ArityFallback::Refused),
                Some(InferTy::Resolved(b))
            );
            assert!(!ctx.value_callees.contains_key(&expr));
        },
    );
}

#[test]
fn implicit_parameter_candidates_append_captured_sequence_and_skip_absent_read_parameter() {
    kotlin("class A; fun test(x: A) = outer { x.it() }", |ctx| {
        let (_, outer_args) = call(ctx, "outer");
        let (expr, args) = call(ctx, "it");
        let outer = outer_args[0];
        let a = class(ctx, "A");
        let extension = function(ctx, Some(a), &[], a, Nullability::NotNull);
        let captured = binding(ctx, "x");
        ctx.implicit_its.insert(outer, None);
        ctx.enclosing_it_calls = Box::new([
            CapturedIt::Binding {
                owner: ctx.func,
                binding: captured,
            },
            CapturedIt::Parameter {
                param: ImplicitParam::Absent,
                read: true,
            },
            CapturedIt::Parameter {
                param: ImplicitParam::Typed(extension),
                read: true,
            },
            CapturedIt::Parameter {
                param: ImplicitParam::Typed(extension),
                read: false,
            },
            CapturedIt::Parameter {
                param: ImplicitParam::Unknown,
                read: false,
            },
        ]);
        let candidates = implicit_parameter_candidates::call_candidates(ctx, expr);
        assert!(
            matches!(candidates.as_slice(), [CallCandidate::Declared(ResolvedName::Captured { owner, binding }), CallCandidate::Implicit(it), CallCandidate::Captured(ImplicitParam::Typed(ty)), CallCandidate::Captured(ImplicitParam::Unknown)] if *owner == ctx.func && *binding == captured && it.lambda == ParameterlessLambda::Enclosing && it.ty == Some(extension) && *ty == extension)
        );
        let call = ReceiverCall {
            expr_id: expr,
            method_name: "it",
            args: &args,
            arg_tys: &[],
            type_args: &[],
            pass: Pass::Declared,
        };
        assert!(candidates[1].applies::<InferenceWalk>(ctx, &call, a));
        assert!(candidates[2].applies::<InferenceWalk>(ctx, &call, a));
        assert!(!candidates[3].applies::<InferenceWalk>(ctx, &call, a));
        assert_eq!(
            candidates[2].invoke::<InferenceWalk>(ctx, &call, a, ArityFallback::Refused),
            Some(InferTy::Resolved(a))
        );
        assert_eq!(
            candidates[3].invoke::<InferenceWalk>(ctx, &call, a, ArityFallback::Refused),
            None
        );
        let error = ctx.error_ty();
        assert_eq!(
            candidates[3].invoke::<InferenceWalk>(ctx, &call, a, ArityFallback::Allowed),
            Some(error)
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
    });
}

#[test]
fn bare_implicit_function_parameter_invokes_and_recovers_according_to_type() {
    kotlin(
        "class A; class B; fun test(a: A) = outer { it(a) }",
        |ctx| {
            let (_, outer_args) = call(ctx, "outer");
            let (expr, args) = call(ctx, "it");
            let lambda = ParameterlessLambda::Own(outer_args[0]);
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            seed(ctx, args[0], a);
            let arg_tys = [InferTy::Resolved(a)];
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "it",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Final,
            };
            let value = function(ctx, None, &[a], b, Nullability::NotNull);
            let typed = ImplicitIt {
                lambda,
                ty: Some(value),
            };
            assert_eq!(
                function_value_dispatch::implicit_it_call::<InferenceWalk>(
                    ctx,
                    &call,
                    typed,
                    None,
                    ArityFallback::Refused
                ),
                Some(InferTy::Resolved(b))
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
            let nullable = ImplicitIt {
                lambda,
                ty: Some(value.or_null(ctx.db)),
            };
            assert_eq!(
                function_value_dispatch::implicit_it_call::<InferenceWalk>(
                    ctx,
                    &call,
                    nullable,
                    None,
                    ArityFallback::Refused
                ),
                Some(InferTy::Resolved(b))
            );
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KUnsafeImplicitInvokeCall
            );
            ctx.in_progress.diagnostics.clear();
            let unknown = ImplicitIt { lambda, ty: None };
            assert_eq!(
                function_value_dispatch::implicit_it_call::<InferenceWalk>(
                    ctx,
                    &call,
                    unknown,
                    None,
                    ArityFallback::Refused
                ),
                None
            );
            assert_eq!(
                function_value_dispatch::implicit_it_call::<InferenceWalk>(
                    ctx,
                    &call,
                    unknown,
                    None,
                    ArityFallback::Allowed
                ),
                Some(ctx.error_ty())
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
            let non_function = ImplicitIt {
                lambda,
                ty: Some(a),
            };
            assert_eq!(
                function_value_dispatch::implicit_it_call::<InferenceWalk>(
                    ctx,
                    &call,
                    non_function,
                    None,
                    ArityFallback::Refused
                ),
                None
            );
            assert_eq!(
                function_value_dispatch::implicit_it_call::<InferenceWalk>(
                    ctx,
                    &call,
                    non_function,
                    None,
                    ArityFallback::Allowed
                ),
                Some(ctx.error_ty())
            );
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KFunctionExpected
            );
        },
    );
}

#[test]
fn same_block_implicit_name_function_precedes_value_and_outer_parameter() {
    kotlin(
        "class A; class B; fun test(x: A, callback: A.(A) -> B) = outer {
        fun A.it(a: A): B { return B() }
        val it = callback
        x.it(x)
    }",
        |ctx| {
            let (_, outer_args) = call(ctx, "outer");
            let (expr, args) = call(ctx, "it");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let extension = function(ctx, Some(a), &[a], b, Nullability::NotNull);
            let (first, second) = {
                let mut declarations = ctx
                    .bwsm
                    .body
                    .bindings
                    .iter()
                    .filter_map(|(id, data)| (data.name == "it").then_some(id));
                let first = declarations.next().expect("local function and value");
                let second = declarations.next().expect("local function and value");
                assert!(declarations.next().is_none());
                (first, second)
            };
            let (local_function, local_value) = if ctx.bwsm.scopes.is_local_function(first) {
                (first, second)
            } else {
                (second, first)
            };
            ctx.binding_types
                .insert(local_function, InferTy::Resolved(extension));
            ctx.binding_types
                .insert(local_value, InferTy::Resolved(extension));
            let outer = ParameterlessLambda::Own(outer_args[0]);
            ctx.implicit_its.insert(
                outer_args[0],
                Some(ImplicitIt {
                    lambda: outer,
                    ty: Some(extension),
                }),
            );
            let candidates = implicit_parameter_candidates::call_candidates(ctx, expr);
            assert!(
                matches!(candidates.as_slice(), [CallCandidate::Declared(ResolvedName::Local(function)), CallCandidate::Declared(ResolvedName::Local(value)), CallCandidate::Implicit(it)] if *function == local_function && *value == local_value && it.lambda == outer)
            );
            seed(ctx, args[0], a);
            let arg_tys = [InferTy::Resolved(a)];
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "it",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            assert!(
                candidates
                    .iter()
                    .all(|candidate| candidate.applies::<InferenceWalk>(ctx, &call, a))
            );
            let (name, result) =
                extension_applicability::type_extension_call::<InferenceWalk>(ctx, &call, a, false)
                    .expect("ordinary extension selection");
            assert_eq!(name, ResolvedName::Local(local_function));
            assert_eq!(result, InferTy::Resolved(b));
        },
    );
}

#[test]
fn implicit_parameter_candidate_at_enclosing_scope_uses_read_parameter_when_sequence_empty() {
    kotlin("class A; fun test(x: A) = x.it()", |ctx| {
        let (expr, args) = call(ctx, "it");
        let a = class(ctx, "A");
        let value = function(ctx, Some(a), &[], a, Nullability::NotNull);
        let scope = ctx.bwsm.scopes.scope_of(expr);
        ctx.enclosing_it = ImplicitParam::Typed(value);
        let candidates = implicit_parameter_candidates::candidates_at(
            ctx,
            scope,
            ParameterlessLambda::Enclosing,
        );
        assert!(
            matches!(candidates.as_slice(), [CallCandidate::Implicit(it)] if it.lambda == ParameterlessLambda::Enclosing && it.ty == Some(value))
        );
        let call = ReceiverCall {
            expr_id: expr,
            method_name: "it",
            args: &args,
            arg_tys: &[],
            type_args: &[],
            pass: Pass::Declared,
        };
        assert!(candidates[0].applies::<InferenceWalk>(ctx, &call, a));
        assert_eq!(
            candidates[0].invoke::<InferenceWalk>(ctx, &call, a, ArityFallback::Refused),
            Some(InferTy::Resolved(a))
        );
        ctx.enclosing_it = ImplicitParam::Absent;
        assert!(
            implicit_parameter_candidates::candidates_at(
                ctx,
                scope,
                ParameterlessLambda::Enclosing
            )
            .is_empty()
        );
    });
}

#[test]
fn zero_parameter_lambda_preserves_enclosing_implicit_call_candidate() {
    kotlin("class A; fun test(x: A) = outer { x.it() }", |ctx| {
        let (_, outer_args) = call(ctx, "outer");
        let lambda = outer_args[0];
        let (expr, args) = call(ctx, "it");
        let a = class(ctx, "A");
        let value = function(ctx, Some(a), &[], a, Nullability::NotNull);
        ctx.enclosing_it = ImplicitParam::Typed(value);
        // A zero-parameter lambda has no parameter of its own.
        ctx.implicit_its.insert(
            lambda,
            Some(ImplicitIt {
                lambda: ParameterlessLambda::Enclosing,
                ty: Some(value),
            }),
        );
        let candidates = implicit_parameter_candidates::candidates_at(
            ctx,
            ctx.bwsm.scopes.scope_of(expr),
            ParameterlessLambda::Own(lambda),
        );
        assert!(
            matches!(candidates.as_slice(), [CallCandidate::Implicit(it)]
            if it.lambda == ParameterlessLambda::Enclosing && it.ty == Some(value))
        );
        let call = ReceiverCall {
            expr_id: expr,
            method_name: "it",
            args: &args,
            arg_tys: &[],
            type_args: &[],
            pass: Pass::Declared,
        };
        assert!(candidates[0].applies::<InferenceWalk>(ctx, &call, a));
        assert_eq!(
            candidates[0].invoke::<InferenceWalk>(ctx, &call, a, ArityFallback::Refused,),
            Some(InferTy::Resolved(a))
        );
    });
}
