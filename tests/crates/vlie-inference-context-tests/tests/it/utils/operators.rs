// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which operator calls which convention, and which operand is its argument.

use vlie_hir_queries::BinaryOp;
use vlie_hir_queries::Expr;
use vlie_hir_queries::ExprId;
use vlie_inference_context::InferenceContext;
use vlie_inference_context::utils::Receives;
use vlie_inference_context::utils::binary_convention;
use vlie_inference_context::utils::convention_argument;
use vlie_name_resolution::ConventionName;

use crate::support::context;
use crate::support::expr_where;
use crate::support::java;
use crate::support::kotlin;

#[test]
fn arithmetic_calls_the_left_operand_and_containment_the_right() {
    let left = Receives::Left;
    for (op, convention) in [
        (BinaryOp::Add, ConventionName::Plus),
        (BinaryOp::Sub, ConventionName::Minus),
        (BinaryOp::Mul, ConventionName::Times),
        (BinaryOp::Div, ConventionName::Div),
        (BinaryOp::Mod, ConventionName::Rem),
    ] {
        assert_eq!(binary_convention(op), Some((convention, left)), "{op:?}");
    }
    for op in [BinaryOp::In, BinaryOp::NotIn] {
        let contains = (ConventionName::Contains, Receives::Right);
        assert_eq!(binary_convention(op), Some(contains), "{op:?}");
    }
}

#[test]
fn an_operator_with_a_fixed_meaning_or_a_wrapped_result_has_no_convention() {
    for op in [
        BinaryOp::And,
        BinaryOp::Or,
        BinaryOp::BitAnd,
        BinaryOp::BitOr,
        BinaryOp::Xor,
        BinaryOp::Shl,
        BinaryOp::Shr,
        BinaryOp::UShr,
        BinaryOp::Eq,
        BinaryOp::Ne,
        BinaryOp::RefEq,
        BinaryOp::RefNe,
        BinaryOp::Lt,
        BinaryOp::Gt,
        BinaryOp::Le,
        BinaryOp::Ge,
    ] {
        assert_eq!(binary_convention(op), None, "{op:?}");
    }
}

/// The read of the parameter `name`.
fn read<'db>(ctx: &InferenceContext<'db>, name: &str) -> ExprId<'db> {
    expr_where(
        ctx,
        |expr| matches!(expr, Expr::Path(path) if path.segments.len() == 1 && path.segments[0] == name),
    )
}

#[test]
fn the_argument_of_an_operator_is_the_operand_that_receives_no_call() {
    let (db, file) = kotlin(
        "fun f(a: A, b: A, c: A, d: A, e: A, g: A) {
             a[b]
             c - d
             e !in g
         }",
    );
    let db = db.db();
    let ctx = context(db, file, 0);
    let exprs = &ctx.bwsm.body.exprs;
    let index = expr_where(&ctx, |expr| matches!(expr, Expr::Index { .. }));
    assert_eq!(convention_argument(&exprs[index]), Some(read(&ctx, "b")));
    let minus = expr_where(&ctx, |expr| {
        matches!(
            expr,
            Expr::BinaryOp {
                op: BinaryOp::Sub,
                ..
            }
        )
    });
    assert_eq!(convention_argument(&exprs[minus]), Some(read(&ctx, "d")));
    let not_in = expr_where(&ctx, |expr| {
        matches!(
            expr,
            Expr::BinaryOp {
                op: BinaryOp::NotIn,
                ..
            }
        )
    });
    assert_eq!(convention_argument(&exprs[not_in]), Some(read(&ctx, "e")));
}

#[test]
fn an_expression_that_calls_no_convention_has_no_argument() {
    let (db, file) = java("class A { boolean f(boolean a, boolean b) { return a && b; } }");
    let db = db.db();
    let ctx = context(db, file, 0);
    let exprs = &ctx.bwsm.body.exprs;
    let and = expr_where(&ctx, |expr| matches!(expr, Expr::BinaryOp { .. }));
    assert_eq!(convention_argument(&exprs[and]), None);
    assert_eq!(convention_argument(&exprs[read(&ctx, "a")]), None);
}
