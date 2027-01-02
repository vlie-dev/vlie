// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_hir_queries::Expr;
use vlie_inference_call_completion::{
    call_result_completion, invocation_and_lambda_attribution, java_invocation_completion,
    kotlin_call_postponed,
};
use vlie_inference_context::{
    InferenceContext, PostStep, Step,
    context::Expected,
    state::{
        Applicability, CallCandidates, Candidate, Joined, JoinedKind, NestedCall, OwnTypeParams,
    },
};
use vlie_inference_receiver_lookup::call_site::function_invoke_candidate;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

use crate::setup::{call, class, function, kotlin, owner, seed, with_body};

fn generic_candidate<'db>(
    ctx: &InferenceContext<'db>,
    result: Option<Type<'db>>,
) -> Candidate<'db> {
    let owner = owner(ctx);
    let variable = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::Unknown,
    );
    let ret = result.unwrap_or(variable);
    let shape = function(ctx, None, &[variable], ret, Nullability::NotNull);
    let mut candidate = function_invoke_candidate(ctx, shape, vec![variable], ret);
    candidate.method_name = "id".into();
    candidate.type_params = Some(OwnTypeParams {
        owner,
        names: Box::new(["T".into()]),
        bounds: vec![Vec::new()],
        rigid_params: None,
    });
    candidate
}

mod java_generics;

#[test]
fn known_plain_argument_supplies_generic_callback_input() {
    kotlin(
        "class A; fun <T> apply(x: T, f: (T) -> T): T = f(x); fun test(x: A) = apply(x) { it }",
        |ctx| {
            let (expr, args) = call(ctx, "apply");
            let a = class(ctx, "A");
            seed(ctx, args[0], a);
            let CallCandidates::Functions(candidates) =
                invocation_and_lambda_attribution::call_candidates::<InferenceWalk>(
                    ctx,
                    expr,
                    None,
                    "apply",
                    &args,
                    &[Some(a), None],
                )
            else {
                panic!("generic function candidate")
            };
            assert_eq!(candidates.len(), 1);
            let targets = invocation_and_lambda_attribution::resolve_call_targets::<InferenceWalk>(
                ctx,
                expr,
                None,
                "apply",
                &args,
                &[Some(a), None],
            )
            .expect("callback targets");
            assert_eq!(targets.types[0].ty(), Some(&InferTy::Resolved(a)));
            assert!(
                matches!(targets.types[1].ty(), Some(InferTy::Resolved(t)) if matches!(t.kind(ctx.db), TypeKind::Function { receiver: None, params, ret, .. } if params.as_ref() == [a] && *ret == a))
            );
        },
    );
}

#[test]
fn explicit_kotlin_type_argument_is_published_without_inference_from_actual() {
    kotlin(
        "class A; fun <T> id(t: T): T = t; fun test(x: A) = id<A>(x)",
        |ctx| {
            let (expr, args) = call(ctx, "id");
            let a = class(ctx, "A");
            seed(ctx, args[0], a);
            let Expr::Call { type_args, .. } = &ctx.bwsm.body.exprs[expr] else {
                panic!("call")
            };
            let type_args = type_args.to_vec();
            let CallCandidates::Functions(candidates) =
                invocation_and_lambda_attribution::call_candidates::<InferenceWalk>(
                    ctx,
                    expr,
                    None,
                    "id",
                    &args,
                    &[Some(a)],
                )
            else {
                panic!("function candidate")
            };
            let candidate = &candidates[0];
            let owner = candidate
                .type_params
                .as_ref()
                .expect("generic declaration")
                .owner;
            let result = call_result_completion::resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                candidate,
                &[InferTy::Resolved(a)],
                &args,
                &type_args,
                Applicability::Applies,
            );
            assert_eq!(result, Some(InferTy::Resolved(a)));
            assert_eq!(
                ctx.in_progress.method_type_args.get(&expr),
                Some(&(owner, vec![a]))
            );
            assert!(!ctx.nested_calls.contains_key(&expr));
        },
    );
}

#[test]
fn non_generic_candidate_is_not_completed_by_generic_solver() {
    kotlin("class A; fun test(x: A) = f(x)", |ctx| {
        let (expr, args) = call(ctx, "f");
        let a = class(ctx, "A");
        let function = function(ctx, None, &[a], a, Nullability::NotNull);
        let candidate = function_invoke_candidate(ctx, function, vec![a], a);
        assert!(
            call_result_completion::resolve_generic_method::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[InferTy::Resolved(a)],
                &args,
                &[],
                Applicability::Applies
            )
            .is_none()
        );
        assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
        assert!(!ctx.nested_calls.contains_key(&expr));
    });
}

