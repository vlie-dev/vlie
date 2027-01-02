// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Implicit lambda parameters, scheduling, defaults and statement attribution.

use super::support::{class, expr, int_literal, java, kinds, kt};
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, ExprId, InnerClass, Pat, Stmt};
use vlie_inference_context::context::Expected;
use vlie_inference_context::{InferenceContext, Step};
use vlie_inference_expressions as expressions;
use vlie_test_mocks::inference::PretypedWalk;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

#[test]
fn implicit_parameter_recording_outside_lambda_has_no_capture() {
    kt("fun f() { class Local }", |mut ctx| {
        let local = InnerClass::Local(0);
        assert!(
            expressions::implicit_parameter_class_recording::record_at_class(&mut ctx, local)
                .is_none()
        );
        assert!(!ctx.class_implicit_params.contains_key(&local));
    });
}

#[test]
fn deferred_lambda_attribution_ignores_non_lambda_expression() {
    kt("fun f() = 1", |mut ctx| {
        let id = int_literal(&ctx, 1);
        let original = InferTy::Resolved(ctx.value_type(PrimitiveType::Int));
        ctx.in_progress.record_expr(id, original.clone());
        expressions::lambda_and_constructor_scheduling::infer_lambda_deferred::<PretypedWalk>(
            &mut ctx, id,
        );
        assert_eq!(ctx.recorded_ty(id), original);
        assert!(ctx.in_progress.diagnostics.is_empty());
    });
}

#[test]
fn parameter_default_checks_declared_type_and_restores_expected_frame() {
    kt("fun f(x: Int = 1) {}", |mut ctx| {
        let value = int_literal(&ctx, 1);
        let (pat, binding) = ctx
            .bwsm
            .body
            .pats
            .iter()
            .find_map(|(id, p)| match p {
                Pat::Bind { binding, .. } => Some((id, *binding)),
                _ => None,
            })
            .expect("parameter");
        let int = InferTy::Resolved(ctx.value_type(PrimitiveType::Int));
        let boolean = InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean));
        ctx.push_expected(Expected::Type(boolean.clone()));
        ctx.binding_types.insert(binding, int.clone());
        ctx.in_progress.record_expr(value, int);
        expressions::parameter_default_attribution::infer_param_default::<PretypedWalk>(
            &mut ctx, pat, value,
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
        assert_eq!(ctx.current_expected(), Some(&boolean));
        ctx.in_progress.record_expr(value, boolean.clone());
        expressions::parameter_default_attribution::infer_param_default::<PretypedWalk>(
            &mut ctx, pat, value,
        );
        assert_eq!(kinds(&ctx), vec![DiagnosticKind::KTypeMismatch]);
        assert_eq!(ctx.current_expected(), Some(&boolean));
    });
}

fn conditional_type<'db>(
    ctx: &mut InferenceContext<'db>,
    a: ExprId<'db>,
    a_type: InferTy<'db>,
    b: ExprId<'db>,
    b_type: InferTy<'db>,
) -> InferTy<'db> {
    let id = expr(ctx, |e| matches!(e, Expr::If { .. }));
    ctx.in_progress.record_expr(a, a_type);
    ctx.in_progress.record_expr(b, b_type);
    ctx.refinements.defer_continuation();
    expressions::statement_attribution::post_if_else::<PretypedWalk>(ctx, id, a, b);
    ctx.recorded_ty(id)
}

#[test]
fn java_conditional_numeric_arms_promote_to_common_type() {
    java(
        "class C { int f(boolean b) { return b ? 1 : 2; } }",
        |mut ctx| {
            let a = int_literal(&ctx, 1);
            let b = int_literal(&ctx, 2);
            let int = InferTy::Resolved(ctx.value_type(PrimitiveType::Int));
            let long = InferTy::Resolved(ctx.value_type(PrimitiveType::Long));
            assert_eq!(
                conditional_type(&mut ctx, a, int.clone(), b, long.clone()),
                long
            );
            assert_eq!(
                conditional_type(&mut ctx, a, int.clone(), b, int.clone()),
                int
            );
        },
    );
}

#[test]
fn java_conditional_constant_narrowing_respects_signed_byte_limit() {
    java(
        "class C { int f(boolean b) { return b ? 127 : 128; } }",
        |mut ctx| {
            let a = int_literal(&ctx, 127);
            let b = int_literal(&ctx, 128);
            let byte = InferTy::Resolved(ctx.value_type(PrimitiveType::Byte));
            let int = InferTy::Resolved(ctx.value_type(PrimitiveType::Int));
            assert_eq!(
                conditional_type(&mut ctx, b, byte.clone(), a, int.clone()),
                byte
            );
            assert_eq!(conditional_type(&mut ctx, a, byte, b, int.clone()), int);
        },
    );
}

