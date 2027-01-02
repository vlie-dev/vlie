// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Candidate completion and publication of postponed body constraints.

use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::ExprId;
use vlie_inference_call_completion::{
    call_result_completion::{record_lambda_return_postponed_bindings, resolve_generic_method},
    invocation_and_lambda_attribution::call_candidates,
};
use vlie_inference_constraints::{Bound, BoundKind, BoundSource};
use vlie_inference_context::{
    InferenceContext,
    context::{DeferredAssignability, DeferredAssignabilityKind, Expected},
    pcla::defer_check,
    state::{Applicability, CallCandidates, Candidate},
};
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, InferVarFlavour, InferVarId, Nullability, Type, TypeKind};

use crate::setup::{call, class, function, kotlin, seed};

fn candidate<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    args: &[ExprId<'db>],
) -> Candidate<'db> {
    let CallCandidates::Functions(mut candidates) =
        call_candidates::<InferenceWalk>(ctx, expr, None, name, args, &vec![None; args.len()])
    else {
        panic!("source function candidate");
    };
    assert_eq!(candidates.len(), 1);
    candidates.pop().expect("unique source function")
}

fn variable<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    index: u16,
) -> (InferVarId, Type<'db>) {
    let id = ctx.pcla.variable(call, index);
    let variable = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    (id, variable)
}

#[test]
fn pcla_inner_call_commits_related_parameter_and_outer_call_fixes_component() {
    kotlin(
        "class A; fun <T> wrap(f: () -> T): T = TODO(); fun <R> id(x: R): R = x; \
         fun test() = wrap { id(input()) }",
        |ctx| {
            let (outer, outer_args) = call(ctx, "wrap");
            let (inner, inner_args) = call(ctx, "id");
            let (outer_id, outer_variable) = variable(ctx, outer, 0);
            let (inner_id, inner_variable) = variable(ctx, inner, 0);
            let a = class(ctx, "A");
            assert!(ctx.pcla.record(
                ctx.db,
                outer_id,
                Bound::lower(a, BoundSource::Receiver),
                inner_args[0],
            ));
            seed(ctx, inner_args[0], outer_variable);
            let id = candidate(ctx, inner, "id", &inner_args);
            let inner_owner = id.type_params.as_ref().expect("R").owner;
            let resolved = resolve_generic_method::<InferenceWalk>(
                ctx,
                inner,
                &id,
                &[InferTy::Resolved(outer_variable)],
                &inner_args,
                &[],
                Applicability::Applies,
            );
            assert_eq!(resolved, Some(InferTy::Resolved(inner_variable)));
            assert!(ctx.pcla.committed(inner));
            assert!(ctx.pcla.related_to_other_call(ctx.db, inner_id));
            assert_eq!(
                ctx.pcla.substitute_fixed(ctx.db, inner_variable),
                inner_variable
            );
            assert_eq!(
                ctx.pcla.substitute_fixed(ctx.db, outer_variable),
                outer_variable
            );
            assert_eq!(
                ctx.in_progress.method_type_args[&inner],
                (inner_owner, vec![inner_variable]),
            );
            assert!(ctx.in_progress.diagnostics.is_empty());

            seed(ctx, inner, inner_variable);
            let lambda = outer_args[0];
            let lambda_ty = function(ctx, None, &[], inner_variable, Nullability::NotNull);
            seed(ctx, lambda, lambda_ty);
            record_lambda_return_postponed_bindings::<InferenceWalk>(
                ctx,
                lambda,
                outer_variable,
                inner_variable,
            );
            let wrapper = candidate(ctx, outer, "wrap", &outer_args);
            let wrapper_owner = wrapper.type_params.as_ref().expect("T").owner;
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                outer,
                &wrapper,
                &[InferTy::Resolved(lambda_ty)],
                &outer_args,
                &[],
                Applicability::Applies,
            );
            assert_eq!(result, Some(InferTy::Resolved(a)));
            assert_eq!(
                ctx.in_progress.method_type_args[&outer],
                (wrapper_owner, vec![a])
            );
            assert_eq!(ctx.pcla.substitute_fixed(ctx.db, inner_variable), a);
            assert_eq!(ctx.pcla.substitute_fixed(ctx.db, outer_variable), a);
            assert!(!ctx.pcla.committed(outer));
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert!(!ctx.nested_calls.contains_key(&outer));
        },
    );
}

