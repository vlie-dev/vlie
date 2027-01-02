// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Explicit extension selection and its receiver/argument compatibility rules.

use vlie_diagnostics::DiagnosticKind;
use vlie_inference_call_completion::{extension_applicability, function_value_dispatch};
use vlie_inference_context::{context::LambdaReceiver, pcla::bind_receiver};
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback;
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::setup::{binding, call, class, function, kotlin, seed};

#[test]
fn review_extension_low_priority_member_on_dispatch_receiver_yields_to_top_level_extension() {
    kotlin(
        "class A; class Near; class Far; class Host { \
         @kotlin.internal.LowPriorityInOverloadResolution fun A.pick(): Near = Near(); \
         fun test(a: A) = a.pick() }; fun A.pick(): Far = Far()",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let far = class(ctx, "Far");
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Declared,
            };
            for fallback in [
                ArityFallback::OrdinaryOnly,
                ArityFallback::Refused,
                ArityFallback::Allowed,
            ] {
                let (names, takes) = extension_applicability::call_names_with_applicability::<
                    InferenceWalk,
                >(ctx, &request, a, fallback);
                assert!(takes, "{fallback:?}");
                assert!(
                    matches!(names.as_slice(), [name]
                    if matches!(name.name, ResolvedName::TopLevelFn { .. })),
                    "{fallback:?}"
                );
            }
            let (name, result) = extension_applicability::type_extension_call::<InferenceWalk>(
                ctx, &request, a, true,
            )
            .expect("ordinary extension");
            assert!(matches!(name, ResolvedName::TopLevelFn { .. }));
            assert_eq!(result, InferTy::Resolved(far));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_extension_low_priority_member_is_retained_when_all_ordinary_extensions_fail() {
    kotlin(
        "class A; class B; class Near; class Host { \
         @kotlin.internal.LowPriorityInOverloadResolution fun A.pick(a: A): Near = Near(); \
         fun test(a: A) = a.pick(a) }; fun A.pick(b: B): B = b",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let near = class(ctx, "Near");
            let host = class(ctx, "Host");
            let TypeKind::Applied { base, .. } = host.kind(ctx.db) else {
                panic!("Host class");
            };
            seed(ctx, args[0], a);
            let arg_tys = [InferTy::Resolved(a)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            let (ordinary, takes) = extension_applicability::call_names_with_applicability::<
                InferenceWalk,
            >(ctx, &request, a, ArityFallback::OrdinaryOnly);
            assert!(!takes);
            assert!(ordinary.is_empty());
            let (recovered, takes) = extension_applicability::call_names_with_applicability::<
                InferenceWalk,
            >(ctx, &request, a, ArityFallback::Refused);
            assert!(takes);
            assert!(matches!(recovered.as_slice(), [name]
                if matches!(name.name, ResolvedName::Member { owner, .. }
                    | ResolvedName::Extension { receiver: owner, .. } if owner == *base)));
            let (name, result) = extension_applicability::type_extension_call::<InferenceWalk>(
                ctx, &request, a, true,
            )
            .expect("applicable low priority extension");
            assert_eq!(name, recovered[0].name);
            assert_eq!(result, InferTy::Resolved(near));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_extension_recovery_level_can_match_receiver_without_matching_arguments() {
    kotlin(
        "class A; class B; class C; class Host { fun A.pick(a: A): A = a; \
         fun test(a: A, c: C) = a.pick(c) }; fun A.pick(b: B): B = b",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            let host = class(ctx, "Host");
            let TypeKind::Applied { base, .. } = host.kind(ctx.db) else {
                panic!("Host class");
            };
            seed(ctx, args[0], c);
            let rejected = [InferTy::Resolved(c)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &rejected,
                type_args: &[],
                pass: Pass::Final,
            };
            let (ordinary, applicable) = extension_applicability::call_names_with_applicability::<
                InferenceWalk,
            >(ctx, &request, a, ArityFallback::Refused);
            assert!(!applicable);
            assert!(ordinary.is_empty());
            let (recovered, applicable) = extension_applicability::call_names_with_applicability::<
                InferenceWalk,
            >(ctx, &request, a, ArityFallback::Allowed);
            assert!(!applicable);
            assert!(matches!(recovered.as_slice(), [name]
                if matches!(name.name, ResolvedName::Member { owner, .. }
                    | ResolvedName::Extension { receiver: owner, .. } if owner == *base)));
            assert!(
                extension_applicability::type_extension_call::<InferenceWalk>(
                    ctx, &request, a, true,
                )
                .is_none()
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
            seed(ctx, args[0], b);
            let supplied = [InferTy::Resolved(b)];
            let request = ReceiverCall {
                arg_tys: &supplied,
                ..request
            };
            let (selected, result) = extension_applicability::type_extension_call::<InferenceWalk>(
                ctx, &request, a, true,
            )
            .expect("applicable farther extension");
            assert!(matches!(selected, ResolvedName::TopLevelFn { .. }));
            assert_eq!(result, InferTy::Resolved(b));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_extension_incompatible_parameterization_never_enters_receiver_recovery_level() {
    kotlin(
        "class A; class B; class Box<T>; fun Box<A>.pick(a: A): A = a; \
         fun test(box: Box<B>, a: A) = box.pick(a)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let box_type = class(ctx, "Box");
            let TypeKind::Applied { base, .. } = box_type.kind(ctx.db) else {
                panic!("Box class");
            };
            let box_a = Type::new(
                ctx.db,
                TypeKind::Applied {
                    base: *base,
                    args: Box::new([TypeArg::Invariant(a)]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            let box_b = Type::new(
                ctx.db,
                TypeKind::Applied {
                    base: *base,
                    args: Box::new([TypeArg::Invariant(b)]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            seed(ctx, args[0], a);
            let arg_tys = [InferTy::Resolved(a)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            assert!(!extension_applicability::takes_receiver::<InferenceWalk>(
                ctx, &request, box_b
            ));
            for fallback in [ArityFallback::Refused, ArityFallback::Allowed] {
                let (names, applies) = extension_applicability::call_names_with_applicability::<
                    InferenceWalk,
                >(ctx, &request, box_b, fallback);
                assert!(names.is_empty(), "{fallback:?}");
                assert!(!applies, "{fallback:?}");
            }
            assert!(extension_applicability::takes_receiver::<InferenceWalk>(
                ctx, &request, box_a
            ));
            let (name, result) = extension_applicability::type_extension_call::<InferenceWalk>(
                ctx, &request, box_a, true,
            )
            .expect("compatible invariant extension receiver");
            assert!(matches!(name, ResolvedName::TopLevelFn { .. }));
            assert_eq!(result, InferTy::Resolved(a));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_extension_ambiguous_receiver_bounds_are_diagnosed_only_for_final_selection() {
    kotlin(
        "interface Left; interface Right; class Both : Left, Right; class A; class B; \
         fun Left.pick(): A = A(); fun Right.pick(): B = B(); \
         fun test(both: Both) = both.pick()",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let both = class(ctx, "Both");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Declared,
            };
            let (names, takes) = extension_applicability::call_names_with_applicability::<
                InferenceWalk,
            >(ctx, &request, both, ArityFallback::Refused);
            assert!(takes);
            assert_eq!(names.len(), 2);
            let (chosen, result) = extension_applicability::type_extension_call::<InferenceWalk>(
                ctx, &request, both, false,
            )
            .expect("provisional selection");
            assert!(names.iter().any(|name| name.name == chosen));
            assert!(matches!(result, InferTy::Resolved(ty) if ty == a || ty == b));
            assert!(ctx.in_progress.diagnostics.is_empty());
            let (final_name, final_result) = extension_applicability::type_extension_call::<
                InferenceWalk,
            >(ctx, &request, both, true)
            .expect("final selection");
            assert_eq!(chosen, final_name);
            assert_eq!(result, final_result);
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KOverloadResolutionAmbiguity
            );
        },
    );
}

#[test]
fn review_extension_receiver_is_chosen_before_argument_recovery_for_local_function_and_value() {
    kotlin(
        "class A; class B; class C; class D; \
         fun test(value: A.(B) -> C, a: A, b: B) { \
         fun A.pick(b: B): D { return D() }\n val pick = value; a.pick(b) }",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            let d = class(ctx, "D");
            let local = ctx
                .bwsm
                .body
                .bindings
                .iter()
                .find_map(|(id, data)| {
                    (data.name == "pick" && ctx.bwsm.scopes.is_local_function(id)).then_some(id)
                })
                .expect("local function");
            let value = ctx
                .bwsm
                .body
                .bindings
                .iter()
                .find_map(|(id, data)| (data.name == "pick" && id != local).then_some(id))
                .expect("local value");
            let local_type = function(ctx, Some(a), &[b], d, Nullability::NotNull);
            let value_type = function(ctx, Some(a), &[b], c, Nullability::NotNull);
            ctx.binding_types
                .insert(local, InferTy::Resolved(local_type));
            ctx.binding_types
                .insert(value, InferTy::Resolved(value_type));
            seed(ctx, args[0], b);
            let arg_tys = [InferTy::Resolved(b)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            let names = extension_applicability::call_names::<InferenceWalk>(
                ctx,
                &request,
                a,
                ArityFallback::Refused,
            );
            assert_eq!(names.len(), 1);
            assert_eq!(names[0].name, ResolvedName::Local(local));
            let (name, result) = extension_applicability::type_extension_call::<InferenceWalk>(
                ctx, &request, a, true,
            )
            .expect("declared local extension");
            assert_eq!(name, ResolvedName::Local(local));
            assert_eq!(result, InferTy::Resolved(d));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_extension_only_lexical_receiver_function_value_can_complete_without_member_function() {
    kotlin(
        "class A; class B; class Result; fun test(value: A.(B) -> Result, a: A, b: B) { \
         val pick = value; a.pick(b) }",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let result = class(ctx, "Result");
            let declaration = binding(ctx, "pick");
            let value_type = function(ctx, Some(a), &[b], result, Nullability::NotNull);
            ctx.binding_types
                .insert(declaration, InferTy::Resolved(value_type));
            seed(ctx, args[0], b);
            let arg_tys = [InferTy::Resolved(b)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            assert!(extension_applicability::takes_receiver::<InferenceWalk>(
                ctx, &request, a,
            ));
            let names = extension_applicability::call_names::<InferenceWalk>(
                ctx,
                &request,
                a,
                ArityFallback::Refused,
            );
            assert_eq!(names.len(), 1);
            assert_eq!(names[0].name, ResolvedName::Local(declaration));
            ctx.record_lowering_facts = true;
            let (callee, ty) = extension_applicability::type_extension_call::<InferenceWalk>(
                ctx, &request, a, true,
            )
            .expect("lexical value call");
            assert_eq!(callee, ResolvedName::Local(declaration));
            assert_eq!(ty, InferTy::Resolved(result));
            assert_eq!(ctx.call_arg_targets[&expr], vec![(args[0], b)]);
            assert!(matches!(ctx.intrinsic_signatures[&expr].kind(ctx.db),
                TypeKind::Function { receiver: None, params, ret, .. }
                    if params.as_ref() == [a, b] && *ret == result));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_extension_receiver_function_property_completes_at_its_level() {
    for source in [
        "class A; class B; class Result; val pick: A.(B) -> Result = { Result() }; \
         fun test(a: A, b: B) = a.pick(b)",
        "class A; class B; class Result; fun A.pick(b: B): B = b; \
         class Host(val pick: A.(B) -> Result) { fun test(a: A, b: B) = a.pick(b) }",
    ] {
        kotlin(source, |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let result = class(ctx, "Result");
            seed(ctx, args[0], b);
            let arg_tys = [InferTy::Resolved(b)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            assert!(extension_applicability::takes_receiver::<InferenceWalk>(
                ctx, &request, a,
            ));
            let (names, applicable) = extension_applicability::call_names_with_applicability::<
                InferenceWalk,
            >(ctx, &request, a, ArityFallback::Refused);
            assert!(applicable, "{source}");
            assert!(
                matches!(names.as_slice(), [name]
                if matches!(name.name, ResolvedName::Member { .. })),
                "{source}"
            );
            ctx.record_lowering_facts = true;
            let (callee, ty) = extension_applicability::type_extension_call::<InferenceWalk>(
                ctx, &request, a, true,
            )
            .expect("receiver-function property call");
            assert_eq!(callee, names[0].name);
            assert_eq!(ty, InferTy::Resolved(result));
            assert_eq!(ctx.call_arg_targets[&expr], vec![(args[0], b)]);
            assert!(matches!(ctx.intrinsic_signatures[&expr].kind(ctx.db),
                TypeKind::Function { receiver: None, params, ret, .. }
                    if params.as_ref() == [a, b] && *ret == result));
            assert!(ctx.in_progress.diagnostics.is_empty());
        });
    }
}

#[test]
fn review_extension_implied_dispatch_receiver_in_lambda_controls_member_extension_priority() {
    kotlin(
        "class A; class Near; class Far; class Host { fun A.pick(): Near = Near() }; \
         fun A.pick(): Far = Far(); fun test(a: A) = scope { a.pick() }",
        |ctx| {
            let (_, outer_args) = call(ctx, "scope");
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let host = class(ctx, "Host");
            let near = class(ctx, "Near");
            let far = class(ctx, "Far");
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Declared,
            };
            let (name, ty) = extension_applicability::type_extension_call::<InferenceWalk>(
                ctx, &request, a, true,
            )
            .expect("top-level extension without dispatch receiver");
            assert!(matches!(name, ResolvedName::TopLevelFn { .. }));
            assert_eq!(ty, InferTy::Resolved(far));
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
                    ty: host,
                },
            );
            let (name, ty) = extension_applicability::type_extension_call::<InferenceWalk>(
                ctx, &request, a, true,
            )
            .expect("member extension after implicit receiver binding");
            let TypeKind::Applied { base, .. } = host.kind(ctx.db) else {
                panic!("Host class");
            };
            assert!(matches!(name, ResolvedName::Member { owner, .. }
                | ResolvedName::Extension { receiver: owner, .. } if owner == *base));
            assert_eq!(ty, InferTy::Resolved(near));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_extension_function_invoke_recovery_only_uses_mapped_receiver_compatible_signatures() {
    kotlin(
        "class A; class B; class C; \
         operator fun ((A) -> B).invoke(b: B): C = C(); \
         fun test(f: (A) -> B, c: C) = f.invoke(c)",
        |ctx| {
            let (expr, args) = call(ctx, "invoke");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            let compatible = function(ctx, None, &[a], b, Nullability::NotNull);
            let incompatible = function(ctx, None, &[b], a, Nullability::NotNull);
            seed(ctx, args[0], c);
            let arg_tys = [InferTy::Resolved(c)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "invoke",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Final,
            };
            let (names, applies) = extension_applicability::call_names_with_applicability::<
                InferenceWalk,
            >(ctx, &request, compatible, ArityFallback::Refused);
            assert!(!applies);
            assert!(names.is_empty());
            let (names, applies) = extension_applicability::call_names_with_applicability::<
                InferenceWalk,
            >(ctx, &request, compatible, ArityFallback::Allowed);
            assert!(!applies);
            assert!(matches!(names.as_slice(), [name]
                if matches!(name.name, ResolvedName::TopLevelFn { .. })));
            let (names, applies) = extension_applicability::call_names_with_applicability::<
                InferenceWalk,
            >(
                ctx, &request, incompatible, ArityFallback::Allowed
            );
            assert!(!applies);
            assert!(names.is_empty());
            seed(ctx, args[0], b);
            let arg_tys = [InferTy::Resolved(b)];
            let request = ReceiverCall {
                arg_tys: &arg_tys,
                ..request
            };
            assert!(
                function_value_dispatch::invoked_by_extension::<InferenceWalk>(
                    ctx, &request, compatible,
                )
            );
            assert!(!function_value_dispatch::invokes_itself::<InferenceWalk>(
                ctx, &request, compatible
            ));
            assert_eq!(
                extension_applicability::type_extension_call::<InferenceWalk>(
                    ctx, &request, compatible, true,
                )
                .map(|(_, ty)| ty),
                Some(InferTy::Resolved(c))
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}