#[test]
fn declaration_statement_schedules_initializer_before_post_and_carries_declared_type() {
    java("class C { void f() { int x = 1; } }", |mut ctx| {
        let (stmt, initializer) = ctx
            .bwsm
            .body
            .stmts
            .iter()
            .find_map(|(id, s)| match s {
                Stmt::Let {
                    initializer: Some(init),
                    ..
                } => Some((id, *init)),
                _ => None,
            })
            .expect("declaration");
        let mut stack = Vec::new();
        expressions::statement_attribution::eval_stmt_one::<PretypedWalk>(
            &mut ctx, stmt, &mut stack,
        );
        let int = InferTy::Resolved(ctx.value_type(PrimitiveType::Int));
        assert!(matches!(stack.pop(), Some(Step::PushExpected(Expected::Type(ty))) if ty == int));
        assert!(matches!(stack.pop(), Some(Step::Eval(id)) if id == initializer));
        assert!(matches!(stack.pop(), Some(Step::PopExpected)));
        assert!(
            matches!(stack.pop(), Some(Step::Post(vlie_inference_context::PostStep::Let { stmt: id, declared: Some(ty) })) if id == stmt && ty == int)
        );
        assert!(stack.is_empty());
    });
}

#[test]
fn implicit_parameter_recording_captures_typed_parameter_and_dotted_call_candidate() {
    use vlie_hir_queries::{CapturedIt, ImplicitParam, ParameterlessLambda};
    use vlie_inference_context::state::ImplicitIt;
    kt(
        "fun f() { val lambda = { class Local { fun read() = it }; 1 } }",
        |mut ctx| {
            let lambda = expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
            let id = ParameterlessLambda::Own(lambda);
            let local = InnerClass::Local(0);
            let ty = ctx.value_type(PrimitiveType::Int);
            ctx.implicit_its.insert(
                lambda,
                Some(ImplicitIt {
                    lambda: id,
                    ty: Some(ty),
                }),
            );
            assert_eq!(
                expressions::implicit_parameter_class_recording::record_at_class(&mut ctx, local),
                Some(id)
            );
            let captured = &ctx.class_implicit_params[&local];
            assert_eq!(captured.read, ImplicitParam::Typed(ty));
            assert_eq!(
                captured.calls.as_ref(),
                &[CapturedIt::Parameter {
                    param: ImplicitParam::Typed(ty),
                    read: true
                }]
            );
            // Re-attribution can leave the parameter type unsolved without
            // discarding its identity or inventing a declaration.
            ctx.implicit_its.insert(
                lambda,
                Some(ImplicitIt {
                    lambda: id,
                    ty: None,
                }),
            );
            assert_eq!(
                expressions::implicit_parameter_class_recording::record_at_class(&mut ctx, local),
                Some(id)
            );
            let captured = &ctx.class_implicit_params[&local];
            assert_eq!(captured.read, ImplicitParam::Unknown);
            assert_eq!(
                captured.calls.as_ref(),
                &[CapturedIt::Parameter {
                    param: ImplicitParam::Unknown,
                    read: true
                }]
            );
        },
    );
}

