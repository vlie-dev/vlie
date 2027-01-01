// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Determines operator token ranges, operand positions and conventional signatures.

use rowan::{TextRange, TextSize};
use vlie_hir_queries::{BinaryOp, Expr, ExprId};
use vlie_name_resolution::ConventionName;
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{InferTy, Type};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::expression_walk::{PostStep, Step, push_post, sched_operand};

/// The convention the Kotlin binary operator `op` calls, and whether its
/// left operand receives the call: `a + b` calls `a.plus(b)`, `a in b`
/// calls `b.contains(a)`. `None` for an operator with no convention call
/// whose result reaches the expression's type; a comparison reads only the
/// sign of `compareTo`, which kotlinc types without reading its return type.
use vlie_inference_receiver_lookup::intrinsic_operator_shapes::Receives;
use vlie_inference_receiver_lookup::intrinsic_operator_shapes::lowered_convention;
use vlie_inference_type_attribution::intrinsic_operator_attribution::binary_convention;

/// A built-in arithmetic member is selected by the operand types, using
/// the same promotion rules as the value inference of the operator.
pub fn arithmetic_signature<'db>(
    ctx: &InferenceContext<'db>,
    convention: ConventionName,
    receiver: &InferTy<'db>,
    args: &[ExprId<'db>],
) -> Option<(Type<'db>, Type<'db>)> {
    let op = match convention {
        ConventionName::Plus => BinaryOp::Add,
        ConventionName::Minus => BinaryOp::Sub,
        ConventionName::Times => BinaryOp::Mul,
        ConventionName::Div => BinaryOp::Div,
        ConventionName::Rem => BinaryOp::Mod,
        _ => return None,
    };
    let [arg] = args else { return None };
    let argument = ctx.expr_ty(*arg);
    if let (InferTy::Resolved(left), InferTy::Resolved(right)) = (receiver, &argument)
        && let Some(result) = vlie_type_views::kotlin_view::unsigned_arithmetic_result(
            ctx.db, ctx.view, *left, *right,
        )
    {
        return Some((
            right.with_top_nullability(ctx.db, vlie_type_model::Nullability::NotNull),
            result,
        ));
    }
    let left =
        vlie_inference_type_attribution::operand_attribution::kotlin_number_operand(ctx, receiver)?;
    let right = vlie_inference_type_attribution::operand_attribution::kotlin_number_operand(
        ctx, &argument,
    )?;
    let result =
        vlie_inference_receiver_lookup::operand_types::kotlin_arithmetic_result(left, right, op)?;
    Some((ctx.value_type(right), ctx.value_type(result)))
}

/// The convention the Kotlin binary operator `op` calls on its left operand,
/// a comparison's `compareTo` included, which is unsafe on a nullable one.
pub fn left_receiver_convention(op: BinaryOp) -> Option<ConventionName> {
    match binary_convention(op) {
        Some((convention, Receives::Left)) => Some(convention),
        Some((_, Receives::Right)) => None,
        None => matches!(
            op,
            BinaryOp::Lt | BinaryOp::Gt | BinaryOp::Le | BinaryOp::Ge
        )
        .then_some(ConventionName::CompareTo),
    }
}

/// The operand that receives the call of the Kotlin operator `expr_id`,
/// `None` for an expression that is no operator's call.
pub fn operand<'db>(ctx: &InferenceContext<'db>, expr_id: ExprId<'db>) -> Option<ExprId<'db>> {
    match ctx.bwsm.body.exprs[expr_id] {
        Expr::Index { base, .. } => Some(base),
        Expr::BinaryOp { lhs, rhs, op } => match op {
            BinaryOp::In | BinaryOp::NotIn => Some(rhs),
            _ if left_receiver_convention(op).is_some() => Some(lhs),
            _ => None,
        },
        Expr::CompoundAssign { target, .. } => Some(target),
        Expr::Call { receiver, .. } => lowered_convention(ctx, expr_id).and(receiver),
        _ => None,
    }
}

/// Schedule `operand`, the argument of the call that the operator
/// `operator` stands for, to run after the operand scheduled next, which
/// receives the call. A callback waits for the receiver's type, which says
/// what the callback takes. `standalone` is as in [`sched_operand`].
pub fn schedule_argument<'db>(
    ctx: &InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    operator: ExprId<'db>,
    operand: ExprId<'db>,
    standalone: bool,
) {
    let needs_target =
        vlie_inference_receiver_lookup::call_site::is_callback_argument(ctx, operand)
            || matches!(
                ctx.bwsm.body.exprs[operand],
                Expr::Call { .. } | Expr::SafeCall { .. }
            ) && matches!(ctx.bwsm.body.exprs[operator], Expr::CompoundAssign { .. });
    if vlie_inference_context::utils::is_java(ctx) || !needs_target {
        sched_operand(stack, operand, standalone);
    } else {
        push_post(stack, PostStep::OperatorCallback(operator));
    }
}

/// The range of `symbol` in the Kotlin expression `outer`, after its operand
/// `before` or at its start: what follows blanks, comments and the
/// parentheses that close around the operand. `None` when another token does.
pub fn token_range<'db>(
    ctx: &InferenceContext<'db>,
    outer: ExprId<'db>,
    before: Option<ExprId<'db>>,
    symbol: &str,
) -> Option<TextRange> {
    let whole = ctx.expr_diagnostic_range(outer);
    let start = before.map_or(whole.start(), |operand| ctx.expr_range(operand).end());
    let green = vlie_hir_queries::body_syntax(ctx.db, ctx.func)?;
    let root = vlie_parse_queries::SyntaxNode::new_root(green);
    if start >= whole.end() {
        return None;
    }
    let span = TextRange::new(start, whole.end());
    if !root.text_range().contains_range(span) {
        return None;
    }
    let mut tok = vlie_parse_queries::positioning::token_at_offset(&root, start).right_biased()?;
    while tok.text_range().start() < whole.end() {
        if tok.kind().is_trivia() || tok.kind() == SyntaxKind::R_PAREN {
            tok = tok.next_token()?;
            continue;
        }
        let at = tok.text_range().start().max(start);
        let mut rest = symbol;
        let mut cur = Some(tok);
        while !rest.is_empty() {
            let t = cur.take()?;
            let text = if t.text_range().start() < start {
                let offset = usize::from(start - t.text_range().start());
                t.text().get(offset..)?
            } else {
                t.text()
            };
            if let Some(after) = rest.strip_prefix(text) {
                rest = after;
                cur = t.next_token();
            } else if text.starts_with(rest) {
                rest = "";
            } else {
                return None;
            }
        }
        let end = at + TextSize::of(symbol);
        return (end <= whole.end()).then_some(TextRange::new(at, end));
    }
    None
}
