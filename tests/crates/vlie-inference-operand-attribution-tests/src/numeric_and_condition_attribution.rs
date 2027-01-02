// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod condition_checks;
mod conversion;

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{BinaryOp, Expr};
use vlie_inference_operand_attribution::numeric_and_condition_attribution::{
    binary_op_combine, check_java_condition, check_java_index,
};
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, PrimitiveType as P, Type};

#[test]
fn numeric_java_promotes_integral_and_floating_operands() {
    let (mut fixture, source) =
        TestDb::single_java("class A { int f(int a, int b) { return a + b; } }");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let db = ctx.db;
    let id = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::BinaryOp { .. }).then_some(id))
        .unwrap();
    let ty = |p| InferTy::Resolved(Type::new_primitive(db, p));
    for (lhs, rhs, result) in [
        (P::Byte, P::Char, P::Int),
        (P::Int, P::Long, P::Long),
        (P::Float, P::Long, P::Float),
        (P::Float, P::Double, P::Double),
    ] {
        for (a, b) in [(lhs, rhs), (rhs, lhs)] {
            assert_eq!(
                binary_op_combine(&mut ctx, id, ty(a), ty(b), BinaryOp::Add),
                ty(result),
                "{a:?} + {b:?}"
            );
        }
    }
    assert_eq!(
        binary_op_combine(
            &mut ctx,
            id,
            InferTy::IntLiteral,
            InferTy::IntLiteral,
            BinaryOp::Add
        ),
        InferTy::IntLiteral
    );
}

#[test]
fn java_binary_operations_reject_bad_operands_and_preserve_shift_width() {
    let (mut fixture, source) =
        TestDb::single_java("class A { void f(int a, long b) { long x = a << b; } }");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let op = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::BinaryOp { .. }).then_some(id))
        .unwrap();
    let db = ctx.db;
    let ty = |p| InferTy::Resolved(Type::new_primitive(db, p));
    assert_eq!(
        binary_op_combine(&mut ctx, op, ty(P::Int), ty(P::Long), BinaryOp::Shl),
        ty(P::Int)
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
    let result = binary_op_combine(&mut ctx, op, ty(P::Boolean), ty(P::Long), BinaryOp::Shl);
    assert_eq!(result, InferTy::Resolved(Type::new_error(db)));
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
}

#[test]
fn java_binary_operator_records_promotion_targets_and_incomparability() {
    let (mut fixture, source) =
        TestDb::single_java("class A { void f(int a, int b) { int n = a + b; } }");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let (id, lhs, rhs) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::BinaryOp { lhs, rhs, .. } => Some((id, *lhs, *rhs)),
            _ => None,
        })
        .unwrap();
    let db = ctx.db;
    let primitive = |p| Type::new_primitive(db, p);
    let ty = |p| InferTy::Resolved(primitive(p));
    ctx.record_lowering_facts = true;
    for (op, left, right, result, left_target, right_target) in [
        (BinaryOp::Add, P::Byte, P::Long, P::Long, P::Long, P::Long),
        (
            BinaryOp::Lt,
            P::Float,
            P::Double,
            P::Boolean,
            P::Double,
            P::Double,
        ),
        (BinaryOp::Shr, P::Char, P::Long, P::Int, P::Int, P::Long),
        (BinaryOp::UShr, P::Long, P::Byte, P::Long, P::Long, P::Int),
        (
            BinaryOp::BitAnd,
            P::Boolean,
            P::Boolean,
            P::Boolean,
            P::Boolean,
            P::Boolean,
        ),
        (
            BinaryOp::Or,
            P::Boolean,
            P::Boolean,
            P::Boolean,
            P::Boolean,
            P::Boolean,
        ),
        (BinaryOp::Xor, P::Byte, P::Short, P::Int, P::Int, P::Int),
        (
            BinaryOp::Eq,
            P::Boolean,
            P::Boolean,
            P::Boolean,
            P::Boolean,
            P::Boolean,
        ),
    ] {
        ctx.operator_targets.clear();
        assert_eq!(
            binary_op_combine(&mut ctx, id, ty(left), ty(right), op),
            ty(result),
            "{left:?} {op:?} {right:?}"
        );
        assert_eq!(
            ctx.operator_targets.get(&lhs),
            Some(&primitive(left_target)),
            "{left:?} {op:?} {right:?}: left promotion"
        );
        assert_eq!(
            ctx.operator_targets.get(&rhs),
            Some(&primitive(right_target)),
            "{left:?} {op:?} {right:?}: right promotion"
        );
        assert!(ctx.in_progress.diagnostics.is_empty());
    }
    assert_eq!(
        binary_op_combine(
            &mut ctx,
            id,
            InferTy::IntLiteral,
            InferTy::IntLiteral,
            BinaryOp::Add
        ),
        InferTy::IntLiteral
    );
    assert_eq!(
        binary_op_combine(&mut ctx, id, ty(P::Int), ty(P::Int), BinaryOp::In),
        ty(P::Boolean)
    );
    assert_eq!(
        binary_op_combine(&mut ctx, id, ty(P::Boolean), ty(P::Int), BinaryOp::Eq),
        ty(P::Boolean)
    );
    assert_eq!(
        ctx.in_progress.diagnostics.last().unwrap().kind,
        DiagnosticKind::IncomparableTypes
    );
    ctx.in_progress.diagnostics.clear();
    assert_eq!(
        binary_op_combine(&mut ctx, id, ty(P::Double), ty(P::Int), BinaryOp::BitAnd),
        InferTy::Resolved(Type::new_error(db))
    );
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    ctx.in_progress.diagnostics.clear();
    assert_eq!(
        binary_op_combine(
            &mut ctx,
            id,
            InferTy::Resolved(Type::new_error(db)),
            ty(P::Int),
            BinaryOp::Add
        ),
        InferTy::Resolved(Type::new_error(db))
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn kotlin_operator_dispatch_preserves_arithmetic_and_membership_result_contracts() {
    use vlie_inference_operand_attribution::numeric_and_condition_attribution::kotlin_operator_call;
    let (mut fixture, source) =
        TestDb::single_kotlin("fun use(value: Int, rhs: Long) = value + rhs");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let (id, lhs, rhs) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::BinaryOp { lhs, rhs, .. } => Some((id, *lhs, *rhs)),
            _ => None,
        })
        .unwrap();
    let left = InferTy::Resolved(ctx.value_type(P::Int));
    let right = InferTy::Resolved(ctx.value_type(P::Long));
    let boolean = InferTy::Resolved(ctx.value_type(P::Boolean));
    ctx.in_progress.record_expr(lhs, left.clone());
    ctx.in_progress.record_expr(rhs, right.clone());
    assert_eq!(
        kotlin_operator_call::<crate::walk::Walk>(&mut ctx, id, lhs, rhs, BinaryOp::Add),
        Some(left.clone())
    );
    assert_eq!(ctx.expr_ty(id), right);
    for op in [BinaryOp::In, BinaryOp::NotIn] {
        assert_eq!(
            kotlin_operator_call::<crate::walk::Walk>(&mut ctx, id, lhs, rhs, op),
            Some(boolean.clone())
        );
        assert_eq!(ctx.expr_ty(id), left);
    }
    assert_eq!(
        kotlin_operator_call::<crate::walk::Walk>(&mut ctx, id, lhs, rhs, BinaryOp::Sub),
        None
    );
    assert_eq!(
        kotlin_operator_call::<crate::walk::Walk>(&mut ctx, id, lhs, rhs, BinaryOp::And),
        None
    );
}

