// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin member argument-mapping errors and applicability witnesses.

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_call_completion::kotlin_receiver_completion;
use vlie_inference_invocation_checks::receiver_and_constructor_selection::SelectionLookup;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback;
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use crate::setup::{call, class, function, kotlin, seed};

#[test]
fn review_mapping_duplicate_named_argument_retains_recovery_without_accepting_twice() {
    kotlin(
        "class A; class Result; class Host { fun pick(a: A, b: A): Result = Result() }; \
         fun test(h: Host, a: A) = h.pick(a = a, a = a)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let host = class(ctx, "Host");
            let result = class(ctx, "Result");
            assert_eq!(args.len(), 2);
            for &arg in &args {
                seed(ctx, arg, a);
            }
            let arg_tys = [InferTy::Resolved(a), InferTy::Resolved(a)];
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
            assert_eq!(ctx.in_progress.refused_call_candidates[&expr].len(), 1);
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Allowed,
                ),
                Some(InferTy::Resolved(result)),
            );
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            let diagnostic = &ctx.in_progress.diagnostics[0];
            assert_eq!(diagnostic.kind, DiagnosticKind::KArgumentPassedTwice);
            assert!(ctx.in_progress.reported_calls.contains(&expr));
        },
    );
}

#[test]
fn review_mapping_spread_against_non_vararg_is_rejected_even_when_array_type_fits() {
    kotlin(
        "class A; class Result; class Host { fun pick(a: Array<A>): Result = Result() }; \
         fun test(h: Host, a: Array<A>) = h.pick(*a)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let host = class(ctx, "Host");
            let result = class(ctx, "Result");
            let array = Type::new(ctx.db, TypeKind::Array(a), Nullability::NotNull);
            seed(ctx, args[0], array);
            let arg_tys = [InferTy::Resolved(array)];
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
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Allowed,
                ),
                Some(InferTy::Resolved(result)),
            );
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KNonVarargSpread
            );
            assert!(ctx.in_progress.reported_calls.contains(&expr));
        },
    );
}

#[test]
fn review_mapping_nullable_spread_reports_before_member_argument_type_recovery() {
    kotlin(
        "class A; class Result; class Host { fun pick(vararg a: A): Result = Result() }; \
         fun test(h: Host, a: Array<A>?) = h.pick(*a)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let host = class(ctx, "Host");
            let result = class(ctx, "Result");
            let array_id =
                vlie_declaration_index::kotlin_builtin_type_id_in_view(ctx.db, ctx.view, "Array")
                    .expect("Kotlin Array");
            let array = Type::new(
                ctx.db,
                TypeKind::Applied {
                    base: array_id,
                    args: Box::new([vlie_type_model::TypeArg::Invariant(a)]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            let nullable = array.or_null(ctx.db);
            let Expr::Spread(inner) = ctx.bwsm.body.exprs[args[0]] else {
                panic!("spread argument");
            };
            // The body walk attributes the operand before the spread wrapper.
            seed(ctx, inner, nullable);
            seed(ctx, args[0], nullable);
            let arg_tys = [InferTy::Resolved(nullable)];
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
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Allowed,
                ),
                Some(InferTy::Resolved(result)),
            );
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KSpreadOfNullableArray
            );
            seed(ctx, inner, array);
            seed(ctx, args[0], array);
            ctx.in_progress.diagnostics.clear();
            ctx.in_progress.reported_calls.remove(&expr);
            ctx.in_progress.refused_call_candidates.remove(&expr);
            let arg_tys = [InferTy::Resolved(array)];
            let request = ReceiverCall {
                arg_tys: &arg_tys,
                ..request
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
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_mapping_trailing_lambda_in_vararg_position_has_distinct_recovery_diagnostic() {
    kotlin(
        "class A; class Result; class Host { fun pick(vararg f: (A) -> A): Result = Result() }; \
         fun test(h: Host) = h.pick { it }",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let result = class(ctx, "Result");
            let host = class(ctx, "Host");
            let callback = function(ctx, None, &[a], a, Nullability::NotNull);
            seed(ctx, args[0], callback);
            let arg_tys = [InferTy::Resolved(callback)];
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
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Allowed,
                ),
                Some(InferTy::Resolved(result)),
            );
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KVarargOutsideParentheses
            );
            assert!(ctx.in_progress.reported_calls.contains(&expr));
        },
    );
}

