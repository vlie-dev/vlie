// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finds the operator token range to highlight in the body diagnostic.

use rowan::TextRange;
use vlie_hir_queries::{BinaryOp, Expr, ExprId};
use vlie_name_resolution::ConventionName;

use vlie_inference_context::context::InferenceContext;

/// The convention the Kotlin binary operator `op` calls, and whether its
/// left operand receives the call: `a + b` calls `a.plus(b)`, `a in b`
/// calls `b.contains(a)`. `None` for an operator with no convention call
/// whose result reaches the expression's type; a comparison reads only the
/// sign of `compareTo`, which kotlinc types without reading its return type.
use vlie_inference_operand_attribution::operator_argument_shapes::token_range;

/// Where kotlinc reports the operator of the Kotlin expression `expr`: its
/// token when it follows an operand, and otherwise the whole expression,
/// which a prefix operator starts and an index expression is.
pub fn operator_range<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> TextRange {
    let (before, symbol) = match &ctx.bwsm.body.exprs[expr] {
        Expr::BinaryOp { lhs, op, .. } => (
            Some(*lhs),
            match op {
                BinaryOp::In => "in",
                BinaryOp::NotIn => "!in",
                op => vlie_inference_receiver_lookup::operand_types::binary_symbol(*op),
            },
        ),
        Expr::WhenIn { negated, .. } => (None, if *negated { "!in" } else { "in" }),
        // An assignment a compiler plugin turns into a call.
        Expr::Assign { target, .. } => (Some(*target), "="),
        Expr::CompoundAssign { target, op, .. } => (
            Some(*target),
            match op {
                BinaryOp::Add => "+=",
                BinaryOp::Sub => "-=",
                BinaryOp::Mul => "*=",
                BinaryOp::Div => "/=",
                BinaryOp::Mod => "%=",
                _ => return ctx.expr_diagnostic_range(expr),
            },
        ),
        Expr::PostIncrement { target } => (Some(*target), "++"),
        Expr::PostDecrement { target } => (Some(*target), "--"),
        Expr::Call {
            receiver,
            method_name,
            ..
        } if !vlie_inference_receiver_lookup::call_site::is_index_call(ctx, expr) => (
            *receiver,
            if ConventionName::from_name(method_name) == Some(ConventionName::RangeUntil) {
                "..<"
            } else {
                ".."
            },
        ),
        _ => return ctx.expr_diagnostic_range(expr),
    };
    token_range(ctx, expr, before, symbol).unwrap_or_else(|| ctx.expr_diagnostic_range(expr))
}
