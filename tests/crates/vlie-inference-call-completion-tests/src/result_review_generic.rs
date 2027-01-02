// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Generic result completion, expected-type policy and publication boundaries.

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_call_completion::{
    call_result_completion::{finalize_nested_kotlin_args_against_params, resolve_generic_method},
    invocation_and_lambda_attribution::call_candidates,
};
use vlie_inference_context::{
    InferenceContext,
    context::Expected,
    state::{Applicability, CallCandidates, Candidate, Site},
};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps;
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::setup::{call, class, kotlin, seed};

fn declared<'db>(ctx: &InferenceContext<'db>, name: &str) -> Candidate<'db> {
    let source = ctx.db.lookup_file(ctx.file).expect("fixture file");
    let index = ctx
        .declarations(source)
        .items
        .iter()
        .position(|item| {
            matches!(
                item, vlie_item_tree::Item::Function(f) if f.name.as_str() == name
            )
        })
        .expect("fixture function");
    Candidate::of(
        ctx,
        &ResolvedName::TopLevelFn {
            file: ctx.file,
            item_index: index as u32,
        },
        Site::Declared,
    )
    .expect("source candidate")
}

fn mapped<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    args: &[ExprId<'db>],
) -> Candidate<'db> {
    let CallCandidates::Functions(mut candidates) =
        call_candidates::<InferenceWalk>(ctx, expr, None, name, args, &vec![None; args.len()])
    else {
        panic!("mapped generic candidate")
    };
    assert_eq!(candidates.len(), 1);
    candidates.pop().expect("unique candidate")
}

#[test]
fn cast_context_does_not_override_type_argument_already_in_value_parameter() {
    kotlin(
        "class A; class B; fun <T> id(t: T): T = t; fun test(a: A) = id(a) as B",
        |ctx| {
            let (expr, args) = call(ctx, "id");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let candidate = declared(ctx, "id");
            let owner = candidate.type_params.as_ref().expect("T").owner;
            seed(ctx, args[0], a);
            ctx.kotlin_cast_targets.insert(expr, b);
            ctx.record_lowering_facts = true;
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[InferTy::Resolved(a)],
                &args,
                &[],
                Applicability::Applies,
            );
            assert_eq!(result, Some(InferTy::Resolved(a)));
            assert_eq!(ctx.in_progress.method_type_args[&expr], (owner, vec![a]));
            assert_eq!(ctx.call_arg_targets[&expr], vec![(args[0], a)]);
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert!(!ctx.nested_calls.contains_key(&expr));
        },
    );
}

#[test]
fn cast_context_does_not_infer_type_argument_appearing_only_inside_container_return() {
    kotlin(
        "class A; class Box<T>; fun <T> source(): Box<T> = TODO(); \
         fun test() = source() as Box<A>",
        |ctx| {
            let (expr, args) = call(ctx, "source");
            let a = class(ctx, "A");
            let box_type = class(ctx, "Box");
            let TypeKind::Applied { base, .. } = *box_type.kind(ctx.db) else {
                panic!("Box")
            };
            let target = Type::new(
                ctx.db,
                TypeKind::Applied {
                    base,
                    args: Box::new([TypeArg::Invariant(a)]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            ctx.kotlin_cast_targets.insert(expr, target);
            let candidate = declared(ctx, "source");
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[],
                &args,
                &[],
                Applicability::Applies,
            )
            .expect("generic result");
            let InferTy::Resolved(result) = result else {
                panic!("container result")
            };
            assert!(
                matches!(result.kind(ctx.db), TypeKind::Applied { base: actual, args, .. }
                if *actual == base && matches!(args.as_ref(), [TypeArg::Invariant(ty)] if ty.has_error(ctx.db)))
            );
            assert_ne!(result, target);
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KNoInformationForTypeParameter
            );
            assert!(ctx.in_progress.method_type_args[&expr].1[0].has_error(ctx.db));
        },
    );
}

#[test]
fn cast_context_does_not_infer_two_return_and_independent_parameters() {
    kotlin(
        "class A; fun <T, U> source(): T = TODO(); fun test() = source() as A",
        |ctx| {
            let (expr, args) = call(ctx, "source");
            let a = class(ctx, "A");
            ctx.kotlin_cast_targets.insert(expr, a);
            let candidate = declared(ctx, "source");
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[],
                &args,
                &[],
                Applicability::Applies,
            );
            assert_eq!(result, Some(ctx.error_ty()));
            assert_eq!(ctx.in_progress.diagnostics.len(), 2);
            assert!(
                ctx.in_progress
                    .diagnostics
                    .iter()
                    .all(|d| d.kind == DiagnosticKind::KNoInformationForTypeParameter)
            );
            let names: Vec<_> = ctx
                .in_progress
                .diagnostics
                .iter()
                .map(|d| d.args[0].as_str())
                .collect();
            assert!(names.contains(&"T"));
            assert!(names.contains(&"U"));
            let witnesses = &ctx.in_progress.method_type_args[&expr].1;
            assert_eq!(witnesses.len(), 2);
            assert!(witnesses.iter().all(|ty| ty.has_error(ctx.db)));
        },
    );
}

