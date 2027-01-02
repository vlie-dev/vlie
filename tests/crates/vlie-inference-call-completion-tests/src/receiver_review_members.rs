// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Explicit receiver selection, its recovery and its generic enclosing type.

use vlie_diagnostics::DiagnosticKind;
use vlie_inference_call_completion::{extension_applicability, kotlin_receiver_completion};
use vlie_inference_invocation_checks::receiver_and_constructor_selection::SelectionLookup;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback;
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::setup::{call, class, kotlin, seed};

#[test]
fn review_receiver_low_priority_member_yields_to_ordinary_extension() {
    kotlin(
        "class A; class B; class Near; class Far; class Host { \
         @kotlin.internal.LowPriorityInOverloadResolution fun pick(a: A): Near = Near() }; \
         fun Host.pick(a: A): Far = Far(); fun test(h: Host, a: A) = h.pick(a)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let host = class(ctx, "Host");
            let far = class(ctx, "Far");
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
            let lookup = SelectionLookup::at_site(ctx, &request, host).expect("Host class");
            for fallback in [ArityFallback::OrdinaryOnly, ArityFallback::Refused] {
                assert_eq!(
                    kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                        ctx, &lookup, fallback,
                    ),
                    None,
                    "{fallback:?}",
                );
                assert!(ctx.in_progress.call_resolutions.get(expr).is_none());
                assert!(
                    !ctx.in_progress.refused_call_candidates.contains_key(&expr),
                    "a valid low-priority declaration is not a refused argument"
                );
            }
            let (names, takes) = extension_applicability::call_names_with_applicability::<
                InferenceWalk,
            >(ctx, &request, host, ArityFallback::OrdinaryOnly);
            assert!(takes);
            assert!(matches!(names.as_slice(), [name]
                if matches!(name.name, ResolvedName::TopLevelFn { .. })));
            let (name, result) = extension_applicability::type_extension_call::<InferenceWalk>(
                ctx, &request, host, true,
            )
            .expect("ordinary extension");
            assert_eq!(name, names[0].name);
            assert_eq!(result, InferTy::Resolved(far));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_receiver_low_priority_member_remains_applicable_without_an_ordinary_extension() {
    kotlin(
        "class A; class B; class Near; class Far; class Host { \
         @kotlin.internal.LowPriorityInOverloadResolution fun pick(a: A): Near = Near() }; \
         fun Host.pick(b: B): Far = Far(); fun test(h: Host, a: A) = h.pick(a)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let host = class(ctx, "Host");
            let near = class(ctx, "Near");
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
            let lookup = SelectionLookup::at_site(ctx, &request, host).expect("Host class");
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::OrdinaryOnly,
                ),
                None,
            );
            assert!(ctx.in_progress.call_resolutions.get(expr).is_none());
            assert!(
                extension_applicability::call_names::<InferenceWalk>(
                    ctx,
                    &request,
                    host,
                    ArityFallback::OrdinaryOnly,
                )
                .is_empty()
            );
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Refused,
                ),
                Some(InferTy::Resolved(near)),
            );
            assert!(matches!(ctx.in_progress.call_resolutions.get(expr),
                Some(Some((owner, _))) if owner == base));
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert!(!ctx.in_progress.refused_call_candidates.contains_key(&expr));
        },
    );
}

#[test]
fn review_receiver_recovery_uses_first_member_when_no_arity_matches() {
    kotlin(
        "class A; class B; class Host { \
         fun pick(a: A): A = a; fun pick(a: A, b: B): B = b }; \
         fun test(h: Host) = h.pick()",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let host = class(ctx, "Host");
            assert!(args.is_empty());
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Final,
            };
            let lookup = SelectionLookup::at_site(ctx, &request, host).expect("Host class");
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Refused,
                ),
                None,
            );
            let refused = ctx.in_progress.refused_call_candidates[&expr].clone();
            assert_eq!(refused.len(), 2);
            assert!(ctx.in_progress.call_resolutions.get(expr).is_none());
            let result = kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                ctx,
                &lookup,
                ArityFallback::Allowed,
            )
            .expect("fallback to declared result of first member");
            assert_eq!(result, InferTy::Resolved(a));
            assert_eq!(ctx.in_progress.call_candidates[&expr].len(), 2);
            assert!(
                ctx.in_progress.call_resolutions.get(expr).is_none(),
                "recovery result must not claim a selected member"
            );
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert!(matches!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KInvalidArgumentCount | DiagnosticKind::KInapplicableCandidate
            ));
            assert!(ctx.in_progress.reported_calls.contains(&expr));
        },
    );
}

