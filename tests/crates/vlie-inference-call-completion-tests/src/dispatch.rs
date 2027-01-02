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
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_lookup::{
    call_site::function_invoke_candidate, kotlin_member_signatures::ArityFallback,
};
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use crate::setup::{binding, call, class, function, kotlin, seed};

mod implicit;
mod values;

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
            let arg_tys: Vec<_> = supplied.iter().copied().map(InferTy::Resolved).collect();
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            let candidate = vlie_inference_context::state::Candidate {
                params: parameters.clone(),
                ..candidate.clone()
            };
            assert_eq!(
                bare_call_applicability::takes_arguments::<InferenceWalk>(
                    ctx,
                    &call,
                    candidate.clone(),
                ),
                expected,
                "parameters={parameters:?}, supplied={supplied:?}",
            );
            assert_eq!(
                bare_call_applicability::any_takes_arguments::<InferenceWalk>(
                    ctx,
                    &call,
                    vec![candidate]
                ),
                expected,
                "parameters={parameters:?}, supplied={supplied:?}",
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
fn bare_classifier_applicability_checks_constructor_signature() {
    kotlin(
        "class A; class B; class Box(val x: A); fun test(a: A) = Box(a)",
        |ctx| {
            let (expr, args) = call(ctx, "Box");
            let box_id = vlie_declaration_index::workspace_type_index(ctx.db).lookup("", "Box")[0];
            let reached = Reached::declared(ResolvedName::Type(box_id));
            for (name, expected) in [("A", true), ("B", false)] {
                let actual = class(ctx, name);
                seed(ctx, args[0], actual);
                let call = ReceiverCall {
                    expr_id: expr,
                    method_name: "Box",
                    args: &args,
                    arg_tys: &[InferTy::Resolved(actual)],
                    type_args: &[],
                    pass: Pass::Declared,
                };
                assert_eq!(
                    bare_call_applicability::is_applicable::<InferenceWalk>(ctx, &call, &reached,),
                    expected,
                    "{name}",
                );
            }
        },
    );
}
