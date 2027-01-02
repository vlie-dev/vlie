// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn index_and_condition_checks_distinguish_lossy_values_from_wrong_kinds() {
    let (mut fixture, source) = TestDb::single_java("class A { void f() { int x = 1; } }");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let value = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Literal(_)).then_some(id))
        .unwrap();
    let db = ctx.db;
    ctx.record_lowering_facts = true;
    let boolean = Type::new_primitive(db, P::Boolean);
    for (primitive, index, condition) in [
        (P::Byte, None, Some(DiagnosticKind::TypeMismatch)),
        (P::Char, None, Some(DiagnosticKind::TypeMismatch)),
        (P::Int, None, Some(DiagnosticKind::TypeMismatch)),
        (
            P::Long,
            Some(DiagnosticKind::LossyConversion),
            Some(DiagnosticKind::TypeMismatch),
        ),
        (
            P::Double,
            Some(DiagnosticKind::LossyConversion),
            Some(DiagnosticKind::TypeMismatch),
        ),
        (P::Boolean, Some(DiagnosticKind::TypeMismatch), None),
    ] {
        ctx.in_progress
            .record_expr(value, InferTy::Resolved(Type::new_primitive(db, primitive)));
        check_java_index(&mut ctx, value);
        assert_eq!(
            ctx.in_progress
                .diagnostics
                .iter()
                .map(|d| d.kind)
                .collect::<Vec<_>>(),
            index.into_iter().collect::<Vec<_>>(),
            "index {primitive:?}"
        );
        ctx.in_progress.diagnostics.clear();
        check_java_condition(&mut ctx, value);
        assert_eq!(
            ctx.in_progress.assignment_targets.get(&value),
            Some(&boolean)
        );
        assert_eq!(
            ctx.in_progress
                .diagnostics
                .iter()
                .map(|d| d.kind)
                .collect::<Vec<_>>(),
            condition.into_iter().collect::<Vec<_>>(),
            "condition {primitive:?}"
        );
        ctx.in_progress.diagnostics.clear();
    }
    ctx.in_progress
        .record_expr(value, InferTy::Resolved(Type::new_error(db)));
    check_java_index(&mut ctx, value);
    check_java_condition(&mut ctx, value);
    assert!(ctx.in_progress.diagnostics.is_empty());
    ctx.in_progress.assignment_targets.remove(&value);
    ctx.record_lowering_facts = false;
    check_java_condition(&mut ctx, value);
    assert!(!ctx.in_progress.assignment_targets.contains_key(&value));
}

#[test]
fn java_literal_index_and_condition_diagnostics_are_independent() {
    let (mut fixture, source) = TestDb::single_java("class A { void f() { int x = 1; } }");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let id = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Literal(_)).then_some(id))
        .unwrap();
    for (ty, index) in [
        (InferTy::IntLiteral, None),
        (InferTy::LongLiteral, Some(DiagnosticKind::LossyConversion)),
        (InferTy::FloatLiteral, Some(DiagnosticKind::LossyConversion)),
        (
            InferTy::DoubleLiteral,
            Some(DiagnosticKind::LossyConversion),
        ),
    ] {
        ctx.in_progress.record_expr(id, ty.clone());
        check_java_index(&mut ctx, id);
        assert_eq!(
            ctx.in_progress
                .diagnostics
                .iter()
                .map(|d| d.kind)
                .collect::<Vec<_>>(),
            index.into_iter().collect::<Vec<_>>(),
            "index {ty:?}"
        );
        ctx.in_progress.diagnostics.clear();
        check_java_condition(&mut ctx, id);
        assert_eq!(
            ctx.in_progress.diagnostics[0].kind,
            DiagnosticKind::TypeMismatch,
            "condition {ty:?}"
        );
        ctx.in_progress.diagnostics.clear();
    }
}

#[test]
fn assert_message_runs_under_failure_fact_and_continuation_under_success_fact() {
    use vlie_inference_context::expression_walk::{PostStep, Step};
    use vlie_inference_flow_facts::{NarrowTarget, Narrowing};
    use vlie_inference_operand_attribution::numeric_and_condition_attribution::post_assert_condition;
    let (mut fixture, source) = TestDb::single_java(
        "class A { void use(A value) { assert value != null : value; assert value != null; } }",
    );
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let asserts: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Assert { condition, message } => Some((id, *condition, *message)),
            _ => None,
        })
        .collect();
    assert_eq!(asserts.len(), 2);
    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == "value").then_some(id))
        .unwrap();
    let target = NarrowTarget::Local(binding);
    let boolean = InferTy::Resolved(ctx.value_type(P::Boolean));
    for (id, condition, message) in asserts {
        ctx.in_progress.record_expr(condition, boolean.clone());
        let mut stack = Vec::new();
        post_assert_condition::<crate::walk::Walk>(&mut ctx, &mut stack, id, condition, message);
        if let Some(message) = message {
            assert!(matches!(
                stack.pop(),
                Some(Step::PushExpected(
                    vlie_inference_context::context::Expected::Nothing
                ))
            ));
            assert!(matches!(stack.pop(), Some(Step::Eval(found)) if found == message));
            assert!(matches!(stack.pop(), Some(Step::PopExpected)));
            assert!(
                matches!(stack.pop(), Some(Step::Post(PostStep::AssertAfterMessage { expr, message: found, holds })) if expr == id && found == message && holds.as_ref() == [(target.clone(), Narrowing::NotNull)])
            );
            ctx.refinements.follow_continuation();
        } else {
            assert_eq!(ctx.expr_ty(id), InferTy::Resolved(ctx.unit_type()));
        }
    }
    assert!(ctx.refinements.narrows(binding));
}

#[test]
fn kotlin_when_guard_applies_positive_fact() {
    use vlie_inference_operand_attribution::numeric_and_condition_attribution::post_when_guard;
    let (mut fixture, source) = TestDb::single_kotlin(
        "fun use(value: String?) = when (value) { is String if value != null -> value; else -> null }",
    );
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == "value").then_some(id))
        .unwrap();
    assert!(!ctx.refinements.narrows(binding));
    let guard = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| {
            matches!(
                expr,
                Expr::BinaryOp {
                    op: BinaryOp::Ne,
                    ..
                }
            )
            .then_some(id)
        })
        .unwrap();
    post_when_guard::<crate::walk::Walk>(&mut ctx, guard);
    assert!(ctx.refinements.narrows(binding));
}

#[test]
fn java_condition_retains_target_only_for_a_complete_source_context() {
    let (mut fixture, source) =
        TestDb::single_java("class A { void f(boolean flag) { if (flag) {} if flag {} } }");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    ctx.record_lowering_facts = true;
    let mut conditions: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, expr)| match expr {
            Expr::If { condition, .. } => Some(*condition),
            _ => None,
        })
        .collect();
    conditions.sort_by_key(|&id| ctx.expr_position(id));
    assert_eq!(conditions.len(), 2);
    let boolean = Type::new_primitive(ctx.db, P::Boolean);
    for (index, condition) in conditions.into_iter().enumerate() {
        ctx.in_progress
            .record_expr(condition, InferTy::Resolved(boolean));
        check_java_condition(&mut ctx, condition);
        assert_eq!(
            ctx.in_progress.assignment_targets.get(&condition),
            (index == 0).then_some(&boolean)
        );
    }
}
