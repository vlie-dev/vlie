// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn function_value_dispatch_requires_arguments_until_the_final_recovery_pass() {
    kotlin("class A; class B; fun test(x: A) { f(x) }", |ctx| {
        let (expr, args) = call(ctx, "f");
        let a = class(ctx, "A");
        let b = class(ctx, "B");
        let f = function(ctx, None, &[a], b, Nullability::NotNull);
        seed(ctx, args[0], a);
        let arg_tys = [InferTy::Resolved(a)];
        let call = ReceiverCall {
            expr_id: expr,
            method_name: "f",
            args: &args,
            arg_tys: &arg_tys,
            type_args: &[],
            pass: Pass::Declared,
        };
        assert!(function_value_dispatch::invoke_applicable::<InferenceWalk>(
            ctx, &call, f
        ));
        assert_eq!(
            function_value_dispatch::value_call::<InferenceWalk>(ctx, &call, f),
            Some(InferTy::Resolved(b))
        );
        let wrong = [InferTy::Resolved(b)];
        seed(ctx, args[0], b);
        let miss = ReceiverCall {
            arg_tys: &wrong,
            ..call
        };
        assert!(!function_value_dispatch::invoke_applicable::<InferenceWalk>(ctx, &miss, f));
        assert_eq!(
            function_value_dispatch::value_call::<InferenceWalk>(ctx, &miss, f),
            None
        );
        let recovery = ReceiverCall {
            pass: Pass::Final,
            ..miss
        };
        assert_eq!(
            function_value_dispatch::value_call::<InferenceWalk>(ctx, &recovery, f),
            Some(InferTy::Resolved(b))
        );
        let zero = ReceiverCall {
            args: &[],
            arg_tys: &[],
            ..recovery
        };
        assert_eq!(
            function_value_dispatch::value_call::<InferenceWalk>(ctx, &zero, f),
            None
        );
    });
}

#[test]
fn function_value_lowering_records_selected_signature_without_member_resolution() {
    kotlin("class A; class B; fun test(x: A) { f(x) }", |ctx| {
        let (expr, args) = call(ctx, "f");
        let a = class(ctx, "A");
        let b = class(ctx, "B");
        let f = function(ctx, None, &[a], b, Nullability::NotNull);
        seed(ctx, args[0], a);
        let arg_tys = [InferTy::Resolved(a)];
        let call = ReceiverCall {
            expr_id: expr,
            method_name: "f",
            args: &args,
            arg_tys: &arg_tys,
            type_args: &[],
            pass: Pass::Final,
        };
        let candidate = function_invoke_candidate(ctx, f, vec![a], b);
        ctx.record_lowering_facts = true;
        assert_eq!(
            call_result_completion::type_value_call::<InferenceWalk>(ctx, &call, &candidate),
            InferTy::Resolved(b)
        );
        let signature = ctx.intrinsic_signatures[&expr];
        assert!(
            matches!(signature.kind(ctx.db), TypeKind::Function { receiver: None, params, ret, suspend: false } if params.as_ref() == [a] && *ret == b)
        );
        assert_eq!(ctx.in_progress.call_resolutions.get(expr), None);
    });
}

#[test]
fn extension_function_value_recovers_unknown_callee_but_refuses_known_non_function() {
    kotlin("class A; fun test(x: A) = x.f(x)", |ctx| {
        let (expr, args) = call(ctx, "f");
        let a = class(ctx, "A");
        let arg_tys = [InferTy::Resolved(a)];
        let call = ReceiverCall {
            expr_id: expr,
            method_name: "f",
            args: &args,
            arg_tys: &arg_tys,
            type_args: &[],
            pass: Pass::Declared,
        };
        let error = ctx.error_ty();
        let ordinary = InferTy::Resolved(function(ctx, None, &[a], a, Nullability::NotNull));
        for (callee, expected) in [
            (None, Some(error.clone())),
            (Some(&error), Some(error.clone())),
            (Some(&ordinary), None),
        ] {
            assert_eq!(
                function_value_dispatch::extension_value_call::<InferenceWalk>(
                    ctx,
                    &call,
                    callee,
                    a,
                    ArityFallback::Refused
                ),
                None
            );
            assert_eq!(
                function_value_dispatch::extension_value_call::<InferenceWalk>(
                    ctx,
                    &call,
                    callee,
                    a,
                    ArityFallback::Allowed
                ),
                expected
            );
        }
        assert!(ctx.in_progress.diagnostics.is_empty());
    });
}