#[test]
fn cast_context_with_omitted_default_is_not_a_legal_result_only_constraint() {
    kotlin(
        "class A; fun <T> source(i: Int = 0): T = TODO(); fun test() = source() as A",
        |ctx| {
            let (expr, args) = call(ctx, "source");
            let a = class(ctx, "A");
            ctx.kotlin_cast_targets.insert(expr, a);
            let candidate = mapped(ctx, expr, "source", &args);
            let mapping = candidate.kotlin_mapping.as_ref().expect("omitted default");
            assert_eq!(mapping.omitted_defaults, 1);
            assert!(candidate.params.is_empty());
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[],
                &args,
                &[],
                Applicability::Applies,
            );
            assert_eq!(result, Some(ctx.error_ty()));
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KNoInformationForTypeParameter
            );
            assert_eq!(
                ctx.in_progress.diagnostics[0].range,
                ctx.expr_diagnostic_range(expr)
            );
            assert!(ctx.in_progress.method_type_args[&expr].1[0].has_error(ctx.db));
        },
    );
}

#[test]
fn explicit_witness_ignores_conflicting_context_and_cast_target() {
    kotlin(
        "class A; class B; fun <T> source(): T = TODO(); fun test() = source<A>() as B",
        |ctx| {
            let (expr, args) = call(ctx, "source");
            let Expr::Call { type_args, .. } = &ctx.bwsm.body.exprs[expr] else {
                panic!("call")
            };
            let witnesses = type_args.to_vec();
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let candidate = declared(ctx, "source");
            let owner = candidate.type_params.as_ref().expect("T").owner;
            ctx.kotlin_cast_targets.insert(expr, b);
            ctx.push_expected(Expected::Type(InferTy::Resolved(b)));
            let ty = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[],
                &args,
                &witnesses,
                Applicability::Applies,
            );
            ctx.pop_expected();
            assert_eq!(ty, Some(InferTy::Resolved(a)));
            assert_eq!(ctx.in_progress.method_type_args[&expr], (owner, vec![a]));
            assert!(
                ctx.in_progress.diagnostics.is_empty(),
                "the conversion of the result belongs to the enclosing expression"
            );
        },
    );
}