#[test]
fn finalizing_java_lambda_body_clears_only_the_replaced_subtree() {
    with_body(
        "interface F { int apply(int y); } interface G { int apply(long y); } class C { void \
            test(int x) { f(x, y -> { g(y); return 1; }); } }",
        Language::Java,
        |ctx| {
            let (call_expr, args) = call(ctx, "f");
            let (inside, in_args) = call(ctx, "g");
            let lambda = args[1];
            let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
            let first = class(ctx, "F");
            let second = class(ctx, "G");
            for expr in [args[0], inside, in_args[0]] {
                seed(ctx, expr, int);
                ctx.in_progress.call_resolutions.insert(expr, None);
                ctx.inferred_invocations.insert(expr);
                ctx.call_arg_targets.insert(expr, vec![(expr, int)]);
                ctx.intrinsic_signatures.insert(expr, int);
                let range = ctx.expr_range(expr);
                ctx.in_progress
                    .diagnostics
                    .push(vlie_diagnostics::Diagnostic::new(
                        vlie_diagnostics::DiagnosticKind::ArgumentTypeMismatch,
                        range,
                    ));
            }
            ctx.attributed_lambdas.insert(lambda, first);
            java_invocation_completion::check_against_formal::<InferenceWalk>(
                ctx, call_expr, lambda, second, false,
            );
            assert_eq!(ctx.attributed_lambdas.get(&lambda), Some(&second));
            for expr in [inside, in_args[0]] {
                assert!(ctx.in_progress.expr_tys.get(expr).is_none());
                assert!(ctx.in_progress.call_resolutions.get(expr).is_none());
                assert!(!ctx.inferred_invocations.contains(&expr));
                assert!(!ctx.call_arg_targets.contains_key(&expr));
                assert!(!ctx.intrinsic_signatures.contains_key(&expr));
            }
            assert_eq!(ctx.expr_ty(args[0]), InferTy::Resolved(int));
            assert_eq!(ctx.in_progress.call_resolutions.get(args[0]), Some(&None));
            assert!(ctx.inferred_invocations.contains(&args[0]));
            assert_eq!(
                ctx.call_arg_targets.get(&args[0]),
                Some(&vec![(args[0], int)])
            );
            assert_eq!(ctx.intrinsic_signatures.get(&args[0]), Some(&int));
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].range,
                ctx.expr_range(args[0])
            );
        },
    );
}

#[test]
fn kotlin_lambda_body_restores_frame_and_keeps_standalone_result() {
    kotlin("class A; fun test(x: A) { f({ x }) }", |ctx| {
        let (_, args) = call(ctx, "f");
        let lambda = args[0];
        let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
            panic!("lambda")
        };
        let a = class(ctx, "A");
        seed(ctx, body, a);
        let before = ctx.lambda_depth;
        let result = invocation_and_lambda_attribution::infer_lambda_body::<InferenceWalk>(
            ctx, lambda, body,
        );
        assert_eq!(result, InferTy::Resolved(a));
        assert_eq!(ctx.lambda_depth, before);
        assert!(ctx.lambda_return_frames.is_empty());
        assert!(ctx.refinements.has_normal_flow());
        assert!(ctx.lambda_value_exits.contains_key(&lambda));
    });
}

#[test]
fn nested_solution_records_only_present_calls_with_solved_slots() {
    kotlin(
        "class A; fun test() = outer(root(first(), second(), absent()))",
        |ctx| {
            let (_, outer_args) = call(ctx, "outer");
            let (root, args) = call(ctx, "root");
            let a = class(ctx, "A");
            let owner = owner(ctx);
            let variable = Type::new(
                ctx.db,
                TypeKind::TypeParam { owner, index: 0 },
                Nullability::NotNull,
            );
            let nested = |call, ret| NestedCall {
                call,
                owner,
                declared_bounds: vec![Vec::new()],
                pairs: Vec::new(),
                joined: Vec::new(),
                ret,
                throws: Vec::new(),
                exact: Vec::new(),
                recorded: Vec::new(),
                pending: Vec::new(),
            };
            let informed = nested(args[0], variable);
            let uninformed = nested(args[1], a);
            let absent = nested(args[2], variable);
            ctx.nested_calls.insert(args[0], informed.clone());
            ctx.nested_calls.insert(args[1], uninformed.clone());
            ctx.nested_calls.insert(
                root,
                NestedCall {
                    pairs: vec![(a, a); 3],
                    joined: [informed, uninformed, absent]
                        .into_iter()
                        .enumerate()
                        .map(|(pair, nested)| Joined {
                            pair,
                            kind: JoinedKind::Call(Box::new(nested)),
                        })
                        .collect(),
                    ..nested(root, variable)
                },
            );
            call_result_completion::finalize_nested_kotlin_args_against_params::<InferenceWalk>(
                ctx,
                &[],
                false,
                &outer_args,
            );
            assert!(ctx.in_progress.method_type_args.is_empty());
            call_result_completion::finalize_nested_kotlin_args_against_params::<InferenceWalk>(
                ctx,
                &[a],
                false,
                &outer_args,
            );
            for expr in [root, args[0]] {
                assert_eq!(
                    ctx.in_progress.method_type_args.get(&expr),
                    Some(&(owner, vec![a]))
                );
                assert_eq!(ctx.expr_ty(expr), InferTy::Resolved(a));
            }
            for arg in &args[1..] {
                assert!(!ctx.in_progress.method_type_args.contains_key(arg));
                assert!(ctx.in_progress.expr_tys.get(*arg).is_none());
            }
        },
    );
}

