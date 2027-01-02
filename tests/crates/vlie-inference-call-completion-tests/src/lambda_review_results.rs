// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_call_completion::{call_result_completion, invocation_and_lambda_attribution};
use vlie_inference_constraints::{Bound, BoundSource};
use vlie_inference_context::{
    InferenceContext,
    context::{Expected, LambdaFrame},
    state::NestedCall,
};
use vlie_inference_flow_attribution::smart_cast_invalidation::begin_lambda_body;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, InferVarFlavour, Nullability, Type, TypeKind};

use crate::setup::{call, class, kotlin, owner, seed};

pub(super) fn open_call<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> NestedCall<'db> {
    let owner = owner(ctx);
    NestedCall {
        call: expr,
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

#[test]
fn review_lambda_bare_return_completes_nested_normal_tail_to_unit() {
    kotlin(
        "fun test(b: Boolean) = f label@ { if (b) return@label; make() }",
        |ctx| {
            let lambda = call(ctx, "f").1[0];
            let (tail, _) = call(ctx, "make");
            let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
                panic!("lambda")
            };
            let unit = ctx.unit_type();
            let error = Type::new_error(ctx.db);
            seed(ctx, tail, error);
            seed(ctx, body, error);
            let nested = open_call(ctx, tail);
            let owner = nested.owner;
            ctx.nested_calls.insert(tail, nested);
            begin_lambda_body(ctx, lambda, body, None, Expected::Unknown);
            let frame = ctx.lambda_return_frames.last_mut().expect("frame");
            frame.returns.push((None, InferTy::Resolved(unit)));
            let result = invocation_and_lambda_attribution::finish_lambda_body::<InferenceWalk>(
                ctx,
                lambda,
                InferTy::Resolved(error),
            );
            assert_eq!(result, InferTy::Resolved(unit));
            assert_eq!(ctx.expr_ty(tail), InferTy::Resolved(unit));
            assert_eq!(ctx.in_progress.method_type_args[&tail], (owner, vec![unit]));
            assert!(!ctx.nested_calls.contains_key(&tail));
            assert!(!ctx.kotlin_joined_lambda_results.contains_key(&lambda));
            assert!(ctx.lambda_return_frames.is_empty());
            assert!(ctx.lambda_value_exits[&lambda].returns.is_empty());
            assert_eq!(ctx.lambda_value_exits[&lambda].tails, vec![tail]);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn review_lambda_builder_unit_upper_bound_completes_nested_tail_before_fixing_variable() {
    kotlin("fun test() = f { make() }", |ctx| {
        let (outer, args) = call(ctx, "f");
        let lambda = args[0];
        let (tail, _) = call(ctx, "make");
        let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
            panic!("lambda")
        };
        let unit = ctx.unit_type();
        let variable = ctx.pcla.variable(outer, 0);
        let ret = Type::new(
            ctx.db,
            TypeKind::InferVar {
                id: variable,
                flavour: InferVarFlavour::BuilderReceiver,
            },
            Nullability::NotNull,
        );
        assert!(ctx.pcla.record(
            ctx.db,
            variable,
            Bound::upper(unit, BoundSource::Receiver),
            tail
        ));
        assert!(ctx.pcla.has_unit_upper_bound(ctx.db, variable));
        let error = Type::new_error(ctx.db);
        seed(ctx, tail, error);
        seed(ctx, body, error);
        let nested = open_call(ctx, tail);
        let owner = nested.owner;
        ctx.nested_calls.insert(tail, nested);
        begin_lambda_body(
            ctx,
            lambda,
            body,
            None,
            Expected::Type(InferTy::Resolved(ret)),
        );
        let result = invocation_and_lambda_attribution::finish_lambda_body::<InferenceWalk>(
            ctx,
            lambda,
            InferTy::Resolved(error),
        );
        assert_eq!(result, InferTy::Resolved(unit));
        assert_eq!(ctx.expr_ty(tail), InferTy::Resolved(unit));
        assert_eq!(ctx.in_progress.method_type_args[&tail], (owner, vec![unit]));
        assert!(!ctx.nested_calls.contains_key(&tail));
        assert_eq!(ctx.pcla.substitute_fixed(ctx.db, ret), ret);
        assert!(!ctx.kotlin_joined_lambda_results.contains_key(&lambda));
        assert_eq!(
            ctx.lambda_value_exits[&lambda].frame_target,
            Some(InferTy::Resolved(ret))
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
    });
}

#[test]
fn review_lambda_nullable_builder_unit_target_retains_open_nested_result() {
    kotlin("fun test() = f { make() }", |ctx| {
        let (outer, args) = call(ctx, "f");
        let lambda = args[0];
        let (tail, _) = call(ctx, "make");
        let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
            panic!("lambda")
        };
        let unit = ctx.unit_type();
        let variable = ctx.pcla.variable(outer, 0);
        let ret = Type::new(
            ctx.db,
            TypeKind::InferVar {
                id: variable,
                flavour: InferVarFlavour::BuilderReceiver,
            },
            Nullability::Nullable,
        );
        assert!(ctx.pcla.record(
            ctx.db,
            variable,
            Bound::upper(unit, BoundSource::Receiver),
            tail
        ));
        let error = Type::new_error(ctx.db);
        seed(ctx, tail, error);
        seed(ctx, body, error);
        ctx.nested_calls.insert(tail, open_call(ctx, tail));
        begin_lambda_body(
            ctx,
            lambda,
            body,
            None,
            Expected::Type(InferTy::Resolved(ret)),
        );
        let result = invocation_and_lambda_attribution::finish_lambda_body::<InferenceWalk>(
            ctx,
            lambda,
            InferTy::Resolved(error),
        );
        assert_eq!(result, InferTy::Resolved(error));
        assert!(ctx.nested_calls.contains_key(&tail));
        assert!(!ctx.in_progress.method_type_args.contains_key(&tail));
        assert_eq!(ctx.kotlin_joined_lambda_results[&lambda], vec![Some(tail)]);
        assert_eq!(
            ctx.lambda_value_exits[&lambda].frame_target,
            Some(InferTy::Resolved(ret))
        );
        assert_eq!(ctx.pcla.substitute_fixed(ctx.db, ret), ret);
    });
}

#[test]
fn review_lambda_sam_argument_records_complete_results_for_joint_solve() {
    kotlin(
        "class A; fun interface Sink { fun get(): A }; fun test(a: A) = f { a }",
        |ctx| {
            let lambda = call(ctx, "f").1[0];
            let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
                panic!("lambda")
            };
            let Expr::Block {
                tail: Some(tail), ..
            } = ctx.bwsm.body.exprs[body]
            else {
                panic!("normal tail")
            };
            let target = class(ctx, "Sink");
            let a = class(ctx, "A");
            seed(ctx, tail, a);
            seed(ctx, body, a);
            ctx.lambda_frames
                .push((lambda, LambdaFrame::Sam { target, ret: a }));
            ctx.call_arguments.insert(lambda);
            begin_lambda_body(
                ctx,
                lambda,
                body,
                None,
                Expected::Type(InferTy::Resolved(a)),
            );
            assert_eq!(
                invocation_and_lambda_attribution::finish_lambda_body::<InferenceWalk>(
                    ctx,
                    lambda,
                    InferTy::Resolved(a),
                ),
                InferTy::Resolved(a),
            );
            assert_eq!(ctx.kotlin_joined_lambda_results[&lambda], vec![Some(tail)]);
            let exits = &ctx.lambda_value_exits[&lambda];
            assert_eq!(exits.tails, vec![tail]);
            assert!(exits.returns.is_empty());
            assert_eq!(exits.frame_target, Some(InferTy::Resolved(a)));
            assert!(ctx.nested_calls.is_empty());
            assert!(ctx.lambda_return_frames.is_empty());
        },
    );
}

#[test]
fn review_lambda_sam_frame_without_call_argument_does_not_record_joint_result() {
    kotlin(
        "class A; fun interface Sink { fun get(): A }; fun test(a: A) = f { a }",
        |ctx| {
            let lambda = call(ctx, "f").1[0];
            let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
                panic!("lambda")
            };
            let Expr::Block {
                tail: Some(tail), ..
            } = ctx.bwsm.body.exprs[body]
            else {
                panic!("normal tail")
            };
            let a = class(ctx, "A");
            let target = class(ctx, "Sink");
            seed(ctx, tail, a);
            seed(ctx, body, a);
            ctx.lambda_frames
                .push((lambda, LambdaFrame::Sam { target, ret: a }));
            ctx.call_arguments.remove(&lambda);
            begin_lambda_body(
                ctx,
                lambda,
                body,
                None,
                Expected::Type(InferTy::Resolved(a)),
            );
            assert_eq!(
                invocation_and_lambda_attribution::finish_lambda_body::<InferenceWalk>(
                    ctx,
                    lambda,
                    InferTy::Resolved(a),
                ),
                InferTy::Resolved(a),
            );
            assert!(!ctx.kotlin_joined_lambda_results.contains_key(&lambda));
            assert_eq!(ctx.lambda_value_exits[&lambda].tails, vec![tail]);
            assert!(ctx.nested_calls.is_empty());
        },
    );
}