#[test]
fn wrong_explicit_witness_arity_falls_through_to_argument_inference_for_recovery() {
    kotlin(
        "class A; class B; fun <T> id(t: T): T = t; fun test(a: A) = id<B, B>(a)",
        |ctx| {
            let (expr, args) = call(ctx, "id");
            let Expr::Call { type_args, .. } = &ctx.bwsm.body.exprs[expr] else {
                panic!("call")
            };
            let witnesses = type_args.to_vec();
            assert_eq!(witnesses.len(), 2);
            let a = class(ctx, "A");
            seed(ctx, args[0], a);
            let candidate = declared(ctx, "id");
            let owner = candidate.type_params.as_ref().expect("T").owner;
            let resolved = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[InferTy::Resolved(a)],
                &args,
                &witnesses,
                Applicability::NoneApplies,
            );
            assert_eq!(resolved, Some(InferTy::Resolved(a)));
            assert_eq!(ctx.in_progress.method_type_args[&expr], (owner, vec![a]));
            assert!(
                ctx.in_progress.diagnostics.is_empty(),
                "explicit witness count has its own diagnostic owner"
            );
        },
    );
}

#[test]
fn unknown_plain_argument_does_not_discard_independent_generic_solution() {
    kotlin(
        "class A; fun <T, U> select(a: T, b: U): T = a; fun test(a: A) = select(a, missing())",
        |ctx| {
            let (expr, args) = call(ctx, "select");
            let a = class(ctx, "A");
            let error = Type::new_error(ctx.db);
            seed(ctx, args[0], a);
            seed(ctx, args[1], error);
            let candidate = declared(ctx, "select");
            let owner = candidate.type_params.as_ref().expect("T, U").owner;
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[InferTy::Resolved(a), InferTy::Resolved(error)],
                &args,
                &[],
                Applicability::Applies,
            );
            assert_eq!(result, Some(InferTy::Resolved(a)));
            assert_eq!(
                ctx.in_progress.method_type_args[&expr],
                (owner, vec![a, error])
            );
            assert!(!ctx.nested_calls.contains_key(&expr));
            assert!(!ctx.kotlin_nested_no_information.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn pending_callback_in_nested_call_retains_joint_problem_and_lowering_declaration() {
    kotlin(
        "fun <T> build(cb: (T) -> T): T = TODO(); fun test() = outer(build { it })",
        |ctx| {
            let (expr, args) = call(ctx, "build");
            let lambda = args[0];
            assert!(matches!(ctx.bwsm.body.exprs[lambda], Expr::Lambda { .. }));
            assert!(ctx.in_progress.expr_tys.get(lambda).is_none());
            let selected = mapped(ctx, expr, "build", &args);
            let owner = selected.type_params.as_ref().expect("T").owner;
            ctx.record_lowering_facts = true;
            ctx.call_arguments.insert(expr);
            let error = ctx.error_ty();
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &selected,
                &[error],
                &args,
                &[],
                Applicability::Applies,
            );
            assert!(result.is_some());
            let pending = &ctx.nested_calls[&expr];
            assert_eq!(pending.owner, owner);
            assert_eq!(pending.call, expr);
            assert_eq!(pending.pending, vec![(0, lambda)]);
            assert_eq!(pending.declared_bounds.len(), 1);
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            let fact = &ctx.kotlin_invocations[&expr];
            assert!(fact.awaits_completion);
            assert_eq!(
                fact.signature_parameters.as_ref().expect("formals").len(),
                1
            );
            assert!(!ctx.pcla.committed(expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn reported_partial_call_retains_problem_but_does_not_publish_invocation_fact() {
    kotlin(
        "fun <T> build(cb: (T) -> T): T = TODO(); fun test() = outer(build { it })",
        |ctx| {
            let (expr, args) = call(ctx, "build");
            let lambda = args[0];
            let selected = mapped(ctx, expr, "build", &args);
            ctx.record_lowering_facts = true;
            ctx.call_arguments.insert(expr);
            ctx.in_progress.reported_calls.insert(expr);
            let error = ctx.error_ty();
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &selected,
                &[error],
                &args,
                &[],
                Applicability::NoneApplies,
            );
            assert!(result.is_some());
            assert_eq!(ctx.nested_calls[&expr].pending, vec![(0, lambda)]);
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert!(!ctx.kotlin_invocations.contains_key(&expr));
            assert!(!ctx.call_arg_targets.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn nested_branch_marks_postponed_callback_result_and_waits_for_join_target() {
    kotlin(
        "class A; fun <T> build(cb: () -> T): T = TODO(); \
         fun test(p: Boolean, a: A) = if (p) build { TODO() } else a",
        |ctx| {
            let (expr, args) = call(ctx, "build");
            let lambda = args[0];
            let a = class(ctx, "A");
            let selected = mapped(ctx, expr, "build", &args);
            let owner = selected.type_params.as_ref().expect("T").owner;
            ctx.kotlin_branch_results.insert(expr);
            ctx.record_lowering_facts = true;
            let error = ctx.error_ty();
            let resolved = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &selected,
                &[error],
                &args,
                &[],
                Applicability::Applies,
            );
            assert!(resolved.is_some());
            assert!(ctx.postponed_branch_results.contains(&expr));
            assert!(ctx.nested_calls.contains_key(&expr));
            assert_eq!(ctx.nested_calls[&expr].pending, vec![(0, lambda)]);
            assert!(ctx.kotlin_invocations[&expr].awaits_completion);
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert!(finalize_nested_kotlin_args_against_params::<InferenceWalk>(
                ctx,
                &[a],
                false,
                &[expr],
            ));
            assert_eq!(ctx.expr_ty(expr), InferTy::Resolved(a));
            assert_eq!(ctx.in_progress.method_type_args[&expr], (owner, vec![a]));
            assert!(!ctx.nested_calls.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn explicit_receiver_call_prevents_auto_partial_completion_of_return_only_type() {
    kotlin(
        "class A; fun <T> make(): T = TODO(); fun test() = outer(make())",
        |ctx| {
            let (expr, args) = call(ctx, "make");
            let selected = declared(ctx, "make");
            ctx.call_arguments.insert(expr);
            ctx.call_receivers.insert(expr);
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &selected,
                &[],
                &args,
                &[],
                Applicability::Applies,
            );
            assert_eq!(result, Some(ctx.error_ty()));
            assert!(!ctx.nested_calls.contains_key(&expr));
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KNoInformationForTypeParameter
            );
            assert!(ctx.in_progress.method_type_args[&expr].1[0].has_error(ctx.db));
        },
    );
}

#[test]
fn proper_expected_target_finishes_nested_call_immediately_even_marked_argument() {
    kotlin(
        "class A; fun <T> make(): T = TODO(); fun test() = outer(make())",
        |ctx| {
            let (expr, args) = call(ctx, "make");
            let a = class(ctx, "A");
            let selected = declared(ctx, "make");
            let owner = selected.type_params.as_ref().expect("T").owner;
            ctx.call_arguments.insert(expr);
            ctx.push_expected(Expected::Type(InferTy::Resolved(a)));
            ctx.record_lowering_facts = true;
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &selected,
                &[],
                &args,
                &[],
                Applicability::Applies,
            );
            ctx.pop_expected();
            assert_eq!(result, Some(InferTy::Resolved(a)));
            assert!(!ctx.nested_calls.contains_key(&expr));
            assert_eq!(ctx.in_progress.method_type_args[&expr], (owner, vec![a]));
            assert!(!ctx.kotlin_invocations[&expr].awaits_completion);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn generic_outer_call_infers_nested_return_from_informed_sibling_argument() {
    kotlin(
        "class A; fun <U> make(): U = TODO(); fun <T> combine(x: T, y: T): T = x; \
         fun test(a: A) = combine(make(), a)",
        |ctx| {
            let (outer, args) = call(ctx, "combine");
            let (inner, inner_args) = call(ctx, "make");
            let a = class(ctx, "A");
            assert_eq!(args[0], inner);
            let factory = declared(ctx, "make");
            let factory_owner = factory.type_params.as_ref().expect("U").owner;
            ctx.call_arguments.insert(inner);
            let partial = resolve_generic_method::<InferenceWalk>(
                ctx,
                inner,
                &factory,
                &[],
                &inner_args,
                &[],
                Applicability::Applies,
            )
            .expect("partial return");
            assert_eq!(ctx.nested_calls[&inner].owner, factory_owner);
            assert!(!ctx.in_progress.method_type_args.contains_key(&inner));
            assert_eq!(ctx.kotlin_nested_no_information[&inner].len(), 1);
            ctx.in_progress.record_expr(inner, partial.clone());
            seed(ctx, args[1], a);
            let candidate = declared(ctx, "combine");
            let outer_owner = candidate.type_params.as_ref().expect("T").owner;
            ctx.record_lowering_facts = true;
            let complete = resolve_generic_method::<InferenceWalk>(
                ctx,
                outer,
                &candidate,
                &[partial, InferTy::Resolved(a)],
                &args,
                &[],
                Applicability::Applies,
            );
            assert_eq!(complete, Some(InferTy::Resolved(a)));
            assert_eq!(ctx.expr_ty(inner), InferTy::Resolved(a));
            assert_eq!(
                ctx.in_progress.method_type_args[&inner],
                (factory_owner, vec![a])
            );
            assert_eq!(
                ctx.in_progress.method_type_args[&outer],
                (outer_owner, vec![a])
            );
            assert_eq!(ctx.call_arg_targets[&outer], vec![(inner, a), (args[1], a)]);
            assert!(!ctx.kotlin_invocations[&outer].awaits_completion);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn inferred_nullable_parameter_preserves_non_nullable_type_argument_and_nullable_target() {
    kotlin(
        "class A; fun <T> require(value: T?): T = value!!; fun test(a: A?) = require(a)",
        |ctx| {
            let (expr, args) = call(ctx, "require");
            let a = class(ctx, "A");
            let nullable = a.or_null(ctx.db);
            seed(ctx, args[0], nullable);
            let candidate = declared(ctx, "require");
            let owner = candidate.type_params.as_ref().expect("T").owner;
            assert_eq!(
                candidate.params[0].nullability(ctx.db),
                Nullability::Nullable
            );
            ctx.record_lowering_facts = true;
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[InferTy::Resolved(nullable)],
                &args,
                &[],
                Applicability::Applies,
            );
            assert_eq!(result, Some(InferTy::Resolved(a)));
            assert_eq!(ctx.in_progress.method_type_args[&expr], (owner, vec![a]));
            assert_eq!(ctx.call_arg_targets[&expr], vec![(args[0], nullable)]);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn partial_call_retains_informed_argument_while_return_type_waits_for_outer_target() {
    kotlin(
        "class A; class B; fun <T, U> convert(value: T): U = TODO(); \
         fun test(a: A) = accept(convert(a))",
        |ctx| {
            let (expr, args) = call(ctx, "convert");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            seed(ctx, args[0], a);
            let candidate = declared(ctx, "convert");
            let owner = candidate.type_params.as_ref().expect("T, U").owner;
            ctx.call_arguments.insert(expr);
            ctx.record_lowering_facts = true;
            let partial = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[InferTy::Resolved(a)],
                &args,
                &[],
                Applicability::Applies,
            )
            .expect("partial result");
            assert_eq!(partial, ctx.error_ty());
            let missing = &ctx.kotlin_nested_no_information[&expr];
            assert_eq!(missing.len(), 1);
            assert_eq!(missing[0].0, 1);
            assert_eq!(missing[0].1.as_str(), "U");
            assert_eq!(ctx.nested_calls[&expr].pairs.len(), 1);
            assert!(ctx.kotlin_invocations[&expr].awaits_completion);
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert!(finalize_nested_kotlin_args_against_params::<InferenceWalk>(
                ctx,
                &[b],
                false,
                &[expr],
            ));
            assert_eq!(ctx.expr_ty(expr), InferTy::Resolved(b));
            assert_eq!(ctx.in_progress.method_type_args[&expr], (owner, vec![a, b]));
            assert!(!ctx.nested_calls.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}