#[test]
fn review_mapping_nullable_argument_recovers_result_and_points_diagnostic_at_argument() {
    kotlin(
        "class A; class Result; class Host { fun pick(a: A): Result = Result() }; \
         fun test(h: Host, a: A?) = h.pick(a)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let nullable = a.or_null(ctx.db);
            let host = class(ctx, "Host");
            let result = class(ctx, "Result");
            seed(ctx, args[0], nullable);
            let arg_tys = [InferTy::Resolved(nullable)];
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
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Allowed,
                ),
                Some(InferTy::Resolved(result)),
            );
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            let diagnostic = &ctx.in_progress.diagnostics[0];
            assert_eq!(diagnostic.kind, DiagnosticKind::KNullabilityMismatch);
            assert_eq!(diagnostic.range, ctx.expr_diagnostic_range(args[0]));
        },
    );
}

#[test]
fn review_mapping_error_argument_cannot_establish_ambiguity_between_incomparable_members() {
    kotlin(
        "class A; class B; class Host { fun pick(a: A): A = a; fun pick(b: B): B = b }; \
         fun test(h: Host) = h.pick(unknown())",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let host = class(ctx, "Host");
            let error = Type::new_error(ctx.db);
            seed(ctx, args[0], error);
            let arg_tys = [InferTy::Resolved(error)];
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &[],
                pass: Pass::Final,
            };
            let lookup = SelectionLookup::at_site(ctx, &request, host).expect("Host class");
            let result = kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                ctx,
                &lookup,
                ArityFallback::Allowed,
            )
            .expect("provisional recovery type");
            assert!(matches!(result, InferTy::Resolved(ty) if ty == a || ty == b));
            assert!(
                ctx.in_progress.diagnostics.is_empty(),
                "argument error is no evidence for overload ambiguity"
            );
            assert_eq!(ctx.in_progress.call_candidates[&expr].len(), 2);
            seed(ctx, args[0], a);
            let arg_tys = [InferTy::Resolved(a)];
            let request = ReceiverCall {
                arg_tys: &arg_tys,
                ..request
            };
            let lookup = SelectionLookup::at_site(ctx, &request, host).expect("Host class");
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Refused,
                ),
                Some(InferTy::Resolved(a)),
            );
            assert!(
                !ctx.in_progress.call_candidates.contains_key(&expr),
                "once uniquely selected, navigation should no longer carry recovery pool"
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_mapping_mixing_named_and_positional_argument_after_reordering_is_rejected() {
    kotlin(
        "class A; class B; class Result; class Host { fun pick(a: A, b: B): Result = Result() }; \
         fun test(h: Host, a: A, b: B) = h.pick(b = b, a)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let host = class(ctx, "Host");
            let result = class(ctx, "Result");
            seed(ctx, args[0], b);
            seed(ctx, args[1], a);
            let arg_tys = [InferTy::Resolved(b), InferTy::Resolved(a)];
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
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Allowed,
                ),
                Some(InferTy::Resolved(result)),
            );
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KMixingNamedAndPositionalArguments
            );
            assert!(ctx.in_progress.reported_calls.contains(&expr));
        },
    );
}