#[test]
fn review_receiver_inner_supertype_substitutes_outer_parameter_in_result() {
    kotlin(
        "class A; class B; open class Outer<T> { \
         open inner class Base { fun result(): T = TODO() }; \
         inner class Sub : Base() }; \
         fun test(s: Outer<A>.Sub) = s.result()",
        |ctx| {
            let (expr, args) = call(ctx, "result");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let outer = class(ctx, "Outer");
            let TypeKind::Applied { base, .. } = outer.kind(ctx.db) else {
                panic!("Outer class");
            };
            let outer_id = *base;
            let sub_id = vlie_declaration_index::declared_nested_type_id(ctx.db, outer_id, "Sub")
                .expect("Sub class");
            let base_id = vlie_declaration_index::declared_nested_type_id(ctx.db, outer_id, "Base")
                .expect("Base class");
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "result",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Declared,
            };
            for actual in [a, b] {
                let owner_ty = Type::new(
                    ctx.db,
                    TypeKind::Applied {
                        base: outer_id,
                        args: Box::new([TypeArg::Invariant(actual)]),
                        outer: None,
                    },
                    Nullability::NotNull,
                );
                let sub = Type::new(
                    ctx.db,
                    TypeKind::Applied {
                        base: sub_id,
                        args: Box::new([]),
                        outer: Some(owner_ty),
                    },
                    Nullability::NotNull,
                );
                let lookup = SelectionLookup::at_site(ctx, &request, sub).expect("Sub site");
                assert!(lookup.supers.iter().any(|ty| matches!(ty.kind(ctx.db),
                    TypeKind::Applied { base, outer: Some(enclosing), .. }
                    if *base == base_id && *enclosing == owner_ty)));
                let result = kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Refused,
                );
                assert_eq!(result, Some(InferTy::Resolved(actual)), "{actual:?}");
                assert!(matches!(ctx.in_progress.call_resolutions.get(expr),
                    Some(Some((owner, _))) if *owner == base_id));
            }
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_receiver_matching_overload_beats_arity_fallback_for_wrong_argument_types() {
    kotlin(
        "class A; class B; class C; class Host { \
         fun pick(a: A): A = a; fun pick(b: B, c: C): C = c }; \
         fun test(h: Host, c: C) = h.pick(c)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let c = class(ctx, "C");
            let host = class(ctx, "Host");
            seed(ctx, args[0], c);
            let arg_tys = [InferTy::Resolved(c)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Final,
            };
            let lookup = SelectionLookup::at_site(ctx, &request, host).expect("Host class");
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Refused,
                ),
                None,
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert!(ctx.in_progress.call_resolutions.get(expr).is_none());
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Allowed,
                ),
                Some(InferTy::Resolved(a)),
            );
            assert!(ctx.in_progress.call_resolutions.get(expr).is_some());
            assert_eq!(ctx.in_progress.call_candidates[&expr].len(), 2);
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KInapplicableCandidate
            );
            assert!(ctx.in_progress.reported_calls.contains(&expr));
        },
    );
}

