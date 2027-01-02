// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn implicit_lambda_receiver_property_supplies_callback_targets() {
    for (source, extension) in [
        (
            "class A; class B; class Host(val run: (A) -> B); fun test(a: A) = outer { run(a) \
            }",
            false,
        ),
        (
            "class A; class B; class F { operator fun invoke(a: A): B = B() }; class Host(val run: \
            F); fun test(a: A) = outer { run(a) }",
            false,
        ),
        (
            "class A; class B; class F; operator fun F.invoke(a: A): B = B(); class Host(val run: \
            F); fun test(a: A) = outer { run(a) }",
            true,
        ),
    ] {
        kotlin(source, |ctx| {
            let (_, outer_args) = call(ctx, "outer");
            let lambda = outer_args[0];
            let (expr, args) = call(ctx, "run");
            let scope = ctx
                .bwsm
                .scopes
                .lambda_scopes(ctx.bwsm.scopes.scope_of(expr))
                .next()
                .expect("lambda scope");
            let host = class(ctx, "Host");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            bind_receiver(ctx, scope, LambdaReceiver { lambda, ty: host });
            seed(ctx, args[0], a);
            let candidates = invocation_and_lambda_attribution::call_candidates::<InferenceWalk>(
                ctx,
                expr,
                None,
                "run",
                &args,
                &[Some(a)],
            );
            let ((CallCandidates::Functions(candidates), false)
            | (CallCandidates::Extensions(candidates), true)) = (candidates, extension)
            else {
                panic!("unexpected candidate kind: {source}");
            };
            assert_eq!(candidates.len(), 1, "{source}");
            assert_eq!(candidates[0].params, vec![a], "{source}");
            assert_eq!(candidates[0].result.read(ctx), b, "{source}");
            let targets = invocation_and_lambda_attribution::resolve_call_targets::<InferenceWalk>(
                ctx,
                expr,
                None,
                "run",
                &args,
                &[Some(a)],
            )
            .expect("property callback target");
            assert_eq!(
                targets.types[0].ty(),
                Some(&InferTy::Resolved(a)),
                "{source}"
            );
        });
    }
}

#[test]
fn function_value_argument_settlement_uses_declared_type_when_it_fits() {
    kotlin("class A; class B; fun test(a: A, b: B) = f(a, b)", |ctx| {
        let (expr, args) = call(ctx, "f");
        let a = class(ctx, "A");
        let b = class(ctx, "B");
        for (arg, declared, narrowed) in [(args[0], a, b), (args[1], b, a)] {
            seed(ctx, arg, narrowed);
            ctx.in_progress.unstable_smartcasts.insert(
                arg,
                UnstableSmartcast {
                    declared,
                    report: vlie_diagnostics::Diagnostic::new(
                        DiagnosticKind::KUnsafeCall,
                        ctx.expr_range(arg),
                    ),
                },
            );
        }
        function_value_dispatch::settle_function_value_args::<InferenceWalk>(
            ctx,
            expr,
            &args,
            Some(a),
            &[b],
        );
        assert_eq!(ctx.expr_ty(args[0]), InferTy::Resolved(a));
        assert_eq!(ctx.expr_ty(args[1]), InferTy::Resolved(b));
        assert!(ctx.in_progress.unstable_smartcasts.is_empty());
        assert!(ctx.in_progress.diagnostics.is_empty());

        // Both actual values now require their narrowed types for this call.
        for (arg, declared, narrowed) in [(args[0], b, a), (args[1], a, b)] {
            seed(ctx, arg, narrowed);
            ctx.in_progress.unstable_smartcasts.insert(
                arg,
                UnstableSmartcast {
                    declared,
                    report: vlie_diagnostics::Diagnostic::new(
                        DiagnosticKind::KUnsafeCall,
                        ctx.expr_range(arg),
                    ),
                },
            );
        }
        function_value_dispatch::settle_function_value_args::<InferenceWalk>(
            ctx,
            expr,
            &args,
            Some(a),
            &[b],
        );
        assert_eq!(ctx.expr_ty(args[0]), InferTy::Resolved(a));
        assert_eq!(ctx.expr_ty(args[1]), InferTy::Resolved(b));
        assert!(ctx.in_progress.unstable_smartcasts.contains_key(&args[0]));
        assert!(ctx.in_progress.unstable_smartcasts.contains_key(&args[1]));
        assert!(ctx.in_progress.diagnostics.is_empty());
    });
}

