// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_call_completion::{
    branch_join, call_result_completion, invocation_and_lambda_attribution,
    java_invocation_completion, kotlin_call_postponed,
};
use vlie_inference_constraints::{Bound, BoundSource};
use vlie_inference_context::{
    InferenceContext, PostStep, Step,
    context::Expected,
    state::{Applicability, CallCandidates, Candidate, NestedCall},
};
use vlie_inference_flow_attribution::smart_cast_invalidation::begin_lambda_body;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_lookup::call_site::function_invoke_candidate;
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind};

use crate::setup::{binding, call, class, function, kotlin, owner, seed, with_body};

fn nested_identity<'db>(ctx: &InferenceContext<'db>, call: ExprId<'db>) -> NestedCall<'db> {
    let owner = owner(ctx);
    NestedCall {
        call,
        owner,
        declared_bounds: vec![Vec::new()],
        pairs: Vec::new(),
        joined: Vec::new(),
        ret: Type::new(
            ctx.db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::NotNull,
        ),
        throws: Vec::new(),
        exact: Vec::new(),
        recorded: Vec::new(),
        pending: Vec::new(),
    }
}

fn declared_candidate<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    args: &[ExprId<'db>],
    known: &[Option<Type<'db>>],
) -> Candidate<'db> {
    let CallCandidates::Functions(mut candidates) =
        invocation_and_lambda_attribution::call_candidates::<InferenceWalk>(
            ctx, expr, None, name, args, known,
        )
    else {
        panic!("function candidate")
    };
    assert_eq!(candidates.len(), 1);
    candidates.pop().expect("unique candidate")
}

mod branches;
mod callbacks;
mod java_checks;
mod lambdas;

#[test]
fn kotlin_generic_result_reports_no_information_and_accepts_contextual_target() {
    kotlin(
        "class A; fun <T> make(): T = TODO(); fun test() = make()",
        |ctx| {
            let (expr, args) = call(ctx, "make");
            let a = class(ctx, "A");
            let candidate = declared_candidate(ctx, expr, "make", &args, &[]);
            let result = call_result_completion::resolve_generic_method::<InferenceWalk>(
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
            ctx.in_progress.diagnostics.clear();
            ctx.push_expected(Expected::Type(InferTy::Resolved(a)));
            let result = call_result_completion::resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[],
                &args,
                &[],
                Applicability::Applies,
            );
            ctx.pop_expected();
            assert_eq!(result, Some(InferTy::Resolved(a)));
            assert_eq!(ctx.in_progress.method_type_args[&expr].1, vec![a]);
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert!(!ctx.nested_calls.contains_key(&expr));
        },
    );
}

#[test]
fn kotlin_generic_result_uses_cast_target_for_return_only_parameter() {
    kotlin(
        "class A; fun <T> make(): T = TODO(); fun test() = make() as A",
        |ctx| {
            let (expr, args) = call(ctx, "make");
            let a = class(ctx, "A");
            let candidate = declared_candidate(ctx, expr, "make", &args, &[]);
            ctx.kotlin_cast_targets.insert(expr, a);
            let result = call_result_completion::resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[],
                &args,
                &[],
                Applicability::Applies,
            );
            assert_eq!(result, Some(InferTy::Resolved(a)));
            assert_eq!(ctx.in_progress.method_type_args[&expr].1, vec![a]);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn kotlin_generic_result_reports_incompatible_declared_bound_for_inferred_input() {
    kotlin(
        "class A; class B; fun <T : A> id(x: T): T = x; fun test(b: B) = id(b)",
        |ctx| {
            let (expr, args) = call(ctx, "id");
            let b = class(ctx, "B");
            let candidate = declared_candidate(ctx, expr, "id", &args, &[None]);
            seed(ctx, args[0], b);
            let result = call_result_completion::resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[InferTy::Resolved(b)],
                &args,
                &[],
                Applicability::Applies,
            );
            assert_eq!(result, Some(InferTy::Resolved(b)));
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KInferredTypeViolatesBounds
            );
            // An unknown input cannot prove a bound violation.
            ctx.in_progress.diagnostics.clear();
            let error = ctx.error_ty();
            ctx.in_progress.record_expr(args[0], error.clone());
            let unknown_result = call_result_completion::resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                std::slice::from_ref(&error),
                &args,
                &[],
                Applicability::Applies,
            );
            assert_eq!(unknown_result, Some(error));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn non_member_candidate_is_not_attributed_as_receiver_member() {
    kotlin("class A; fun test(a: A) = f(a)", |ctx| {
        let (expr, args) = call(ctx, "f");
        let a = class(ctx, "A");
        let signature = function(ctx, None, &[a], a, Nullability::NotNull);
        let candidate = function_invoke_candidate(ctx, signature, vec![a], a);
        assert_eq!(
            call_result_completion::type_selected_member::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[InferTy::Resolved(a)],
                &args,
                &[],
                None
            ),
            None
        );
        assert!(ctx.in_progress.call_resolutions.get(expr).is_none());
        assert!(ctx.in_progress.diagnostics.is_empty());
    });
}

#[test]
fn generic_callable_reference_reuses_input_shape_without_fixing_return_type() {
    kotlin(
        "class A; class B; fun <T> share(first: T, second: T) {} ; fun test() = share(::first, \
        ::second)",
        |ctx| {
            let (expr, args) = call(ctx, "share");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let first = function(ctx, None, &[a], b, Nullability::NotNull);
            seed(ctx, args[0], first);
            let targets = invocation_and_lambda_attribution::resolve_call_targets::<InferenceWalk>(
                ctx,
                expr,
                None,
                "share",
                &args,
                &[Some(first), None],
            )
            .expect("partially informed callable target");
            assert!(
                matches!(&targets.types[1], Expected::CallbackInputs(inputs) if inputs.receiver.is_none() && inputs.params.as_ref() == [a])
            );
            let mut steps = Vec::new();
            kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                ctx, &mut steps, expr, false,
            );
            assert!(
                matches!(steps.pop(), Some(Step::PushExpected(Expected::CallbackInputs(inputs))) if inputs.params.as_ref() == [a])
            );
            assert!(matches!(steps.pop(), Some(Step::Eval(id)) if id == args[1]));
            assert!(matches!(steps.pop(), Some(Step::PopExpected)));
            assert!(
                matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall { expr: id, resumed: false })) if id == expr)
            );
            assert!(steps.is_empty());
        },
    );
}

