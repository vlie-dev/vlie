// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_call_completion::{
    bare_call_applicability, call_result_completion, extension_applicability,
    function_value_dispatch, implicit_parameter_candidates, invocation_and_lambda_attribution,
    kotlin_receiver_completion,
};
use vlie_inference_context::{
    context::{LambdaReceiver, UnstableSmartcast},
    pcla::bind_receiver,
    state::CallCandidates,
};
use vlie_inference_invocation_checks::receiver_and_constructor_selection::SelectionLookup;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_lookup::{
    call_site::ReceiverAccess, kotlin_member_signatures::ArityFallback,
};
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::setup::{binding, call, class, function, kotlin, seed, with_body};

#[test]
fn bare_scope_skips_inapplicable_local_function_for_applicable_outer_function() {
    kotlin(
        "class A; class B; fun pick(x: A): A = x; fun test(a: A) { fun pick(x: B): B { return x \
            }\n pick(a) }",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let local = binding(ctx, "pick");
            let signature = function(ctx, None, &[b], b, Nullability::NotNull);
            ctx.binding_types
                .insert(local, InferTy::Resolved(signature));
            for (actual, applicable, local_wins) in [(a, true, false), (b, true, true)] {
                seed(ctx, args[0], actual);
                let arg_tys = [InferTy::Resolved(actual)];
                let call = ReceiverCall {
                    expr_id: expr,
                    method_name: "pick",
                    args: &args,
                    arg_tys: &arg_tys,
                    type_args: &[],
                    pass: Pass::Declared,
                };
                let selected = bare_call_applicability::callees::<InferenceWalk>(ctx, &call);
                assert_eq!(
                    selected.applicable, applicable,
                    "actual={actual:?}, local_wins={local_wins}"
                );
                assert_eq!(
                    selected.names.len(),
                    1,
                    "actual={actual:?}, local_wins={local_wins}"
                );
                assert!(
                    selected.extended.is_none(),
                    "actual={actual:?}, local_wins={local_wins}"
                );
                if local_wins {
                    assert_eq!(
                        selected.names[0].name,
                        ResolvedName::Local(local),
                        "actual={actual:?}, local_wins={local_wins}"
                    );
                } else {
                    assert!(
                        matches!(selected.names[0].name, ResolvedName::TopLevelFn { .. }),
                        "actual={actual:?}, local_wins={local_wins}"
                    );
                }
            }
        },
    );
}

#[test]
fn bare_scope_retains_nearest_inapplicable_declaration_for_diagnosis() {
    kotlin(
        "class A; class B; class C; fun pick(x: A): A = x; fun test(c: C) { fun pick(x: B): B { \
            return x }\n pick(c) }",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            let local = binding(ctx, "pick");
            let signature = function(ctx, None, &[b], b, Nullability::NotNull);
            ctx.binding_types
                .insert(local, InferTy::Resolved(signature));
            seed(ctx, args[0], c);
            let arg_tys = [InferTy::Resolved(c)];
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Final,
            };
            let selected = bare_call_applicability::callees::<InferenceWalk>(ctx, &call);
            assert!(!selected.applicable);
            assert_eq!(selected.names.len(), 1);
            assert_eq!(selected.names[0].name, ResolvedName::Local(local));
            assert!(selected.extended.is_none());
        },
    );
}