#[test]
fn deferred_lambda_binds_solved_input_and_preserves_outer_targets() {
    use expressions::lambda_and_constructor_scheduling::{infer_lambda_deferred, schedule_lambda};
    kt("fun f() { val lambda = { x -> 1 } }", |mut ctx| {
        let id = expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
        let Expr::Lambda {
            params,
            param_types,
            body,
            ..
        } = ctx.bwsm.body.exprs[id].clone()
        else {
            panic!("lambda")
        };
        let Pat::Bind { binding, .. } = ctx.bwsm.body.pats[params[0]] else {
            panic!("parameter")
        };
        let mut stack = Vec::new();
        schedule_lambda::<PretypedWalk>(
            &mut ctx,
            &mut stack,
            id,
            &params,
            &param_types,
            None,
            body,
        );
        assert!(stack.is_empty());
        assert_eq!(ctx.deferred_lambdas.len(), 1);
        assert_eq!(ctx.deferred_lambdas[0].expr_id, id);
        assert!(matches!(
            ctx.binding_types.get(&binding),
            Some(InferTy::Var(_))
        ));
        let parameter = ctx.value_type(PrimitiveType::Boolean);
        let result = ctx.value_type(PrimitiveType::Int);
        let target = Type::new(
            ctx.db,
            TypeKind::Function {
                receiver: None,
                params: vec![parameter].into_boxed_slice(),
                ret: result,
                suspend: false,
            },
            Nullability::NotNull,
        );
        let original = ctx.recorded_ty(id);
        assert!(ctx.table.unify(ctx.db, original, InferTy::Resolved(target)));
        let body_type = InferTy::Resolved(result);
        let literal = int_literal(&ctx, 1);
        ctx.in_progress.record_expr(literal, body_type.clone());
        ctx.in_progress.record_expr(body, body_type);
        let outer = InferTy::Resolved(parameter);
        ctx.push_expected(Expected::Type(outer.clone()));
        ctx.push_return_target(Some(outer.clone()));
        let deferred = ctx.deferred_lambdas.pop().expect("queued lambda");
        ctx.refinements.defer_continuation();
        ctx.refinements.follow_point(deferred.entry);
        infer_lambda_deferred::<PretypedWalk>(&mut ctx, id);
        ctx.refinements.follow_continuation();
        assert_eq!(
            ctx.binding_types.get(&binding),
            Some(&InferTy::Resolved(parameter))
        );
        assert_eq!(ctx.recorded_ty(id), InferTy::Resolved(target));
        assert_eq!(ctx.lambda_targets.get(&id), Some(&result));
        assert_eq!(ctx.current_expected(), Some(&outer));
        assert_eq!(ctx.return_target(), Some(outer));
        assert_eq!(ctx.lambda_depth, 0);
        assert!(ctx.lambda_return_frames.is_empty());
    });
}

#[test]
fn deferred_lambda_wrong_arity_preserves_binding_and_recorded_type() {
    kt("fun f() { val lambda = { x -> 1 } }", |mut ctx| {
        let id = expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
        let Expr::Lambda { params, .. } = &ctx.bwsm.body.exprs[id] else {
            panic!("lambda")
        };
        let Pat::Bind { binding, .. } = ctx.bwsm.body.pats[params[0]] else {
            panic!("parameter")
        };
        let result = ctx.value_type(PrimitiveType::Int);
        let prior = ctx.table.fresh_var();
        ctx.binding_types.insert(binding, prior.clone());
        let target = Type::new(
            ctx.db,
            TypeKind::Function {
                receiver: None,
                params: Box::default(),
                ret: result,
                suspend: false,
            },
            Nullability::NotNull,
        );
        ctx.in_progress.record_expr(id, InferTy::Resolved(target));
        expressions::lambda_and_constructor_scheduling::infer_lambda_deferred::<PretypedWalk>(
            &mut ctx, id,
        );
        assert_eq!(ctx.binding_types.get(&binding), Some(&prior));
        assert_eq!(ctx.recorded_ty(id), InferTy::Resolved(target));
        assert!(ctx.lambda_targets.is_empty());
        assert!(ctx.lambda_return_frames.is_empty());
        assert_eq!(ctx.lambda_depth, 0);
    });
}

#[test]
fn speculative_lambda_receiver_is_restored_on_rejection() {
    use expressions::lambda_and_constructor_scheduling::schedule_lambda;
    use vlie_inference_context::{context::LambdaReceiver, pcla::finish_trial};
    kt(
        "fun f() { val lambda = { 1 } }; class Old; class New",
        |mut ctx| {
            let id = expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
            let Expr::Lambda {
                params,
                param_types,
                body,
                ..
            } = ctx.bwsm.body.exprs[id].clone()
            else {
                panic!("lambda")
            };
            let scope = ctx
                .bwsm
                .scopes
                .lambda_scopes(ctx.bwsm.scopes.scope_of(body))
                .next()
                .expect("lambda scope");
            let old = class(&ctx, "", "Old");
            let new = class(&ctx, "", "New");
            ctx.lambda_receiver_scopes.insert(
                scope,
                LambdaReceiver {
                    lambda: id,
                    ty: old,
                },
            );
            let result = ctx.value_type(PrimitiveType::Int);
            let target = Type::new(
                ctx.db,
                TypeKind::Function {
                    receiver: Some(new),
                    params: Box::default(),
                    ret: result,
                    suspend: false,
                },
                Nullability::NotNull,
            );
            ctx.push_expected(Expected::Type(InferTy::Resolved(target)));
            ctx.pcla.begin_trial();
            schedule_lambda::<PretypedWalk>(
                &mut ctx,
                &mut Vec::new(),
                id,
                &params,
                &param_types,
                None,
                body,
            );
            assert_eq!(ctx.lambda_receiver_scopes[&scope].ty, new);
            finish_trial(&mut ctx, false);
            assert_eq!(ctx.lambda_receiver_scopes[&scope].ty, old);
        },
    );
}