#[test]
fn review_lambda_incomplete_branch_result_keeps_leaf_constraint_until_outer_completion() {
    kotlin(
        "class A; fun test(b: Boolean, a: A) = f { if (b) make() else a }",
        |ctx| {
            let lambda = call(ctx, "f").1[0];
            let (make, _) = call(ctx, "make");
            let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
                panic!("lambda")
            };
            let Expr::Block {
                tail: Some(branch), ..
            } = ctx.bwsm.body.exprs[body]
            else {
                panic!("branch tail")
            };
            let Expr::If {
                else_branch: Some(other),
                ..
            } = ctx.bwsm.body.exprs[branch]
            else {
                panic!("condition")
            };
            let a = class(ctx, "A");
            let error = Type::new_error(ctx.db);
            seed(ctx, make, error);
            seed(ctx, other, a);
            seed(ctx, branch, a);
            seed(ctx, body, a);
            ctx.nested_calls.insert(make, open_call(ctx, make));
            begin_lambda_body(ctx, lambda, body, None, Expected::Unknown);
            let result = invocation_and_lambda_attribution::finish_lambda_body::<InferenceWalk>(
                ctx,
                lambda,
                InferTy::Resolved(a),
            );
            assert_eq!(result, InferTy::Resolved(a));
            assert!(ctx.nested_calls.contains_key(&make));
            assert_eq!(
                ctx.kotlin_joined_lambda_results[&lambda],
                vec![Some(branch)]
            );
            assert_eq!(
                ctx.lambda_value_exits[&lambda].tails,
                vec![branch, make, other]
            );
            assert_eq!(ctx.expr_ty(make), InferTy::Resolved(error));
            assert!(!ctx.in_progress.method_type_args.contains_key(&make));
            assert!(
                call_result_completion::finalize_nested_kotlin_args_against_params::<InferenceWalk>(
                    ctx,
                    &[a],
                    false,
                    &[branch],
                )
            );
            assert_eq!(ctx.expr_ty(make), InferTy::Resolved(a));
            assert_eq!(ctx.expr_ty(branch), InferTy::Resolved(a));
            assert!(!ctx.nested_calls.contains_key(&make));
        },
    );
}