#[test]
fn review_receiver_named_arguments_follow_declared_parameter_order_in_candidate_mapping() {
    kotlin(
        "class A; class B; class Result; class Host { fun pick(a: A, b: B): Result = Result() }; \
         fun test(h: Host, a: A, b: B) = h.pick(b = b, a = a)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let result = class(ctx, "Result");
            let host = class(ctx, "Host");
            assert_eq!(args.len(), 2);
            seed(ctx, args[0], b);
            seed(ctx, args[1], a);
            ctx.record_lowering_facts = true;
            let arg_tys = [InferTy::Resolved(b), InferTy::Resolved(a)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            let lookup = SelectionLookup::at_site(ctx, &request, host).expect("Host class");
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Refused,
                ),
                Some(InferTy::Resolved(result)),
            );
            assert_eq!(
                ctx.call_arg_targets[&expr],
                vec![(args[0], b), (args[1], a)]
            );
            assert!(ctx.in_progress.call_resolutions.get(expr).is_some());
            assert!(!ctx.in_progress.call_candidates.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert!(!ctx.in_progress.reported_calls.contains(&expr));
        },
    );
}

#[test]
fn review_receiver_named_arguments_report_unknown_name_only_in_recovery() {
    kotlin(
        "class A; class Host { fun pick(a: A): A = a }; \
         fun test(h: Host, a: A) = h.pick(unknown = a)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let host = class(ctx, "Host");
            seed(ctx, args[0], a);
            let arg_tys = [InferTy::Resolved(a)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Final,
            };
            let lookup = SelectionLookup::at_site(ctx, &request, host).expect("Host class");
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Refused,
                ),
                None,
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert!(!ctx.in_progress.reported_calls.contains(&expr));
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Allowed,
                ),
                Some(InferTy::Resolved(a)),
            );
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KUnknownNamedArgument
            );
            assert!(ctx.in_progress.reported_calls.contains(&expr));
        },
    );
}