#[test]
fn pcla_expected_outer_variable_commits_result_without_outer_variable_argument() {
    kotlin(
        "class A; fun <T> source(): T = TODO(); fun test() = wrap { var x = input(); x = source(); finish() }",
        |ctx| {
            let (outer, _) = call(ctx, "wrap");
            let (inner, args) = call(ctx, "source");
            let (outer_id, outer_variable) = variable(ctx, outer, 0);
            let (inner_id, inner_variable) = variable(ctx, inner, 0);
            let a = class(ctx, "A");
            assert!(ctx.pcla.record(
                ctx.db,
                outer_id,
                Bound::lower(a, BoundSource::Receiver),
                inner,
            ));
            let selected = candidate(ctx, inner, "source", &args);
            ctx.push_expected(Expected::Type(InferTy::Resolved(outer_variable)));
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                inner,
                &selected,
                &[],
                &args,
                &[],
                Applicability::Applies,
            );
            ctx.pop_expected();
            let Some(InferTy::Resolved(result_ty)) = result else {
                panic!("resolved result")
            };
            assert_eq!(
                result_ty,
                inner_variable,
                "result {:?}, committed={}, related={}, diagnostics={:?}",
                result_ty.kind(ctx.db),
                ctx.pcla.committed(inner),
                ctx.pcla.related_to_other_call(ctx.db, inner_id),
                ctx.in_progress
                    .diagnostics
                    .iter()
                    .map(|d| d.kind)
                    .collect::<Vec<_>>(),
            );
            assert!(ctx.pcla.committed(inner));
            assert!(ctx.pcla.related_to_other_call(ctx.db, inner_id));
            assert_eq!(
                ctx.pcla.substitute_fixed(ctx.db, inner_variable),
                inner_variable
            );
            assert!(!ctx.nested_calls.contains_key(&inner));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn pcla_committed_call_retains_uninformed_independent_result_parameter() {
    kotlin(
        "fun <X, Y> project(x: X): Y = TODO(); fun test() = wrap { project(input()) }",
        |ctx| {
            let (outer, _) = call(ctx, "wrap");
            let (inner, args) = call(ctx, "project");
            let (_, outer_variable) = variable(ctx, outer, 0);
            let (input_id, input_variable) = variable(ctx, inner, 0);
            let (_, result_variable) = variable(ctx, inner, 1);
            seed(ctx, args[0], outer_variable);
            let selected = candidate(ctx, inner, "project", &args);
            let owner = selected.type_params.as_ref().expect("X, Y").owner;
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                inner,
                &selected,
                &[InferTy::Resolved(outer_variable)],
                &args,
                &[],
                Applicability::Applies,
            );
            assert_eq!(result, Some(InferTy::Resolved(result_variable)));
            assert!(ctx.pcla.committed(inner));
            assert!(ctx.pcla.related_to_other_call(ctx.db, input_id));
            assert_eq!(
                ctx.in_progress.method_type_args[&inner],
                (owner, vec![input_variable, result_variable]),
            );
            assert!(
                ctx.kotlin_nested_no_information[&inner]
                    .iter()
                    .any(|(i, n)| *i == 1 && n.as_str() == "Y")
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn pcla_committed_call_keeps_already_informed_independent_parameter_concrete() {
    kotlin(
        "class A; fun <X, Y> project(x: X, y: Y): Y = y; \
         fun test(a: A) = wrap { project(input(), a) }",
        |ctx| {
            let (outer, _) = call(ctx, "wrap");
            let (inner, args) = call(ctx, "project");
            let (_, outer_variable) = variable(ctx, outer, 0);
            let (_, input_variable) = variable(ctx, inner, 0);
            let a = class(ctx, "A");
            seed(ctx, args[0], outer_variable);
            seed(ctx, args[1], a);
            let selected = candidate(ctx, inner, "project", &args);
            let owner = selected.type_params.as_ref().expect("X, Y").owner;
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                inner,
                &selected,
                &[InferTy::Resolved(outer_variable), InferTy::Resolved(a)],
                &args,
                &[],
                Applicability::Applies,
            );
            assert_eq!(result, Some(InferTy::Resolved(a)));
            assert!(ctx.pcla.committed(inner));
            assert_eq!(
                ctx.in_progress.method_type_args[&inner],
                (owner, vec![input_variable, a]),
            );
            assert!(
                ctx.kotlin_nested_no_information
                    .get(&inner)
                    .is_none_or(|missing| missing.iter().all(|(index, _)| *index != 1))
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn builder_upper_retry_keeps_forward_constraint_and_reports_deferred_assignment() {
    kotlin(
        "class A; class B; fun <T> build(f: () -> T): T = TODO(); \
         fun test(a: A) = build { a }",
        |ctx| {
            let (expr, args) = call(ctx, "build");
            let (id, postponed) = variable(ctx, expr, 0);
            let lambda = args[0];
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let actual = function(ctx, None, &[], a, Nullability::NotNull);
            seed(ctx, lambda, actual);
            assert!(
                ctx.pcla
                    .record(ctx.db, id, Bound::lower(a, BoundSource::Receiver), lambda,)
            );
            assert!(
                ctx.pcla
                    .record(ctx.db, id, Bound::upper(b, BoundSource::Receiver), lambda,)
            );
            let range = ctx.expr_diagnostic_range(lambda);
            defer_check(
                ctx,
                id,
                DeferredAssignability {
                    expr: lambda,
                    actual: postponed,
                    expected: b,
                    kind: DeferredAssignabilityKind::Assignment,
                },
            );
            let selected = candidate(ctx, expr, "build", &args);
            let owner = selected.type_params.as_ref().expect("T").owner;
            let resolved = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &selected,
                &[InferTy::Resolved(actual)],
                &args,
                &[],
                Applicability::Applies,
            );
            assert_eq!(resolved, Some(InferTy::Resolved(a)));
            assert_eq!(ctx.in_progress.method_type_args[&expr], (owner, vec![a]));
            assert!(
                ctx.postponed_assignability
                    .get(&id)
                    .is_none_or(Vec::is_empty),
                "the successful retry replays the check"
            );
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KTypeMismatch
            );
            assert_eq!(ctx.in_progress.diagnostics[0].range, range);
            assert!(
                ctx.pcla
                    .bounds(id)
                    .any(|bnd| bnd.kind == BoundKind::Lower && bnd.ty == a)
            );
        },
    );
}

#[test]
fn builder_upper_retry_preserves_declared_bound_when_forward_constraint_is_invalid() {
    kotlin(
        "class A; class B; class C; fun <T : B> build(f: () -> T): T = TODO(); \
         fun test(a: A) = build { a }",
        |ctx| {
            let (expr, args) = call(ctx, "build");
            let (id, _) = variable(ctx, expr, 0);
            let lambda = args[0];
            let a = class(ctx, "A");
            let c = class(ctx, "C");
            let actual = function(ctx, None, &[], a, Nullability::NotNull);
            seed(ctx, lambda, actual);
            assert!(
                ctx.pcla
                    .record(ctx.db, id, Bound::lower(a, BoundSource::Receiver), lambda,)
            );
            assert!(
                ctx.pcla
                    .record(ctx.db, id, Bound::upper(c, BoundSource::Receiver), lambda,)
            );
            let selected = candidate(ctx, expr, "build", &args);
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &selected,
                &[InferTy::Resolved(actual)],
                &args,
                &[],
                Applicability::Applies,
            );
            assert!(result.is_some(), "failed inference supplies recovery type");
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert!(!ctx.pcla.committed(expr));
            // The retry cannot remove the declaration's bound. Its failure
            // leaves the original mixed upper/lower contradiction in force.
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KIncompatibleInferenceBounds,
            );
        },
    );
}

#[test]
fn reported_generic_call_retains_concrete_result_without_new_inference_reports() {
    kotlin(
        "class A; fun <T> id(t: T): T = t; fun test(a: A) = id(a)",
        |ctx| {
            let (expr, args) = call(ctx, "id");
            let a = class(ctx, "A");
            seed(ctx, args[0], a);
            let selected = candidate(ctx, expr, "id", &args);
            let owner = selected.type_params.as_ref().expect("T").owner;
            ctx.record_lowering_facts = true;
            ctx.in_progress.reported_calls.insert(expr);
            let range = ctx.expr_diagnostic_range(expr);
            ctx.in_progress.diagnostics.push(Diagnostic::new(
                DiagnosticKind::KInapplicableCandidate,
                range,
            ));
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &selected,
                &[InferTy::Resolved(a)],
                &args,
                &[],
                Applicability::NoneApplies,
            );
            assert_eq!(result, Some(InferTy::Resolved(a)));
            assert_eq!(ctx.in_progress.method_type_args[&expr], (owner, vec![a]));
            assert!(!ctx.kotlin_invocations.contains_key(&expr));
            assert!(!ctx.call_arg_targets.contains_key(&expr));
            assert!(!ctx.pcla.committed(expr));
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(ctx.in_progress.diagnostics[0].range, range);
        },
    );
}

#[test]
fn reported_generic_bound_failure_does_not_publish_witness_or_duplicate_report() {
    kotlin(
        "class A; class B; fun <T : A> id(t: T): T = t; fun test(b: B) = id(b)",
        |ctx| {
            let (expr, args) = call(ctx, "id");
            let b = class(ctx, "B");
            seed(ctx, args[0], b);
            let selected = candidate(ctx, expr, "id", &args);
            ctx.in_progress.reported_calls.insert(expr);
            let range = ctx.expr_diagnostic_range(expr);
            ctx.in_progress.diagnostics.push(Diagnostic::new(
                DiagnosticKind::KInapplicableCandidate,
                range,
            ));
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &selected,
                &[InferTy::Resolved(b)],
                &args,
                &[],
                Applicability::NoneApplies,
            );
            assert_eq!(result, Some(InferTy::Resolved(b)));
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert!(!ctx.pcla.committed(expr));
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KInapplicableCandidate
            );
        },
    );
}

#[test]
fn generic_unmapped_extra_argument_is_recovery_not_second_inference_failure() {
    use vlie_inference_overload_applicability::candidate_constraints::CandidateOps;

    kotlin(
        "class A; fun <T> source(): T = TODO(); fun test(a: A) = source(a)",
        |ctx| {
            let (expr, args) = call(ctx, "source");
            let a = class(ctx, "A");
            seed(ctx, args[0], a);
            // The final recovery pass has a selected declaration even when
            // the written call has no arity-compatible candidate.
            let name = vlie_name_resolution::ResolvedName::TopLevelFn {
                file: ctx.file,
                item_index: ctx
                    .declarations(ctx.db.lookup_file(ctx.file).expect("fixture file"))
                    .items
                    .iter()
                    .position(|item| {
                        matches!(
                            item, vlie_item_tree::Item::Function(f) if f.name.as_str() == "source"
                        )
                    })
                    .expect("source declaration") as u32,
            };
            let selected = Candidate::of(ctx, &name, vlie_inference_context::state::Site::Declared)
                .expect("source function");
            assert!(selected.params.is_empty());
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &selected,
                &[InferTy::Resolved(a)],
                &args,
                &[],
                Applicability::NoneApplies,
            );
            assert!(result.is_some());
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert!(!ctx.pcla.committed(expr));
            assert!(!ctx.kotlin_nested_no_information.contains_key(&expr));
        },
    );
}