#[test]
fn platform_receiver_takes_member_but_nullable_receiver_does_not() {
    kotlin(
        "class A { fun pick(): A = this }; fun test(a: A) = a.pick()",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Declared,
            };
            for (nullability, applicable) in [
                (Nullability::NotNull, true),
                (Nullability::Unknown, true),
                (Nullability::Nullable, false),
            ] {
                let receiver = a.with_top_nullability(ctx.db, nullability);
                assert_eq!(
                    extension_applicability::takes_receiver::<InferenceWalk>(ctx, &call, receiver,),
                    applicable,
                    "{nullability:?}"
                );
            }
        },
    );
}

#[test]
fn inapplicable_receiver_function_property_does_not_hide_outer_extension() {
    kotlin(
        "class A; class B; fun A.pick(a: A): A = a;\n\
         class Host(val pick: A.(B) -> B) { fun test(a: A) = a.pick(a) }",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            seed(ctx, args[0], a);
            let types = [InferTy::Resolved(a)];
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &types,
                type_args: &[],
                pass: Pass::Declared,
            };
            for fallback in [ArityFallback::Refused, ArityFallback::Allowed] {
                let (names, applicable) = extension_applicability::call_names_with_applicability::<
                    InferenceWalk,
                >(ctx, &call, a, fallback);
                assert!(applicable, "{fallback:?}");
                assert!(matches!(names.as_slice(), [name]
                    if matches!(name.name, ResolvedName::TopLevelFn { .. })));
            }
            let (name, result) =
                extension_applicability::type_extension_call::<InferenceWalk>(ctx, &call, a, true)
                    .expect("outer extension");
            assert!(matches!(name, ResolvedName::TopLevelFn { .. }));
            assert_eq!(result, InferTy::Resolved(a));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn callback_scheduler_settles_receiver_smartcast_only_if_declared_type_applies() {
    kotlin(
        "open class A { fun pick(f: (A) -> A): A = f(this) }; class B : A(); \
         class Other; fun test(a: A) = a.pick { it }",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let Expr::Call {
                receiver: Some(receiver),
                ..
            } = ctx.bwsm.body.exprs[expr]
            else {
                panic!("receiver call")
            };
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let other = class(ctx, "Other");
            for (declared, settled) in [(a, true), (other, false)] {
                ctx.open_calls.clear();
                ctx.callee_facts.clear();
                seed(ctx, receiver, b);
                ctx.in_progress.unstable_smartcasts.insert(
                    receiver,
                    UnstableSmartcast {
                        declared,
                        report: vlie_diagnostics::Diagnostic::new(
                            DiagnosticKind::KUnsafeCall,
                            ctx.expr_range(receiver),
                        ),
                    },
                );
                let mut steps = Vec::new();
                vlie_inference_call_completion::kotlin_call_postponed::complete_kotlin_call::<
                    InferenceWalk,
                >(ctx, &mut steps, expr, false);
                assert_eq!(
                    ctx.expr_ty(receiver),
                    InferTy::Resolved(if settled { declared } else { b }),
                    "declared={declared:?}",
                );
                assert_eq!(
                    ctx.in_progress.unstable_smartcasts.contains_key(&receiver),
                    !settled,
                    "declared={declared:?}",
                );
                let signature = function(ctx, None, &[a], a, Nullability::NotNull);
                assert!(
                    matches!(steps.pop(), Some(vlie_inference_context::Step::PushExpected(target))
                    if target.ty() == Some(&InferTy::Resolved(signature))),
                    "declared={declared:?}"
                );
                assert!(
                    matches!(steps.pop(), Some(vlie_inference_context::Step::Eval(id))
                    if id == args[0]),
                    "declared={declared:?}"
                );
            }
        },
    );
}

#[test]
fn receiver_candidate_selection_refuses_hidden_member_until_final_recovery() {
    kotlin(
        "class A; class Host { private fun pick(x: A): A = x }; \
         fun test(h: Host, a: A) = h.pick(a)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let host = class(ctx, "Host");
            let TypeKind::Applied { base, .. } = *host.kind(ctx.db) else {
                panic!("Host class")
            };
            seed(ctx, args[0], a);
            let CallCandidates::Inaccessible(hidden) =
                invocation_and_lambda_attribution::call_candidates::<InferenceWalk>(
                    ctx,
                    expr,
                    Some(&InferTy::Resolved(host)),
                    "pick",
                    &args,
                    &[Some(a)],
                )
            else {
                panic!("hidden candidate");
            };
            assert_eq!(hidden.len(), 1);
            assert!(!hidden[0].accessible);
            assert_eq!(hidden[0].params, vec![a]);
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &[InferTy::Resolved(a)],
                type_args: &[],
                pass: Pass::Final,
            };
            let lookup = SelectionLookup::new(ctx, &call, base, &[], Some(host));
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Refused,
                ),
                None,
            );
            assert!(ctx.in_progress.call_resolutions.get(expr).is_none());
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Allowed,
                ),
                Some(InferTy::Resolved(a)),
            );
            assert!(matches!(ctx.in_progress.call_resolutions.get(expr),
                Some(Some((owner, _))) if *owner == base));
        },
    );
}