#[test]
fn extension_function_value_reports_wrong_receiver_and_recovers_declared_result() {
    kotlin("class A; class B; fun test(b: B, a: A) = b.f(a)", |ctx| {
        let (expr, args) = call(ctx, "f");
        let a = class(ctx, "A");
        let b = class(ctx, "B");
        seed(ctx, args[0], a);
        let value = InferTy::Resolved(function(ctx, Some(a), &[a], a, Nullability::NotNull));
        let arg_tys = [InferTy::Resolved(a)];
        let call = ReceiverCall {
            expr_id: expr,
            method_name: "f",
            args: &args,
            arg_tys: &arg_tys,
            type_args: &[],
            pass: Pass::Final,
        };
        assert_eq!(
            function_value_dispatch::extension_value_call::<InferenceWalk>(
                ctx,
                &call,
                Some(&value),
                b,
                ArityFallback::Refused
            ),
            None
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
        assert_eq!(
            function_value_dispatch::extension_value_call::<InferenceWalk>(
                ctx,
                &call,
                Some(&value),
                b,
                ArityFallback::Allowed
            ),
            Some(InferTy::Resolved(a))
        );
        assert_eq!(ctx.in_progress.diagnostics.len(), 1);
        let diagnostic = &ctx.in_progress.diagnostics[0];
        assert_eq!(
            diagnostic.kind,
            DiagnosticKind::KUnresolvedReferenceWrongReceiver
        );
        assert_eq!(diagnostic.range, ctx.expr_diagnostic_range(expr));
    });
}

#[test]
fn extension_function_value_reports_rejected_arguments_only_in_recovery() {
    kotlin("class A; class B; fun test(x: A, b: B) = x.f(b)", |ctx| {
        let (expr, args) = call(ctx, "f");
        let a = class(ctx, "A");
        let b = class(ctx, "B");
        seed(ctx, args[0], b);
        let value = InferTy::Resolved(function(ctx, Some(a), &[a], b, Nullability::NotNull));
        let arg_tys = [InferTy::Resolved(b)];
        let call = ReceiverCall {
            expr_id: expr,
            method_name: "f",
            args: &args,
            arg_tys: &arg_tys,
            type_args: &[],
            pass: Pass::Final,
        };
        assert_eq!(
            function_value_dispatch::extension_value_call::<InferenceWalk>(
                ctx,
                &call,
                Some(&value),
                a,
                ArityFallback::Refused
            ),
            None
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
        assert_eq!(
            function_value_dispatch::extension_value_call::<InferenceWalk>(
                ctx,
                &call,
                Some(&value),
                a,
                ArityFallback::Allowed
            ),
            Some(InferTy::Resolved(b))
        );
        assert_eq!(ctx.in_progress.diagnostics.len(), 1);
        assert_eq!(
            ctx.in_progress.diagnostics[0].kind,
            DiagnosticKind::KInapplicableCandidate
        );
        assert!(ctx.in_progress.reported_calls.contains(&expr));
    });
}

#[test]
fn nullable_extension_function_value_reports_unsafe_invoke_only_in_recovery() {
    kotlin("class A; class B; fun test(x: A) = x.f(x)", |ctx| {
        let (expr, args) = call(ctx, "f");
        let a = class(ctx, "A");
        let b = class(ctx, "B");
        seed(ctx, args[0], a);
        let value = InferTy::Resolved(function(ctx, Some(a), &[a], b, Nullability::Nullable));
        let arg_tys = [InferTy::Resolved(a)];
        let call = ReceiverCall {
            expr_id: expr,
            method_name: "f",
            args: &args,
            arg_tys: &arg_tys,
            type_args: &[],
            pass: Pass::Final,
        };
        assert_eq!(
            function_value_dispatch::extension_value_call::<InferenceWalk>(
                ctx,
                &call,
                Some(&value),
                a,
                ArityFallback::Refused
            ),
            None
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
        assert_eq!(
            function_value_dispatch::extension_value_call::<InferenceWalk>(
                ctx,
                &call,
                Some(&value),
                a,
                ArityFallback::Allowed
            ),
            Some(InferTy::Resolved(b))
        );
        assert_eq!(ctx.in_progress.diagnostics.len(), 1);
        assert_eq!(
            ctx.in_progress.diagnostics[0].kind,
            DiagnosticKind::KUnsafeImplicitInvokeCall
        );
        assert_eq!(
            ctx.in_progress.diagnostics[0].range,
            ctx.expr_diagnostic_range(expr)
        );
    });
}

#[test]
fn function_value_arity_diagnostic_is_emitted_once_and_retains_recovery_result() {
    kotlin("class A; fun test(f: (A) -> A) = f()", |ctx| {
        let (expr, args) = call(ctx, "f");
        let a = class(ctx, "A");
        let value = function(ctx, None, &[a], a, Nullability::NotNull);
        let call = ReceiverCall {
            expr_id: expr,
            method_name: "f",
            args: &args,
            arg_tys: &[],
            type_args: &[],
            pass: Pass::Final,
        };
        let matching = function(ctx, None, &[], a, Nullability::NotNull);
        assert!(!function_value_dispatch::diagnose_function_value_arity::<
            InferenceWalk,
        >(ctx, &call, matching));
        assert!(!function_value_dispatch::diagnose_function_value_arity::<
            InferenceWalk,
        >(ctx, &call, a));
        assert!(ctx.in_progress.diagnostics.is_empty());
        assert!(function_value_dispatch::diagnose_function_value_arity::<
            InferenceWalk,
        >(ctx, &call, value));
        assert!(!function_value_dispatch::diagnose_function_value_arity::<
            InferenceWalk,
        >(ctx, &call, value));
        assert_eq!(ctx.in_progress.diagnostics.len(), 1);
        assert_eq!(
            ctx.in_progress.diagnostics[0].kind,
            DiagnosticKind::KInvalidArgumentCount
        );
        let implicit = ImplicitIt {
            lambda: ParameterlessLambda::Enclosing,
            ty: Some(value),
        };
        assert_eq!(
            function_value_dispatch::implicit_it_call::<InferenceWalk>(
                ctx,
                &call,
                implicit,
                None,
                ArityFallback::Allowed
            ),
            Some(InferTy::Resolved(a))
        );
        assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    });
}

#[test]
fn nominal_function_value_records_invoke_operator_and_keeps_callee_resolution() {
    kotlin(
        "class A; class F { operator fun invoke(x: A): A = x }; fun test(f: F, x: A) = f(x)",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let f = class(ctx, "F");
            seed(ctx, args[0], a);
            let arg_tys = [InferTy::Resolved(a)];
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Final,
            };
            assert!(function_value_dispatch::invokes_itself::<InferenceWalk>(
                ctx, &call, f
            ));
            for previous in [None, Some(None)] {
                ctx.in_progress.call_resolutions.remove(expr);
                ctx.invoked_operators.remove(&expr);
                if let Some(resolution) = previous {
                    ctx.in_progress.call_resolutions.insert(expr, resolution);
                }
                assert_eq!(
                    function_value_dispatch::value_call::<InferenceWalk>(ctx, &call, f),
                    Some(InferTy::Resolved(a)),
                    "{previous:?}"
                );
                assert_eq!(
                    ctx.in_progress.call_resolutions.get(expr),
                    previous.as_ref(),
                    "{previous:?}"
                );
                assert!(ctx.invoked_operators.contains_key(&expr), "{previous:?}");
            }
            let TypeKind::Applied { base, .. } = f.kind(ctx.db) else {
                panic!("F class")
            };
            assert!(matches!(ctx.invoked_operators.get(&expr), Some((owner, _)) if owner == base));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn inaccessible_invoke_reports_member_access_instead_of_function_expected() {
    kotlin(
        "class A; class F { private operator fun invoke(x: A): A = x }; fun test(f: F, x: A) = \
            f(x)",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let f = class(ctx, "F");
            seed(ctx, args[0], a);
            let arg_tys = [InferTy::Resolved(a)];
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Final,
            };
            assert!(!function_value_dispatch::invokes_itself::<InferenceWalk>(
                ctx, &call, f
            ));
            assert_eq!(
                function_value_dispatch::value_call::<InferenceWalk>(ctx, &call, f),
                None
            );
            call_result_completion::report_refused_value::<InferenceWalk>(
                ctx,
                &call,
                &InferTy::Resolved(f),
            );
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KInvisibleReference
            );
            assert!(!ctx.invoked_operators.contains_key(&expr));
        },
    );
}

#[test]
fn infix_receiver_function_value_reports_unsafe_receiver_and_retains_result() {
    kotlin(
        "class A; class B; fun test(f: A.(A) -> B, x: A?, y: A) = x f y",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let Expr::Call {
                receiver: Some(receiver),
                ..
            } = ctx.bwsm.body.exprs[expr]
            else {
                panic!("infix receiver")
            };
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let nullable = a.or_null(ctx.db);
            let value = InferTy::Resolved(function(ctx, Some(a), &[a], b, Nullability::NotNull));
            seed(ctx, receiver, nullable);
            seed(ctx, args[0], a);
            let arg_tys = [InferTy::Resolved(a)];
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Final,
            };
            assert_eq!(
                function_value_dispatch::extension_value_call::<InferenceWalk>(
                    ctx,
                    &call,
                    Some(&value),
                    nullable,
                    ArityFallback::Refused
                ),
                None
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert_eq!(
                function_value_dispatch::extension_value_call::<InferenceWalk>(
                    ctx,
                    &call,
                    Some(&value),
                    nullable,
                    ArityFallback::Allowed
                ),
                Some(InferTy::Resolved(b))
            );
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KUnsafeInfixCall
            );
            assert_eq!(
                ctx.in_progress.diagnostics[0].range,
                ctx.expr_diagnostic_range(receiver)
            );
            ctx.in_progress.diagnostics.clear();
            seed(ctx, receiver, a);
            assert_eq!(
                function_value_dispatch::extension_value_call::<InferenceWalk>(
                    ctx,
                    &call,
                    Some(&value),
                    a,
                    ArityFallback::Refused
                ),
                None
            );
            assert_eq!(
                function_value_dispatch::extension_value_call::<InferenceWalk>(
                    ctx,
                    &call,
                    Some(&value),
                    a,
                    ArityFallback::Allowed
                ),
                Some(InferTy::Resolved(b))
            );
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KUnresolvedReference
            );
        },
    );
}