#[test]
fn review_lambda_diverging_tail_records_only_incomplete_local_return() {
    kotlin(
        "class A; fun test() = f label@ { return@label make() }",
        |ctx| {
            let lambda = call(ctx, "f").1[0];
            let (make, _) = call(ctx, "make");
            let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
                panic!("lambda")
            };
            let a = class(ctx, "A");
            let error = Type::new_error(ctx.db);
            seed(ctx, make, error);
            ctx.nested_calls.insert(make, open_call(ctx, make));
            begin_lambda_body(ctx, lambda, body, None, Expected::Unknown);
            let return_node = ctx.refinements.freeze_point();
            let frame = ctx.lambda_return_frames.last_mut().expect("frame");
            frame.returns.push((Some(make), InferTy::Resolved(error)));
            frame
                .return_exits
                .push(vlie_inference_context::context::LambdaReturnExit {
                    try_depth: 0,
                    node: return_node,
                    through_finally: false,
                });
            ctx.refinements.end_normal_flow();
            let never = Type::new_never(ctx.db, Nullability::NotNull);
            invocation_and_lambda_attribution::finish_lambda_body::<InferenceWalk>(
                ctx,
                lambda,
                InferTy::Resolved(never),
            );
            assert_eq!(ctx.kotlin_joined_lambda_results[&lambda], vec![Some(make)]);
            assert_eq!(ctx.lambda_value_exits[&lambda].returns, vec![make]);
            assert!(ctx.lambda_value_exits[&lambda].tails.is_empty());
            assert!(ctx.nested_calls.contains_key(&make));
            assert!(ctx.refinements.has_normal_flow());
            assert!(
                call_result_completion::finalize_nested_kotlin_args_against_params::<InferenceWalk>(
                    ctx,
                    &[a],
                    false,
                    &[make],
                )
            );
            assert_eq!(ctx.expr_ty(make), InferTy::Resolved(a));
        },
    );
}