#[test]
fn receiver_overload_ambiguity_keeps_navigation_candidates() {
    kotlin(
        "interface A; interface B; class Both : A, B; class Host { \
         fun pick(a: A): A = a; fun pick(b: B): B = b }; \
         fun test(h: Host, both: Both) = h.pick(both)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let both = class(ctx, "Both");
            let host = class(ctx, "Host");
            let TypeKind::Applied { base, .. } = *host.kind(ctx.db) else {
                panic!("Host class")
            };
            seed(ctx, args[0], both);
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &[InferTy::Resolved(both)],
                type_args: &[],
                pass: Pass::Final,
            };
            let lookup = SelectionLookup::new(ctx, &call, base, &[], Some(host));
            let result = kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                ctx,
                &lookup,
                ArityFallback::Allowed,
            )
            .expect("ambiguity recovery");
            assert!(
                result == InferTy::Resolved(class(ctx, "A"))
                    || result == InferTy::Resolved(class(ctx, "B"))
            );
            assert_eq!(
                ctx.in_progress
                    .diagnostics
                    .iter()
                    .filter(|diag| diag.kind == DiagnosticKind::KOverloadResolutionAmbiguity)
                    .count(),
                1
            );
            assert!(ctx.in_progress.call_resolutions.get(expr).is_some());
            assert_eq!(ctx.in_progress.call_candidates[&expr].len(), 2);
        },
    );
}

#[test]
fn class_qualified_callback_targets_use_companion_not_instance_member() {
    kotlin(
        "class A; class B; class Host { fun pick(f: (B) -> B): B = B(); \
         companion object { fun pick(f: (A) -> A): A = A() } }; \
         fun test() = Host.pick { it }",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let host = class(ctx, "Host");
            let Expr::Call {
                receiver: Some(qualifier),
                ..
            } = ctx.bwsm.body.exprs[expr]
            else {
                panic!("class qualifier")
            };
            let TypeKind::Applied { base, .. } = *host.kind(ctx.db) else {
                panic!("Host class")
            };
            ctx.in_progress
                .path_resolutions
                .insert(qualifier, ResolvedName::Type(base));
            ctx.in_progress.record_type_name(qualifier, base);
            seed(ctx, qualifier, host);
            let a = class(ctx, "A");
            let callback = function(ctx, None, &[a], a, Nullability::NotNull);
            let targets = invocation_and_lambda_attribution::resolve_call_targets::<InferenceWalk>(
                ctx,
                expr,
                Some(&InferTy::Resolved(host)),
                "pick",
                &args,
                &[None],
            )
            .expect("companion call target");
            assert_eq!(targets.types[0].ty(), Some(&InferTy::Resolved(callback)));
        },
    );
}

#[test]
fn package_qualified_call_uses_package_function_callback_signature() {
    kotlin(
        "package lib\n class A; fun pick(f: (A) -> A): A = A(); \
         fun test() = lib.pick { it }",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let index = vlie_declaration_index::workspace_type_index(ctx.db);
            let a = vlie_test_mocks::inference::nominal(
                ctx.db,
                index.lookup("lib", "A")[0],
                Nullability::NotNull,
            );
            let callback = function(ctx, None, &[a], a, Nullability::NotNull);
            let CallCandidates::Functions(candidates) =
                invocation_and_lambda_attribution::call_candidates::<InferenceWalk>(
                    ctx,
                    expr,
                    Some(&ctx.error_ty()),
                    "pick",
                    &args,
                    &[None],
                )
            else {
                panic!("package function");
            };
            assert_eq!(candidates.len(), 1);
            assert!(matches!(
                candidates[0].name,
                ResolvedName::TopLevelFn { .. }
            ));
            assert_eq!(candidates[0].params, vec![callback]);
        },
    );
}
