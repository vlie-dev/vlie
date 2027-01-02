// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{CapturedIt, Expr, ImplicitParam, ParameterlessLambda};
use vlie_inference_call_completion::implicit_parameter_candidates::CallCandidate;
use vlie_inference_call_completion::{
    bare_call_applicability, call_result_completion, extension_applicability,
    function_value_dispatch, implicit_parameter_candidates, invocation_and_lambda_attribution,
    kotlin_receiver_completion,
};
use vlie_inference_context::state::{CallCandidates, ImplicitIt};
use vlie_inference_invocation_checks::receiver_and_constructor_selection::SelectionLookup;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_lookup::{
    call_site::function_invoke_candidate, kotlin_member_signatures::ArityFallback,
};
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use crate::setup::{binding, call, class, function, kotlin, seed};

#[test]
fn bare_candidate_checks_arity_and_argument_type() {
    kotlin("class A; class B; fun test(x: A) { f(x) }", |ctx| {
        let (expr, args) = call(ctx, "f");
        let a = class(ctx, "A");
        let b = class(ctx, "B");
        let function = function(ctx, None, &[a], b, Nullability::NotNull);
        let candidate = function_invoke_candidate(ctx, function, vec![a], b);
        for (parameters, supplied, expected) in [
            (vec![a], vec![a], true),
            (vec![a], vec![b], false),
            (vec![], vec![a], false),
            (vec![a, a], vec![a], false),
        ] {
            let arg_tys: Vec<_> = supplied.into_iter().map(InferTy::Resolved).collect();
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            let candidate = vlie_inference_context::state::Candidate {
                params: parameters,
                ..candidate.clone()
            };
            assert_eq!(
                bare_call_applicability::any_takes_arguments::<InferenceWalk>(
                    ctx,
                    &call,
                    vec![candidate]
                ),
                expected
            );
            assert!(
                !bare_call_applicability::any_takes_arguments::<InferenceWalk>(
                    ctx,
                    &call,
                    Vec::new()
                )
            );
        }
    });
}

#[test]
fn unqualified_call_shape_finds_declared_function_and_rejects_missing_name() {
    kotlin(
        "class A; fun take(x: A): A = x; fun test(x: A) = take(x)",
        |ctx| {
            let (expr, args) = call(ctx, "take");
            let a = class(ctx, "A");
            let CallCandidates::Functions(selected) =
                invocation_and_lambda_attribution::call_candidates::<InferenceWalk>(
                    ctx,
                    expr,
                    None,
                    "take",
                    &args,
                    &[Some(a)],
                )
            else {
                panic!("declared candidate")
            };
            assert_eq!(selected.len(), 1);
            assert_eq!(selected[0].params, vec![a]);
            assert!(matches!(selected[0].name, ResolvedName::TopLevelFn { .. }));
            assert!(
                matches!(invocation_and_lambda_attribution::call_candidates::<InferenceWalk>(ctx, expr, None, "missing", &args, &[Some(a)]), CallCandidates::Inaccessible(candidates) if candidates.is_empty())
            );
        },
    );
}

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
fn captured_implicit_parameter_recovery_depends_on_receiver_function_shape() {
    kotlin("class A; fun test(x: A) = x", |ctx| {
        let expr = ctx.bwsm.body.body_expr.expect("body");
        let a = class(ctx, "A");
        let extension = function(ctx, Some(a), &[], a, Nullability::NotNull);
        let ordinary = function(ctx, None, &[a], a, Nullability::NotNull);
        let error = Type::new_error(ctx.db);
        for (param, value, recovery, takes_receiver) in [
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
                true,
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
            assert_eq!(
                candidate.takes_receiver::<InferenceWalk>(ctx, expr, a),
                takes_receiver,
                "{param:?}"
            );
        }
        assert!(implicit_parameter_candidates::call_candidates(ctx, expr).is_empty());
    });
}

#[test]
fn local_extension_completion_requires_a_receiver_function_type() {
    kotlin(
        "class A; class B; fun test(f: A.(A) -> B, x: A) {
        fun pickLocal(a: A): B { return B() }
        f(x)
        pickLocal(x)
    }",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let binding = binding(ctx, "f");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let ext = function(ctx, Some(a), &[a], b, Nullability::NotNull);
            let ordinary = function(ctx, None, &[a], b, Nullability::NotNull);
            let arg_tys = [InferTy::Resolved(a)];
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Final,
            };
            assert!(
                call_result_completion::local_extension::<InferenceWalk>(
                    ctx,
                    binding,
                    &call,
                    Some(a)
                )
                .is_none()
            );
            ctx.binding_types
                .insert(binding, InferTy::Resolved(ordinary));
            assert!(
                call_result_completion::local_extension::<InferenceWalk>(
                    ctx,
                    binding,
                    &call,
                    Some(a)
                )
                .is_none()
            );
            assert!(function_value_dispatch::invoke_applicable::<InferenceWalk>(
                ctx, &call, ordinary
            ));
            let local = crate::setup::binding(ctx, "pickLocal");
            let (local_expr, local_args) = crate::setup::call(ctx, "pickLocal");
            ctx.binding_types.insert(local, InferTy::Resolved(ordinary));
            let local_call = ReceiverCall {
                expr_id: local_expr,
                method_name: "pickLocal",
                args: &local_args,
                ..call
            };
            let name =
                vlie_inference_overload_applicability::receiver_reachability::Reached::declared(
                    ResolvedName::Local(local),
                );
            assert!(bare_call_applicability::is_applicable::<InferenceWalk>(
                ctx,
                &local_call,
                &name
            ));
            seed(ctx, local_args[0], a);
            let CallCandidates::Functions(candidates) =
                invocation_and_lambda_attribution::call_candidates::<InferenceWalk>(
                    ctx,
                    local_expr,
                    None,
                    "pickLocal",
                    &local_args,
                    &[Some(a)],
                )
            else {
                panic!("local candidates")
            };
            let selected = candidates
                .iter()
                .find(|candidate| candidate.name == ResolvedName::Local(local))
                .expect("local candidate");
            assert_eq!(selected.params, vec![a]);
            ctx.record_lowering_facts = true;
            assert_eq!(
                call_result_completion::type_value_call::<InferenceWalk>(
                    ctx,
                    &local_call,
                    selected
                ),
                InferTy::Resolved(b)
            );
            assert!(
                matches!(ctx.intrinsic_signatures[&local_expr].kind(ctx.db), TypeKind::Function { receiver: None, params, ret, .. } if params.as_ref() == [a] && *ret == b)
            );
            ctx.binding_types.insert(binding, InferTy::Resolved(ext));
            let selected = call_result_completion::local_extension::<InferenceWalk>(
                ctx,
                binding,
                &call,
                Some(a),
            )
            .expect("extension function value");
            assert_eq!(selected.name, ResolvedName::Local(binding));
            assert_eq!(selected.called_on, Some(a));
            assert_eq!(selected.extended, Some(a));
            assert_eq!(selected.result.probe(), b);
        },
    );
}