#[test]
fn review_lambda_unstable_member_result_uses_declared_type_only_when_target_accepts_it() {
    for case in ["matching", "narrowed", "unknown", "both_wrong"] {
        kotlin(
            "open class A; class B : A(); class Other; class Host(var value: A); \
             fun test(h: Host) = f { h.value }",
            |ctx| {
                let lambda = call(ctx, "f").1[0];
                let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
                    panic!("lambda")
                };
                let Expr::Block {
                    tail: Some(tail), ..
                } = ctx.bwsm.body.exprs[body]
                else {
                    panic!("lambda tail")
                };
                let a = class(ctx, "A");
                let b = class(ctx, "B");
                let other = class(ctx, "Other");
                seed(ctx, tail, b);
                seed(ctx, body, b);
                ctx.in_progress.unstable_smartcasts.insert(
                    tail,
                    vlie_inference_context::context::UnstableSmartcast {
                        declared: a,
                        report: vlie_diagnostics::Diagnostic::new(
                            vlie_diagnostics::DiagnosticKind::KUnsafeCall,
                            ctx.expr_range(tail),
                        ),
                    },
                );
                let target = match case {
                    "matching" => Expected::Type(InferTy::Resolved(a)),
                    "narrowed" => Expected::Type(InferTy::Resolved(b)),
                    "both_wrong" => Expected::Type(InferTy::Resolved(other)),
                    _ => Expected::Unknown,
                };
                begin_lambda_body(ctx, lambda, body, None, target);
                let result = invocation_and_lambda_attribution::finish_lambda_body::<InferenceWalk>(
                    ctx,
                    lambda,
                    InferTy::Resolved(b),
                );
                let expected = if case == "narrowed" { b } else { a };
                assert_eq!(result, InferTy::Resolved(expected), "{case}");
                assert_eq!(ctx.expr_ty(tail), InferTy::Resolved(expected), "{case}");
                assert_eq!(
                    ctx.expr_ty(body),
                    InferTy::Resolved(if case == "unknown" { a } else { b }),
                    "{case}"
                );
                assert_eq!(
                    ctx.in_progress.unstable_smartcasts.contains_key(&tail),
                    case == "narrowed",
                    "{case}"
                );
                assert_eq!(
                    ctx.in_progress.unstable_type_tests.contains_key(&tail),
                    case == "unknown",
                    "{case}"
                );
                assert!(ctx.in_progress.diagnostics.is_empty(), "{case}");
            },
        );
    }
}

#[test]
fn review_lambda_local_numeric_return_uses_its_standalone_default_instead_of_target() {
    use vlie_type_model::PrimitiveType;
    for (source, literal, primitive) in [
        (
            "fun test() = f label@ { return@label 1 }",
            InferTy::IntLiteral,
            PrimitiveType::Int,
        ),
        (
            "fun test() = f label@ { return@label 1L }",
            InferTy::LongLiteral,
            PrimitiveType::Long,
        ),
        (
            "fun test() = f label@ { return@label 1.0f }",
            InferTy::FloatLiteral,
            PrimitiveType::Float,
        ),
        (
            "fun test() = f label@ { return@label 1.0 }",
            InferTy::DoubleLiteral,
            PrimitiveType::Double,
        ),
    ] {
        kotlin(source, |ctx| {
            let lambda = call(ctx, "f").1[0];
            let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
                panic!("lambda")
            };
            let returned = ctx
                .bwsm
                .body
                .exprs
                .iter()
                .find_map(|(_, expr)| match expr {
                    Expr::Return {
                        value: Some(value), ..
                    } => Some(*value),
                    _ => None,
                })
                .expect("return value");
            let expected = ctx.value_type(PrimitiveType::Byte);
            let default = ctx.value_type(primitive);
            ctx.in_progress.record_expr(returned, literal.clone());
            begin_lambda_body(
                ctx,
                lambda,
                body,
                None,
                Expected::Type(InferTy::Resolved(expected)),
            );
            ctx.lambda_return_frames
                .last_mut()
                .expect("frame")
                .returns
                .push((Some(returned), literal.clone()));
            ctx.refinements.end_normal_flow();
            let never = Type::new_never(ctx.db, Nullability::NotNull);
            assert_eq!(
                invocation_and_lambda_attribution::finish_lambda_body::<InferenceWalk>(
                    ctx,
                    lambda,
                    InferTy::Resolved(never),
                ),
                InferTy::Resolved(default),
                "{source}",
            );
            let exits = &ctx.lambda_value_exits[&lambda];
            assert_eq!(exits.returns, vec![returned], "{source}");
            assert!(exits.tails.is_empty(), "{source}");
            assert_eq!(
                exits.frame_target,
                Some(InferTy::Resolved(expected)),
                "{source}"
            );
            assert!(
                !ctx.kotlin_joined_lambda_results.contains_key(&lambda),
                "{source}"
            );
            assert!(ctx.lambda_return_frames.is_empty(), "{source}");
        });
    }
}