#[test]
fn receiver_miss_distinguishes_one_extension_several_and_absent() {
    kotlin(
        "class A; class B; class C; fun A.only(): A = this; fun A.many(): A = this; fun B.many(): \
            B = this; fun test(c: C) = c.only()",
        |ctx| {
            let (expr, args) = call(ctx, "only");
            let a = class(ctx, "A");
            let c = class(ctx, "C");
            for (name, kind, recovered) in [
                (
                    "only",
                    DiagnosticKind::KUnresolvedReferenceWrongReceiver,
                    Some(a),
                ),
                ("many", DiagnosticKind::KInapplicableCandidate, None),
                ("missing", DiagnosticKind::KUnresolvedReference, None),
            ] {
                let call = ReceiverCall {
                    expr_id: expr,
                    method_name: name,
                    args: &args,
                    arg_tys: &[],
                    type_args: &[],
                    pass: Pass::Final,
                };
                let miss = call_result_completion::receiver_miss::<InferenceWalk>(
                    ctx,
                    expr,
                    name,
                    c,
                    ReceiverAccess::Call,
                );
                assert_eq!(miss.diagnostic(), kind, "{name}");
                assert_eq!(
                    miss.recovered_result(ctx, &call),
                    recovered.map(InferTy::Resolved),
                    "{name}"
                );
            }
            let unknown = Type::new_error(ctx.db);
            let miss = call_result_completion::receiver_miss::<InferenceWalk>(
                ctx,
                expr,
                "only",
                unknown,
                ReceiverAccess::Call,
            );
            assert_eq!(miss.diagnostic(), DiagnosticKind::KUnresolvedReference);
        },
    );
}

#[test]
fn receiver_call_refuses_wrong_arity_until_recovery() {
    kotlin(
        "class A; class B { fun pick(x: A): A = x }; fun test(b: B) = b.pick()",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Final,
            };
            let TypeKind::Applied { base, .. } = *b.kind(ctx.db) else {
                panic!("B class")
            };
            let lookup = SelectionLookup::new(ctx, &call, base, &[], Some(b));
            for fallback in [ArityFallback::Refused, ArityFallback::OrdinaryOnly] {
                ctx.in_progress.refused_call_candidates.remove(&expr);
                assert_eq!(
                    kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                        ctx, &lookup, fallback,
                    ),
                    None,
                    "fallback={fallback:?}"
                );
                assert!(
                    ctx.in_progress.diagnostics.is_empty(),
                    "fallback={fallback:?}"
                );
                assert!(ctx.in_progress.refused_call_candidates.get(&expr).is_some_and(|names| {
                    names.iter().any(|name| matches!(name, ResolvedName::Member { owner, .. } if *owner == base))
                }), "fallback={fallback:?}");
            }
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Allowed,
                ),
                Some(InferTy::Resolved(a))
            );
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KInvalidArgumentCount
            );
        },
    );
}

#[test]
fn receiver_class_qualifier_cannot_select_an_instance_member() {
    kotlin(
        "class A; class B { fun pick(x: A): A = x }; fun test(a: A) = B.pick(a)",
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
                pass: Pass::Final,
            };
            let TypeKind::Applied { base, .. } = *b.kind(ctx.db) else {
                panic!("B class")
            };
            let mut lookup = SelectionLookup::new(ctx, &call, base, &[], Some(b));
            lookup.through_class_name = true;
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Allowed,
                ),
                None
            );
            assert!(ctx.in_progress.call_resolutions.get(expr).is_none());
            assert!(ctx.in_progress.diagnostics.is_empty());
            lookup.through_class_name = false;
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Refused,
                ),
                Some(InferTy::Resolved(a))
            );
            assert!(
                matches!(ctx.in_progress.call_resolutions.get(expr), Some(Some((owner, _))) if *owner == base)
            );
        },
    );
}