#[test]
fn review_receiver_default_parameter_can_be_skipped_by_name() {
    kotlin(
        "class A; class B; class Host { fun pick(a: A = A(), b: B): B = b }; \
         fun test(h: Host, b: B) = h.pick(b = b)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let b = class(ctx, "B");
            let host = class(ctx, "Host");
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
            let lookup = SelectionLookup::at_site(ctx, &request, host).expect("Host class");
            ctx.record_lowering_facts = true;
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Refused,
                ),
                Some(InferTy::Resolved(b)),
            );
            assert_eq!(ctx.call_arg_targets[&expr], vec![(args[0], b)]);
            assert!(ctx.in_progress.call_resolutions.get(expr).is_some());
            assert!(!ctx.in_progress.refused_call_candidates.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_receiver_fixed_arity_member_wins_over_vararg_member() {
    kotlin(
        "class A; class Fixed; class Variable; class Host { \
         fun pick(a: A): Fixed = Fixed(); fun pick(vararg a: A): Variable = Variable() }; \
         fun test(h: Host, a: A) = h.pick(a)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let fixed = class(ctx, "Fixed");
            let variable = class(ctx, "Variable");
            let host = class(ctx, "Host");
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
            let lookup = SelectionLookup::at_site(ctx, &request, host).expect("Host class");
            let selected = kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                ctx,
                &lookup,
                ArityFallback::Refused,
            );
            assert_eq!(selected, Some(InferTy::Resolved(fixed)));
            assert_ne!(selected, Some(InferTy::Resolved(variable)));
            assert!(ctx.in_progress.call_resolutions.get(expr).is_some());
            assert!(!ctx.in_progress.call_candidates.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_receiver_vararg_members_map_each_written_argument_to_element_type() {
    kotlin(
        "class A; class B; class Host { fun join(b: B, vararg a: A): B = b }; \
         fun test(h: Host, a: A, b: B) = h.join(b, a, a)",
        |ctx| {
            let (expr, args) = call(ctx, "join");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let host = class(ctx, "Host");
            let arg_tys = [
                InferTy::Resolved(b),
                InferTy::Resolved(a),
                InferTy::Resolved(a),
            ];
            for (expr, ty) in args.iter().zip([b, a, a]) {
                seed(ctx, *expr, ty);
            }
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "join",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Declared,
            };
            ctx.record_lowering_facts = true;
            let lookup = SelectionLookup::at_site(ctx, &request, host).expect("Host class");
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Refused,
                ),
                Some(InferTy::Resolved(b)),
            );
            assert_eq!(
                ctx.call_arg_targets[&expr],
                vec![(args[0], b), (args[1], a), (args[2], a)]
            );
            assert!(ctx.in_progress.call_resolutions.get(expr).is_some());
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_receiver_override_suppresses_inherited_declaration_from_overload_pool() {
    kotlin(
        "class A; open class Base { open fun pick(a: A): A = a }; \
         class Sub : Base() { override fun pick(a: A): A = a }; \
         fun test(s: Sub, a: A) = s.pick(a)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let sub = class(ctx, "Sub");
            let TypeKind::Applied { base: sub_id, .. } = sub.kind(ctx.db) else {
                panic!("Sub class")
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
            let lookup = SelectionLookup::at_site(ctx, &request, sub).expect("Sub class");
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Refused,
                ),
                Some(InferTy::Resolved(a)),
            );
            assert!(matches!(ctx.in_progress.call_resolutions.get(expr),
                Some(Some((owner, _))) if owner == sub_id));
            assert!(
                !ctx.in_progress.call_candidates.contains_key(&expr),
                "override and overridden declaration must not appear ambiguous"
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_receiver_common_inherited_member_across_roots_is_selected_once() {
    kotlin(
        "class A; interface Common { fun pick(a: A): A }; \
         interface Left : Common; interface Right : Common; \
         fun test(r: Left, a: A) = r.pick(a)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let left = class(ctx, "Left");
            let right = class(ctx, "Right");
            let common = class(ctx, "Common");
            let TypeKind::Applied { base, .. } = common.kind(ctx.db) else {
                panic!("Common interface");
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
            let l = SelectionLookup::at_site(ctx, &request, left).expect("Left");
            let r = SelectionLookup::at_site(ctx, &request, right).expect("Right");
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call_among::<InferenceWalk>(
                    ctx,
                    &[l, r],
                    ArityFallback::Refused,
                ),
                Some((0, InferTy::Resolved(a))),
            );
            assert!(matches!(ctx.in_progress.call_resolutions.get(expr),
                Some(Some((owner, _))) if owner == base));
            assert!(!ctx.in_progress.call_candidates.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_receiver_empty_roots_and_unqualified_member_absence_do_not_publish_fact() {
    kotlin("class Host; fun test(h: Host) = h.missing()", |ctx| {
        let (expr, args) = call(ctx, "missing");
        let host = class(ctx, "Host");
        let request = ReceiverCall {
            expr_id: expr,
            method_name: "missing",
            args: &args,
            arg_tys: &[],
            type_args: &[],
            pass: Pass::Final,
        };
        assert_eq!(
            kotlin_receiver_completion::type_receiver_call_among::<InferenceWalk>(
                ctx,
                &[],
                ArityFallback::Allowed,
            ),
            None,
        );
        let lookup = SelectionLookup::at_site(ctx, &request, host).expect("Host class");
        for fallback in [
            ArityFallback::Refused,
            ArityFallback::OrdinaryOnly,
            ArityFallback::Allowed,
        ] {
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx, &lookup, fallback,
                ),
                None,
                "{fallback:?}",
            );
            assert!(ctx.in_progress.call_resolutions.get(expr).is_none());
            assert!(!ctx.in_progress.refused_call_candidates.contains_key(&expr));
            assert!(!ctx.in_progress.call_candidates.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        }
    });
}

#[test]
fn review_receiver_incomplete_hierarchy_keeps_recovered_result_without_wrong_arity_report() {
    kotlin(
        "class A; class Host : Missing() { fun pick(a: A): A = a }; \
         fun test(h: Host) = h.pick()",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let host = class(ctx, "Host");
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Final,
            };
            let lookup = SelectionLookup::at_site(ctx, &request, host).expect("Host class");
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Refused,
                ),
                None,
            );
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Allowed,
                ),
                Some(InferTy::Resolved(a)),
            );
            assert!(
                ctx.in_progress.diagnostics.is_empty(),
                "an unresolved supertype may provide the missing matching overload"
            );
            assert!(!ctx.in_progress.reported_calls.contains(&expr));
        },
    );
}