#[test]
fn review_mapping_explicit_witness_precludes_ordinary_overload_despite_more_specific_parameter() {
    kotlin(
        "class A; class Result; class Host { \
         fun pick(a: A): Result = Result(); fun <T> pick(t: T): T = t }; \
         fun test(h: Host, a: A) = h.pick<A>(a)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let host = class(ctx, "Host");
            let Expr::Call { type_args, .. } = &ctx.bwsm.body.exprs[expr] else {
                panic!("generic member invocation");
            };
            let type_args = type_args.clone();
            assert_eq!(type_args.len(), 1);
            seed(ctx, args[0], a);
            let arg_tys = [InferTy::Resolved(a)];
            ctx.record_lowering_facts = true;
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &arg_tys,
                type_args: &type_args,
                pass: Pass::Final,
            };
            let lookup = SelectionLookup::at_site(ctx, &request, host).expect("Host class");
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Refused,
                ),
                Some(InferTy::Resolved(a)),
            );
            assert!(ctx.in_progress.call_resolutions.get(expr).is_some());
            assert!(matches!(ctx.in_progress.method_type_args.get(&expr),
                Some((_, args)) if args == &[a]));
            assert_eq!(ctx.call_arg_targets[&expr], vec![(args[0], a)]);
            assert!(!ctx.in_progress.call_candidates.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_mapping_default_and_vararg_can_both_be_omitted_without_fabricated_targets() {
    kotlin(
        "class A; class B; class Result; class Host { \
         fun pick(a: A = A(), vararg b: B): Result = Result() }; \
         fun test(h: Host) = h.pick()",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let host = class(ctx, "Host");
            let result = class(ctx, "Result");
            assert!(args.is_empty());
            ctx.record_lowering_facts = true;
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &[],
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
            assert!(
                ctx.call_arg_targets.get(&expr).is_none_or(Vec::is_empty),
                "default expressions belong to the declaration, not the call"
            );
            assert!(ctx.in_progress.call_resolutions.get(expr).is_some());
            assert!(!ctx.in_progress.refused_call_candidates.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_mapping_null_literal_to_nonnullable_argument_reports_null_for_nonnull() {
    kotlin(
        "class A; class Result; class Host { fun pick(a: A): Result = Result() }; \
         fun test(h: Host) = h.pick(null)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let host = class(ctx, "Host");
            let result = class(ctx, "Result");
            let nullable = a.or_null(ctx.db);
            seed(ctx, args[0], nullable);
            let arg_tys = [InferTy::Resolved(nullable)];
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
            assert_eq!(
                kotlin_receiver_completion::type_receiver_call::<InferenceWalk>(
                    ctx,
                    &lookup,
                    ArityFallback::Allowed,
                ),
                Some(InferTy::Resolved(result)),
            );
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            let diagnostic = &ctx.in_progress.diagnostics[0];
            assert_eq!(diagnostic.kind, DiagnosticKind::KNullForNonNullType);
            assert_eq!(diagnostic.range, ctx.expr_diagnostic_range(args[0]));
        },
    );
}

#[test]
fn review_mapping_most_specific_subtype_parameter_wins_over_its_supertype() {
    kotlin(
        "open class A; class B : A(); class General; class Specific; class Host { \
         fun pick(a: A): General = General(); fun pick(b: B): Specific = Specific() }; \
         fun test(h: Host, b: B) = h.pick(b)",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let general = class(ctx, "General");
            let specific = class(ctx, "Specific");
            let host = class(ctx, "Host");
            ctx.record_lowering_facts = true;
            for (actual, expected) in [(b, specific), (a, general)] {
                seed(ctx, args[0], actual);
                let arg_tys = [InferTy::Resolved(actual)];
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
                    Some(InferTy::Resolved(expected)),
                    "{actual:?}",
                );
                assert_eq!(ctx.call_arg_targets[&expr], vec![(args[0], actual)]);
                assert!(ctx.in_progress.call_resolutions.get(expr).is_some());
                assert!(!ctx.in_progress.call_candidates.contains_key(&expr));
                assert!(ctx.in_progress.diagnostics.is_empty());
            }
        },
    );
}

#[test]
fn review_mapping_parenthesized_lambda_in_vararg_position_remains_applicable() {
    kotlin(
        "class A; class Result; class Host { fun pick(vararg f: (A) -> A): Result = Result() }; \
         fun test(h: Host) = h.pick({ it }, { it })",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let a = class(ctx, "A");
            let result = class(ctx, "Result");
            let host = class(ctx, "Host");
            let callback = function(ctx, None, &[a], a, Nullability::NotNull);
            assert_eq!(args.len(), 2);
            for &arg in &args {
                seed(ctx, arg, callback);
            }
            ctx.record_lowering_facts = true;
            let arg_tys = [InferTy::Resolved(callback), InferTy::Resolved(callback)];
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
                vec![(args[0], callback), (args[1], callback)]
            );
            assert!(ctx.in_progress.call_resolutions.get(expr).is_some());
            assert!(!ctx.in_progress.reported_calls.contains(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}