#[test]
fn extension_recovery_distinguishes_wrong_arguments_from_wrong_receiver() {
    kotlin(
        "class A; class B; fun A.ext(x: A): B = B(); fun test(x: A) = x.ext(x)",
        |ctx| {
            let (expr, args) = call(ctx, "ext");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let arg_tys = [InferTy::Resolved(a)];
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "ext",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            let (matched, applicable) = extension_applicability::call_names_with_applicability::<
                InferenceWalk,
            >(ctx, &call, a, ArityFallback::Refused);
            assert!(applicable);
            assert_eq!(matched.len(), 1);
            assert!(
                !extension_applicability::call_names::<InferenceWalk>(
                    ctx,
                    &call,
                    a,
                    ArityFallback::OrdinaryOnly
                )
                .is_empty()
            );
            let (missing, applicable) = extension_applicability::call_names_with_applicability::<
                InferenceWalk,
            >(ctx, &call, b, ArityFallback::Allowed);
            assert!(missing.is_empty());
            assert!(!applicable);
            let wrong = [InferTy::Resolved(b)];
            let miss = ReceiverCall {
                arg_tys: &wrong,
                ..call
            };
            let (refused, applicable) = extension_applicability::call_names_with_applicability::<
                InferenceWalk,
            >(ctx, &miss, a, ArityFallback::Refused);
            assert!(refused.is_empty());
            assert!(!applicable);
            let (recovered, applicable) = extension_applicability::call_names_with_applicability::<
                InferenceWalk,
            >(ctx, &miss, a, ArityFallback::Allowed);
            assert!(!applicable);
            assert_eq!(recovered.len(), 1);
        },
    );
}

#[test]
fn receiver_member_completion_selects_the_matching_root() {
    kotlin(
        "class A; class B { fun pick(x: A): A = x }; fun test(x: A, b: B) = b.pick(x)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            seed(ctx, args[0], a);
            let arg_tys = [InferTy::Resolved(a)];
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            let TypeKind::Applied { base: a_id, .. } = *a.kind(ctx.db) else {
                panic!("A type")
            };
            let TypeKind::Applied { base: b_id, .. } = *b.kind(ctx.db) else {
                panic!("B type")
            };
            let a_lookup = SelectionLookup::new(ctx, &call, a_id, &[], Some(a));
            let b_lookup = SelectionLookup::new(ctx, &call, b_id, &[], Some(b));
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call_among::<InferenceWalk>(
                    ctx,
                    &[],
                    ArityFallback::Allowed
                ),
                None
            );
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &a_lookup,
                    ArityFallback::Refused
                ),
                None
            );
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call_among::<InferenceWalk>(
                    ctx,
                    &[a_lookup, b_lookup],
                    ArityFallback::Refused
                ),
                Some((1, InferTy::Resolved(a)))
            );
        },
    );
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
            ctx.in_progress.call_resolutions.insert(expr, None);
            assert!(function_value_dispatch::invokes_itself::<InferenceWalk>(
                ctx, &call, f
            ));
            assert_eq!(
                function_value_dispatch::value_call::<InferenceWalk>(ctx, &call, f),
                Some(InferTy::Resolved(a))
            );
            assert_eq!(ctx.in_progress.call_resolutions.get(expr), Some(&None));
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
        "class A; class F { private operator fun invoke(x: A): A = x }; fun test(f: F, x: A) = f(x)",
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
fn implicit_parameter_candidates_interleave_declared_bindings_and_lambda_parameters() {
    kotlin(
        "class A; class B; fun test(it: A, x: A, callback: A.(A) -> B) = outer { inner { val it = callback; x.it(x) } }",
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
        "class A; class B; class F; operator fun F.invoke(a: A): B = B(); fun test(f: F, a: A) = f(a)",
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
        "class A; class B; class C; class F; operator fun F.invoke(a: A): B = B(); class Host { operator fun F.invoke(a: A): C = C(); fun test(f: F, a: A) = f(a) }",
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