#[test]
fn call_receiver_step_schedules_plain_arguments_before_postponed_callbacks() {
    kotlin("class A; fun test(x: A) { missing(x, { x }) }", |ctx| {
        let (expr, args) = call(ctx, "missing");
        let mut steps = Vec::new();
        kotlin_call_postponed::post_call_receiver::<InferenceWalk>(ctx, &mut steps, expr);
        assert!(matches!(
            steps.pop(),
            Some(Step::PushExpected(Expected::Unknown))
        ));
        assert!(matches!(steps.pop(), Some(Step::Eval(id)) if id == args[0]));
        assert!(matches!(steps.pop(), Some(Step::PopExpected)));
        assert!(
            matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall { expr: id, resumed: false })) if id == expr)
        );
        assert!(steps.is_empty());
        let a = class(ctx, "A");
        seed(ctx, args[0], a);
        kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(ctx, &mut steps, expr, true);
        assert!(matches!(
            steps.pop(),
            Some(Step::PushExpected(Expected::Unknown))
        ));
        assert!(matches!(steps.pop(), Some(Step::Eval(id)) if id == args[1]));
        assert!(matches!(steps.pop(), Some(Step::PopExpected)));
        assert!(
            matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall { expr: id, resumed: true })) if id == expr)
        );
        assert!(steps.is_empty());
    });
}

#[test]
fn java_lambda_attribution_checks_sam_arity_then_records_successful_result() {
    with_body(
        "interface F { int apply(int x); } interface G { int apply(); } class C { void test() { \
            f(x -> x, (x, y) -> x, () -> 1, (int x, int y) -> x); } }",
        Language::Java,
        |ctx| {
            let (call_expr, args) = call(ctx, "f");
            let f = class(ctx, "F");
            let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
            let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[args[0]] else {
                panic!("lambda")
            };
            seed(ctx, body, int);
            java_invocation_completion::check_against_formal::<InferenceWalk>(
                ctx, call_expr, args[1], f, false,
            );
            assert!(!ctx.lambda_targets.contains_key(&args[1]));
            assert!(!ctx.attributed_lambdas.contains_key(&args[1]));
            java_invocation_completion::check_against_formal::<InferenceWalk>(
                ctx, call_expr, args[2], f, false,
            );
            assert!(!ctx.attributed_lambdas.contains_key(&args[2]));
            assert!(ctx.in_progress.expr_tys.get(args[2]).is_none());
            assert!(!ctx.lambda_targets.contains_key(&args[2]));
            assert!(!ctx.functional_targets.contains_key(&args[2]));
            java_invocation_completion::check_against_formal::<InferenceWalk>(
                ctx, call_expr, args[3], f, false,
            );
            assert!(!ctx.attributed_lambdas.contains_key(&args[3]));
            assert!(!ctx.lambda_targets.contains_key(&args[3]));
            assert!(!ctx.functional_targets.contains_key(&args[3]));
            let zero = class(ctx, "G");
            let zero_function = function(ctx, None, &[], int, Nullability::NotNull);
            let explicit_function = function(ctx, None, &[int, int], int, Nullability::NotNull);
            let descriptor = function(ctx, None, &[int], int, Nullability::Unknown);
            ctx.record_lowering_facts = true;
            for (lambda, actual) in [(args[2], zero_function), (args[3], explicit_function)] {
                seed(ctx, lambda, actual);
                java_invocation_completion::check_against_formal::<InferenceWalk>(
                    ctx, call_expr, lambda, f, false,
                );
                assert_eq!(ctx.intrinsic_signatures.get(&lambda), Some(&descriptor));
                assert_eq!(ctx.expr_ty(lambda), InferTy::Resolved(actual));
                assert!(!ctx.attributed_lambdas.contains_key(&lambda));
                assert!(!ctx.lambda_targets.contains_key(&lambda));
                assert!(!ctx.functional_targets.contains_key(&lambda));
                assert!(!ctx.sam_conversions.contains_key(&lambda));
            }
            java_invocation_completion::check_against_formal::<InferenceWalk>(
                ctx, call_expr, args[2], zero, false,
            );
            assert!(!ctx.intrinsic_signatures.contains_key(&args[2]));
            assert_eq!(ctx.lambda_targets.get(&args[2]), Some(&int));
            assert_eq!(ctx.functional_targets.get(&args[2]), Some(&zero));
            java_invocation_completion::check_against_formal::<InferenceWalk>(
                ctx, call_expr, args[0], f, false,
            );
            assert_eq!(ctx.attributed_lambdas.get(&args[0]), Some(&f));
            assert_eq!(ctx.lambda_targets.get(&args[0]), Some(&int));
            assert_eq!(ctx.expr_ty(args[0]), InferTy::Resolved(f));
            // Rechecking against unchanged inputs must preserve attribution.
            java_invocation_completion::check_against_formal::<InferenceWalk>(
                ctx, call_expr, args[0], f, false,
            );
            assert_eq!(ctx.expr_ty(body), InferTy::Resolved(int));
        },
    );
}