#[test]
fn kotlin_arithmetic_and_boolean_fallbacks_preserve_language_types() {
    let (mut fixture, source) = TestDb::single_kotlin("fun use(a: Int,b: Long) = a + b");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let id = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::BinaryOp { .. }).then_some(id))
        .unwrap();
    let db = ctx.db;
    let int = InferTy::Resolved(ctx.value_type(P::Int));
    let long = InferTy::Resolved(ctx.value_type(P::Long));
    let boolean = InferTy::Resolved(ctx.value_type(P::Boolean));
    let char_ty = InferTy::Resolved(ctx.value_type(P::Char));
    let error = InferTy::Resolved(Type::new_error(db));
    assert_eq!(
        binary_op_combine(
            &mut ctx,
            id,
            InferTy::FloatLiteral,
            InferTy::LongLiteral,
            BinaryOp::Add
        ),
        InferTy::FloatLiteral
    );
    assert_eq!(
        binary_op_combine(&mut ctx, id, char_ty.clone(), int.clone(), BinaryOp::Add),
        char_ty
    );
    assert_eq!(
        binary_op_combine(
            &mut ctx,
            id,
            char_ty.clone(),
            char_ty.clone(),
            BinaryOp::Sub
        ),
        int
    );
    assert_eq!(
        binary_op_combine(&mut ctx, id, char_ty.clone(), long.clone(), BinaryOp::Mul),
        char_ty
    );
    for op in [
        BinaryOp::And,
        BinaryOp::Or,
        BinaryOp::Lt,
        BinaryOp::Le,
        BinaryOp::Ge,
        BinaryOp::Gt,
        BinaryOp::In,
        BinaryOp::NotIn,
    ] {
        assert_eq!(
            binary_op_combine(&mut ctx, id, int.clone(), long.clone(), op),
            boolean,
            "{op:?}"
        );
    }
    for op in [BinaryOp::BitAnd, BinaryOp::BitOr] {
        assert_eq!(
            binary_op_combine(&mut ctx, id, int.clone(), long.clone(), op),
            long
        );
        assert_eq!(
            binary_op_combine(&mut ctx, id, boolean.clone(), boolean.clone(), op),
            boolean
        );
        assert_eq!(
            binary_op_combine(&mut ctx, id, int.clone(), error.clone(), op),
            error
        );
    }
    assert_eq!(
        binary_op_combine(&mut ctx, id, int.clone(), long.clone(), BinaryOp::Xor),
        int
    );
    assert_eq!(
        binary_op_combine(&mut ctx, id, int.clone(), long, BinaryOp::Shl),
        int
    );
}

#[test]
fn void_binary_operands_report_at_each_value_site() {
    let (mut fixture, source) =
        TestDb::single_java("class A { void use() { int n = left() + right(); } }");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let (id, lhs, rhs) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::BinaryOp { lhs, rhs, .. } => Some((id, *lhs, *rhs)),
            _ => None,
        })
        .unwrap();
    let db = ctx.db;
    let unit = InferTy::Resolved(ctx.unit_type());
    let int = InferTy::Resolved(ctx.value_type(P::Int));
    for (left, right, sites) in [
        (unit.clone(), int.clone(), vec![lhs]),
        (int.clone(), unit.clone(), vec![rhs]),
        (unit.clone(), unit.clone(), vec![lhs, rhs]),
    ] {
        assert_eq!(
            binary_op_combine(&mut ctx, id, left.clone(), right.clone(), BinaryOp::Add),
            InferTy::Resolved(Type::new_error(db)),
            "{left:?} + {right:?}"
        );
        let expected = sites
            .into_iter()
            .map(|operand| {
                (
                    DiagnosticKind::JVoidNotAllowedHere,
                    ctx.expr_diagnostic_range(operand),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            ctx.in_progress
                .diagnostics
                .iter()
                .map(|d| (d.kind, d.range))
                .collect::<Vec<_>>(),
            expected
        );
        ctx.in_progress.diagnostics.clear();
    }
}