#[test]
fn annotated_callback_conflicting_bounds_are_kept_as_recovery_without_pcla_commit() {
    kotlin(
        "annotation class Mark; class A; class B; class Box<T>; \
         fun <T> choose(box: Box<T>, block: () -> Box<T>): T = TODO(); \
         fun test(a: Box<A>, b: Box<B>) = choose(a, @Mark { b })",
        |ctx| {
            let (expr, args) = call(ctx, "choose");
            let value = ctx
                .bwsm
                .body
                .unannotated(args[1])
                .expect("annotation target");
            assert_ne!(value, args[1]);
            assert!(matches!(
                ctx.bwsm.body.exprs[value],
                vlie_hir_queries::Expr::Lambda { .. }
            ));
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let box_type = class(ctx, "Box");
            let TypeKind::Applied { base, .. } = *box_type.kind(ctx.db) else {
                panic!("Box")
            };
            let boxed = |ty| {
                Type::new(
                    ctx.db,
                    TypeKind::Applied {
                        base,
                        args: Box::new([vlie_type_model::TypeArg::Invariant(ty)]),
                        outer: None,
                    },
                    Nullability::NotNull,
                )
            };
            let (input, output) = (boxed(a), boxed(b));
            let fn_ty = function(ctx, None, &[], output, Nullability::NotNull);
            seed(ctx, args[0], input);
            seed(ctx, value, fn_ty);
            seed(ctx, args[1], fn_ty);
            let selected = candidate(ctx, expr, "choose", &args);
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &selected,
                &[InferTy::Resolved(input), InferTy::Resolved(fn_ty)],
                &args,
                &[],
                Applicability::NoneApplies,
            );
            assert!(result.is_some());
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert!(!ctx.pcla.committed(expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn annotated_callback_success_publishes_witness_but_uses_recovery_exit() {
    kotlin(
        "annotation class Mark; class A; fun <T> build(cb: () -> T): T = TODO(); \
         fun test(a: A) = build(@Mark { a })",
        |ctx| {
            let (expr, args) = call(ctx, "build");
            let value = ctx
                .bwsm
                .body
                .unannotated(args[0])
                .expect("annotated lambda");
            assert_ne!(value, args[0]);
            let a = class(ctx, "A");
            let fn_ty = function(ctx, None, &[], a, Nullability::NotNull);
            seed(ctx, value, fn_ty);
            seed(ctx, args[0], fn_ty);
            let selected = candidate(ctx, expr, "build", &args);
            let owner = selected.type_params.as_ref().expect("T").owner;
            ctx.record_lowering_facts = true;
            let result = resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &selected,
                &[InferTy::Resolved(fn_ty)],
                &args,
                &[],
                Applicability::Applies,
            );
            assert_eq!(result, Some(InferTy::Resolved(a)));
            assert_eq!(ctx.in_progress.method_type_args[&expr], (owner, vec![a]));
            assert!(!ctx.kotlin_invocations.contains_key(&expr));
            assert!(!ctx.pcla.committed(expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}