#[test]
fn receiver_call_substitutes_inherited_generic_member_result() {
    kotlin(
        "class A; open class Base<T> { fun get(): T = TODO() }; class Sub : Base<A>(); fun \
            test(s: Sub) = s.get()",
        |ctx| {
            let (expr, args) = call(ctx, "get");
            let a = class(ctx, "A");
            let sub = class(ctx, "Sub");
            let base = class(ctx, "Base");
            let TypeKind::Applied { base: sub_id, .. } = *sub.kind(ctx.db) else {
                panic!("Sub type")
            };
            let TypeKind::Applied { base: base_id, .. } = *base.kind(ctx.db) else {
                panic!("Base type")
            };
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "get",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Declared,
            };
            let lookup = SelectionLookup::new(ctx, &call, sub_id, &[], Some(sub));
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Refused,
                ),
                Some(InferTy::Resolved(a))
            );
            assert!(
                matches!(ctx.in_progress.call_resolutions.get(expr), Some(Some((owner, _))) if *owner == base_id)
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn member_and_extension_receiver_applicability_observe_nullability() {
    kotlin(
        "class A { fun member(): A = this }; fun A?.pick(): A? = this;\n\
         fun test(a: A?) { a.member(); a.pick() }",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let nullable = a.or_null(ctx.db);
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Declared,
            };
            let (member_expr, member_args) = crate::setup::call(ctx, "member");
            let member = ReceiverCall {
                expr_id: member_expr,
                method_name: "member",
                args: &member_args,
                ..call
            };
            assert!(extension_applicability::takes_receiver::<InferenceWalk>(
                ctx, &member, a
            ));
            assert!(!extension_applicability::takes_receiver::<InferenceWalk>(
                ctx, &member, nullable
            ));
            assert!(extension_applicability::takes_receiver::<InferenceWalk>(
                ctx, &call, nullable
            ));
            let (name, result) = extension_applicability::type_extension_call::<InferenceWalk>(
                ctx, &call, nullable, true,
            )
            .expect("extension accepts a nullable receiver");
            assert!(matches!(name, ResolvedName::TopLevelFn { .. }));
            assert_eq!(result, InferTy::Resolved(nullable));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn generic_extension_completion_publishes_inferred_receiver_type() {
    kotlin(
        "class A; class Box<T>; fun <T> T.box(): Box<T> = TODO(); fun test(a: A) = a.box()",
        |ctx| {
            let (expr, args) = call(ctx, "box");
            let a = class(ctx, "A");
            let box_type = class(ctx, "Box");
            let TypeKind::Applied { base, .. } = *box_type.kind(ctx.db) else {
                panic!("Box class")
            };
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "box",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Declared,
            };
            let (name, result) =
                extension_applicability::type_extension_call::<InferenceWalk>(ctx, &call, a, false)
                    .expect("generic extension");
            assert!(matches!(name, ResolvedName::TopLevelFn { .. }));
            assert!(
                matches!(result, InferTy::Resolved(ty) if matches!(ty.kind(ctx.db), TypeKind::Applied { base: result_base, args, .. } if *result_base == base && args.as_ref() == [TypeArg::Invariant(a)]))
            );
            assert!(
                matches!(ctx.in_progress.method_type_args.get(&expr), Some((_, types)) if types == &[a])
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn function_value_argument_targets_distinguish_written_and_implicit_receiver() {
    kotlin(
        "class A; class B; fun test(a: A, b: B) { f(a, b) }",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            ctx.record_lowering_facts = true;
            function_value_dispatch::settle_function_value_args::<InferenceWalk>(
                ctx,
                expr,
                &args,
                Some(a),
                &[b],
            );
            assert_eq!(
                ctx.call_arg_targets.get(&expr),
                Some(&vec![(args[0], a), (args[1], b)])
            );
            function_value_dispatch::settle_function_value_args::<InferenceWalk>(
                ctx,
                expr,
                &args[1..],
                Some(a),
                &[b],
            );
            assert_eq!(ctx.call_arg_targets.get(&expr), Some(&vec![(args[1], b)]));
            function_value_dispatch::settle_function_value_args::<InferenceWalk>(
                ctx,
                expr,
                &args,
                None,
                &[b, a],
            );
            assert_eq!(
                ctx.call_arg_targets.get(&expr),
                Some(&vec![(args[0], b), (args[1], a)])
            );
            ctx.record_lowering_facts = false;
            function_value_dispatch::settle_function_value_args::<InferenceWalk>(
                ctx,
                expr,
                &args,
                None,
                &[a, b],
            );
            assert_eq!(
                ctx.call_arg_targets.get(&expr),
                Some(&vec![(args[0], b), (args[1], a)])
            );
        },
    );
}

#[test]
fn java_function_value_settlement_does_not_publish_kotlin_targets() {
    with_body(
        "class C { void test(C x) { f(x); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let c = class(ctx, "C");
            ctx.record_lowering_facts = true;
            function_value_dispatch::settle_function_value_args::<InferenceWalk>(
                ctx,
                expr,
                &args,
                None,
                &[c],
            );
            assert!(!ctx.call_arg_targets.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn unknown_receiver_does_not_fall_back_to_bare_candidate() {
    kotlin(
        "class A; fun pick(x: A): A = x; fun test(a: A) = a.pick(a)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let error = InferTy::Resolved(Type::new_error(ctx.db));
            let open = ctx.table.fresh_var();
            for receiver in [error, open] {
                assert!(
                    matches!(invocation_and_lambda_attribution::call_candidates::<InferenceWalk>(
                ctx, expr, Some(&receiver), "pick", &args, &[Some(a)],
            ), CallCandidates::Functions(candidates) if candidates.is_empty()),
                    "receiver={receiver:?}"
                );
                assert!(
                    invocation_and_lambda_attribution::resolve_call_targets::<InferenceWalk>(
                        ctx,
                        expr,
                        Some(&receiver),
                        "pick",
                        &args,
                        &[Some(a)],
                    )
                    .is_none(),
                    "receiver={receiver:?}"
                );
            }
            assert!(
                matches!(invocation_and_lambda_attribution::call_candidates::<InferenceWalk>(
            ctx, expr, None, "pick", &args, &[Some(a)],
        ), CallCandidates::Functions(candidates) if candidates.len() == 1)
            );
        },
    );
}

#[test]
fn ordinary_call_has_no_implicit_parameter_candidates() {
    kotlin("class A; fun test(a: A) = a.it(a)", |ctx| {
        let (expr, _) = call(ctx, "it");
        assert!(implicit_parameter_candidates::call_candidates(ctx, expr).is_empty());
    });
}

#[test]
fn classifier_fallback_uses_object_invoke_and_refuses_wrong_arguments() {
    kotlin(
        "class A; class B; object Factory { operator fun invoke(a: A): B = B() }; fun test(a: \
        A) = Factory(a)",
        |ctx| {
            let (expr, args) = call(ctx, "Factory");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let factory = class(ctx, "Factory");
            let TypeKind::Applied { base, .. } = *factory.kind(ctx.db) else {
                panic!("object type")
            };
            for (actual, applicable) in [(a, true), (b, false)] {
                seed(ctx, args[0], actual);
                let arg_tys = [InferTy::Resolved(actual)];
                let call = ReceiverCall {
                    expr_id: expr,
                    method_name: "Factory",
                    args: &args,
                    arg_tys: &arg_tys,
                    type_args: &[],
                    pass: Pass::Declared,
                };
                assert_eq!(
                    call_result_completion::classifier_fallback_applicable::<InferenceWalk>(
                        ctx, &call, base
                    ),
                    applicable,
                    "actual={actual:?}"
                );
            }
            let TypeKind::Applied { base: ordinary, .. } = *a.kind(ctx.db) else {
                panic!("A type")
            };
            let arg_tys = [InferTy::Resolved(a)];
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "Factory",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            assert!(!call_result_completion::classifier_fallback_applicable::<
                InferenceWalk,
            >(ctx, &call, ordinary));
        },
    );
}

#[test]
fn sam_classifier_fallback_gives_constructor_callback_target() {
    kotlin(
        "class A; fun interface Factory { fun make(a: A): A }; fun test() = Factory { it \
        }",
        |ctx| {
            let (expr, args) = call(ctx, "Factory");
            let a = class(ctx, "A");
            let factory = class(ctx, "Factory");
            let TypeKind::Applied { base, .. } = *factory.kind(ctx.db) else {
                panic!("interface type")
            };
            let good = function(ctx, None, &[a], a, Nullability::NotNull);
            let bad = function(ctx, None, &[], a, Nullability::NotNull);
            let CallCandidates::SamConstructor(target) =
                invocation_and_lambda_attribution::call_candidates::<InferenceWalk>(
                    ctx,
                    expr,
                    None,
                    "Factory",
                    &args,
                    &[None],
                )
            else {
                panic!("SAM constructor candidate")
            };
            assert!(
                matches!(target.kind(ctx.db), TypeKind::Function { params, ret, .. } if params.as_ref() == [a] && *ret == a)
            );
            assert_eq!(
                invocation_and_lambda_attribution::positions_candidates_disagree_on::<InferenceWalk>(
                    ctx,
                    expr,
                    None,
                    "Factory",
                    &args,
                    &[None]
                ),
                vec![false]
            );
            assert!(
                invocation_and_lambda_attribution::chosen_expected_types::<InferenceWalk>(
                    ctx,
                    expr,
                    None,
                    "Factory",
                    &args,
                    &[None]
                )
                .is_none()
            );
            for (actual, applicable) in [(good, true), (bad, false)] {
                let arg_tys = [InferTy::Resolved(actual)];
                let call = ReceiverCall {
                    expr_id: expr,
                    method_name: "Factory",
                    args: &args,
                    arg_tys: &arg_tys,
                    type_args: &[],
                    pass: Pass::Declared,
                };
                assert_eq!(
                    call_result_completion::classifier_fallback_applicable::<InferenceWalk>(
                        ctx, &call, base
                    ),
                    applicable,
                    "actual={actual:?}"
                );
            }
        },
    );
}

#[test]
fn refused_plain_value_reports_function_expected_but_unknown_type_is_silent() {
    kotlin("class A; fun test(a: A) = a()", |ctx| {
        let (expr, args) = call(ctx, "a");
        let a = class(ctx, "A");
        let call = ReceiverCall {
            expr_id: expr,
            method_name: "a",
            args: &args,
            arg_tys: &[],
            type_args: &[],
            pass: Pass::Final,
        };
        let error = ctx.error_ty();
        let variable = ctx.table.fresh_var();
        for value in [error, variable] {
            call_result_completion::report_refused_value::<InferenceWalk>(ctx, &call, &value);
            assert!(ctx.in_progress.diagnostics.is_empty(), "value={value:?}");
        }
        call_result_completion::report_refused_value::<InferenceWalk>(
            ctx,
            &call,
            &InferTy::Resolved(a),
        );
        assert_eq!(ctx.in_progress.diagnostics.len(), 1);
        assert_eq!(
            ctx.in_progress.diagnostics[0].kind,
            DiagnosticKind::KFunctionExpected
        );
        assert_eq!(
            ctx.in_progress.diagnostics[0].range,
            ctx.expr_diagnostic_range(expr)
        );
    });
}

#[test]
fn wrong_receiver_function_value_can_recover_its_result() {
    kotlin(
        "class A; class B; fun test(a: A, f: B.() -> B) = a.f()",
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let value = function(ctx, Some(b), &[], b, Nullability::NotNull);
            ctx.binding_types
                .insert(binding(ctx, "f"), InferTy::Resolved(value));
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "f",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Final,
            };
            let miss = call_result_completion::receiver_miss::<InferenceWalk>(
                ctx,
                expr,
                "f",
                a,
                ReceiverAccess::Call,
            );
            assert_eq!(
                miss.diagnostic(),
                DiagnosticKind::KUnresolvedReferenceWrongReceiver
            );
            assert_eq!(
                miss.recovered_result(ctx, &call),
                Some(InferTy::Resolved(b))
            );
        },
    );
}

mod targets;