#[test]
fn call_result_completion_publishes_only_generic_method_arguments() {
    for (source, generic) in [
        (
            "class A; class B; fun id(a: A): B = B(); fun test(a: A) = id(a)",
            false,
        ),
        (
            "class A; class B; fun <T> id(t: T): T = t; fun test(a: A) = id(a)",
            true,
        ),
    ] {
        kotlin(source, |ctx| {
            let (expr, args) = call(ctx, "id");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            seed(ctx, args[0], a);
            let candidate = declared_candidate(ctx, expr, "id", &args, &[Some(a)]);
            let name = candidate.name.clone();
            let own = candidate.type_params.as_ref().map(|own| own.owner);
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "id",
                args: &args,
                arg_tys: &[InferTy::Resolved(a)],
                type_args: &[],
                pass: Pass::Declared,
            };
            let receiver = call_result_completion::ResultReceiver {
                expr: None,
                inferred: &None,
                resolved: None,
            };
            for selected in [Some(candidate.clone()), None] {
                ctx.in_progress.method_type_args.remove(&expr);
                let result = call_result_completion::infer_call_result::<InferenceWalk>(
                    ctx,
                    &call,
                    &receiver,
                    &name,
                    selected,
                    Applicability::Applies,
                );
                assert_eq!(
                    result,
                    InferTy::Resolved(if generic { a } else { b }),
                    "{source}"
                );
                assert_eq!(
                    ctx.in_progress.method_type_args.get(&expr).cloned(),
                    own.map(|owner| (owner, vec![a])),
                    "{source}",
                );
                assert!(ctx.in_progress.diagnostics.is_empty(), "{source}");
            }
        });
    }
}

#[test]
fn kotlin_incompatible_invariant_arguments_report_inference_bounds() {
    kotlin(
        "class A; class B; class Box<T>; fun <T> same(x: Box<T>, y: Box<T>): T = TODO(); \
         fun test(x: Box<A>, y: Box<B>) = same(x, y)",
        |ctx| {
            let (expr, args) = call(ctx, "same");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let box_type = class(ctx, "Box");
            let TypeKind::Applied { base, .. } = *box_type.kind(ctx.db) else {
                panic!("Box class")
            };
            let boxed = |ty| {
                Type::new(
                    ctx.db,
                    TypeKind::Applied {
                        base,
                        args: Box::new([TypeArg::Invariant(ty)]),
                        outer: None,
                    },
                    Nullability::NotNull,
                )
            };
            let (first, second) = (boxed(a), boxed(b));
            seed(ctx, args[0], first);
            seed(ctx, args[1], second);
            let candidate = declared_candidate(ctx, expr, "same", &args, &[None, None]);
            let result = call_result_completion::resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[InferTy::Resolved(first), InferTy::Resolved(second)],
                &args,
                &[],
                Applicability::Applies,
            );
            assert!(matches!(result, Some(InferTy::Resolved(_))));
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KIncompatibleInferenceBounds
            );
        },
    );
}

#[test]
fn kotlin_explicit_witness_bound_failure_keeps_recovery_without_publication() {
    kotlin(
        "class A; class B; fun <T : A> id(x: T): T = x; fun test(b: B) = id<B>(b)",
        |ctx| {
            let (expr, args) = call(ctx, "id");
            let b = class(ctx, "B");
            let candidate = declared_candidate(ctx, expr, "id", &args, &[None]);
            let Expr::Call { type_args, .. } = &ctx.bwsm.body.exprs[expr] else {
                panic!("call")
            };
            let witnesses = type_args.to_vec();
            seed(ctx, args[0], b);
            let result = call_result_completion::resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[InferTy::Resolved(b)],
                &args,
                &witnesses,
                Applicability::NoneApplies,
            );
            assert_eq!(result, Some(InferTy::Resolved(b)));
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KInferredTypeViolatesBounds
            );
        },
    );
}

#[test]
fn generic_partial_call_keeps_uninformed_type_argument_for_enclosing_target() {
    kotlin(
        "class A; fun <T> make(): T = TODO(); fun test() = outer(make())",
        |ctx| {
            let (expr, args) = call(ctx, "make");
            let a = class(ctx, "A");
            let candidate = declared_candidate(ctx, expr, "make", &args, &[]);
            ctx.call_arguments.insert(expr);
            let result = call_result_completion::resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[],
                &args,
                &[],
                Applicability::Applies,
            );
            assert!(result.is_some());
            assert!(ctx.nested_calls.contains_key(&expr));
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
            assert!(
                call_result_completion::finalize_nested_kotlin_args_against_params::<InferenceWalk>(
                    ctx,
                    &[a],
                    false,
                    &[expr],
                )
            );
            assert_eq!(ctx.expr_ty(expr), InferTy::Resolved(a));
            assert_eq!(ctx.in_progress.method_type_args[&expr].1, vec![a]);
            assert!(!ctx.nested_calls.contains_key(&expr));
        },
    );
}