#[test]
fn top_level_extension_invoke_is_applicable_but_not_scoped() {
    kotlin(
        "class A; class B; class F; operator fun F.invoke(a: A): B = B(); fun test(f: F, a: A) = \
            f(a)",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let f = class(ctx, "F");
            let arg_tys = [InferTy::Resolved(a)];
            seed(ctx, args[0], a);
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            assert!(!function_value_dispatch::invokes_itself::<InferenceWalk>(
                ctx, &call, f
            ));
            assert!(function_value_dispatch::invoked_by_extension::<InferenceWalk>(ctx, &call, f));
            assert!(!function_value_dispatch::invoked_by_scoped_extension::<
                InferenceWalk,
            >(ctx, &call, f));
            assert!(function_value_dispatch::invoke_applicable::<InferenceWalk>(
                ctx, &call, f
            ));
            assert_eq!(
                function_value_dispatch::value_call::<InferenceWalk>(ctx, &call, f),
                Some(InferTy::Resolved(b))
            );
            let wrong = [InferTy::Resolved(b)];
            seed(ctx, args[0], b);
            let wrong_call = ReceiverCall {
                arg_tys: &wrong,
                ..call
            };
            assert!(!function_value_dispatch::invoked_by_extension::<
                InferenceWalk,
            >(ctx, &wrong_call, f));
            assert_eq!(
                function_value_dispatch::value_call::<InferenceWalk>(ctx, &wrong_call, f),
                None
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn local_extension_invoke_precedes_applicable_top_level_extension() {
    kotlin("class A; class B; class C; class F; operator fun F.invoke(a: A): B = B(); fun test(f: F, a: A) {
        operator fun F.invoke(a: A): C { return C() }
        f(a)
    }", |ctx| {
        let (expr, args) = call(ctx, "f");
        let local = binding(ctx, "invoke");
        let a = class(ctx, "A");
        let c = class(ctx, "C");
        let f = class(ctx, "F");
        let local_type = function(ctx, Some(f), &[a], c, Nullability::NotNull);
        ctx.binding_types.insert(local, InferTy::Resolved(local_type));
        seed(ctx, args[0], a);
        let arg_tys = [InferTy::Resolved(a)];
        let call = ReceiverCall { expr_id: expr, method_name: "f", args: &args, arg_tys: &arg_tys, type_args: &[], pass: Pass::Declared };
        assert!(!function_value_dispatch::invokes_itself::<InferenceWalk>(ctx, &call, f));
        assert!(function_value_dispatch::invoked_by_extension::<InferenceWalk>(ctx, &call, f));
        assert!(function_value_dispatch::invoked_by_scoped_extension::<InferenceWalk>(ctx, &call, f));
        ctx.record_lowering_facts = true;
        assert_eq!(function_value_dispatch::value_call::<InferenceWalk>(ctx, &call, f), Some(InferTy::Resolved(c)));
        assert!(matches!(ctx.intrinsic_signatures[&expr].kind(ctx.db), TypeKind::Function { receiver: Some(receiver), params, ret, .. } if *receiver == f && params.as_ref() == [a] && *ret == c));
        assert!(ctx.in_progress.diagnostics.is_empty());
    });
}

#[test]
fn member_extension_invoke_on_implicit_dispatch_receiver_is_scoped() {
    kotlin(
        "class A; class B; class C; class F; operator fun F.invoke(a: A): B = B(); class Host { \
            operator fun F.invoke(a: A): C = C(); fun test(f: F, a: A) = f(a) }",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let c = class(ctx, "C");
            let f = class(ctx, "F");
            let host = class(ctx, "Host");
            seed(ctx, args[0], a);
            let arg_tys = [InferTy::Resolved(a)];
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            assert!(!function_value_dispatch::invokes_itself::<InferenceWalk>(
                ctx, &call, f
            ));
            assert!(function_value_dispatch::invoked_by_scoped_extension::<
                InferenceWalk,
            >(ctx, &call, f));
            assert_eq!(
                function_value_dispatch::value_call::<InferenceWalk>(ctx, &call, f),
                Some(InferTy::Resolved(c))
            );
            let TypeKind::Applied { base, .. } = host.kind(ctx.db) else {
                panic!("Host class")
            };
            assert!(matches!(ctx.invoked_operators.get(&expr), Some((owner, _)) if owner == base));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn extension_function_value_nullable_receiver_is_safe_only_when_formal_accepts_null() {
    kotlin(
        "class A; class B; fun test(f: A.(A) -> B, x: A?, y: A) = x.f(y)",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let Expr::Call {
                receiver: Some(receiver),
                ..
            } = ctx.bwsm.body.exprs[expr]
            else {
                panic!("function receiver")
            };
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let nullable = a.or_null(ctx.db);
            seed(ctx, receiver, nullable);
            seed(ctx, args[0], a);
            let arg_tys = [InferTy::Resolved(a)];
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            let safe =
                InferTy::Resolved(function(ctx, Some(nullable), &[a], b, Nullability::NotNull));
            let unsafe_value =
                InferTy::Resolved(function(ctx, Some(a), &[a], b, Nullability::NotNull));
            assert_eq!(
                function_value_dispatch::extension_value_call::<InferenceWalk>(
                    ctx,
                    &call,
                    Some(&safe),
                    nullable,
                    ArityFallback::Refused
                ),
                Some(InferTy::Resolved(b))
            );
            assert_eq!(
                function_value_dispatch::extension_value_call::<InferenceWalk>(
                    ctx,
                    &call,
                    Some(&unsafe_value),
                    nullable,
                    ArityFallback::Refused
                ),
                None
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert_eq!(
                function_value_dispatch::extension_value_call::<InferenceWalk>(
                    ctx,
                    &call,
                    Some(&unsafe_value),
                    nullable,
                    ArityFallback::Allowed
                ),
                Some(InferTy::Resolved(b))
            );
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KUnsafeCall
            );
            assert_eq!(
                ctx.in_progress.diagnostics[0].range,
                ctx.expr_diagnostic_range(receiver)
            );
        },
    );
}

#[test]
fn receiver_function_value_invoke_accepts_written_or_implicit_receiver() {
    for (source, explicit) in [
        (
            "class A; class B; fun test(f: A.(B) -> A, a: A, b: B) = f(a, b)",
            true,
        ),
        (
            "class A; class B; fun A.test(f: A.(B) -> A, b: B) = f(b)",
            false,
        ),
    ] {
        kotlin(source, |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let value = function(ctx, Some(a), &[b], a, Nullability::NotNull);
            let argument_types = if explicit { vec![a, b] } else { vec![b] };
            for (&arg, &ty) in args.iter().zip(&argument_types) {
                seed(ctx, arg, ty);
            }
            let arg_tys = argument_types
                .iter()
                .copied()
                .map(InferTy::Resolved)
                .collect::<Vec<_>>();
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            assert!(function_value_dispatch::invoke_applicable::<InferenceWalk>(
                ctx, &call, value
            ));
            ctx.record_lowering_facts = true;
            assert_eq!(
                function_value_dispatch::value_call::<InferenceWalk>(ctx, &call, value),
                Some(InferTy::Resolved(a))
            );
            assert!(
                matches!(ctx.intrinsic_signatures[&expr].kind(ctx.db), TypeKind::Function { receiver: None, params, ret, .. } if params.as_ref() == [a, b] && *ret == a)
            );
            assert!(!function_value_dispatch::diagnose_function_value_arity::<
                InferenceWalk,
            >(ctx, &call, value));
            assert!(ctx.in_progress.diagnostics.is_empty());
        });
    }
}
