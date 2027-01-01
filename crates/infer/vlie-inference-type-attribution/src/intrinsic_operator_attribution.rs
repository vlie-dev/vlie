// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Records intrinsic operator signatures and operand targets.

use vlie_hir_queries::{Expr, ExprId};
use vlie_name_resolution::ConventionName;
use vlie_type_model::{InferTy, PrimitiveType, Type};

use vlie_inference_context::context::InferenceContext;

/// The convention the Kotlin binary operator `op` calls, and whether its
/// left operand receives the call: `a + b` calls `a.plus(b)`, `a in b`
/// calls `b.contains(a)`. `None` for an operator with no convention call
/// whose result reaches the expression's type; a comparison reads only the
/// sign of `compareTo`, which kotlinc types without reading its return type.
use vlie_inference_context::utils::is_string;
use vlie_inference_context::utils::number;
use vlie_inference_receiver_lookup::intrinsic_operator_shapes::is_unsigned;
use vlie_inference_receiver_lookup::intrinsic_operator_shapes::record_intrinsic_signature;

pub use vlie_inference_context::utils::binary_convention;

/// The base and the indices of the Kotlin index expression `target`, `a[i]`
/// or `a[i, j]`; `None` for any other expression.
pub fn index_target<'db>(
    ctx: &InferenceContext<'db>,
    target: ExprId<'db>,
) -> Option<(ExprId<'db>, Vec<ExprId<'db>>)> {
    match &ctx.bwsm.body.exprs[target] {
        Expr::Index { base, index } => Some((*base, vec![*index])),
        Expr::Call {
            receiver: Some(base),
            args,
            ..
        } if vlie_inference_receiver_lookup::call_site::is_index_call(ctx, target) => {
            Some((*base, args.to_vec()))
        }
        _ => None,
    }
}

/// Whether the call of `convention` on `receiver` with the arguments `args`
/// is one the walk types itself (`vlie_inference_operand_attribution::numeric_and_condition_attribution::binary_op_combine`,
/// [`built_in_sign`](vlie_inference_receiver_lookup::intrinsic_operator_shapes::built_in_sign)):
/// a concatenation, arithmetic on two numbers of the same signedness, or on
/// a `Char`, the sign and the increment of a number, the negation of a
/// `Boolean`, and a comparison of two operands of one such kind. A member
/// wins over an extension, so no declaration in scope changes its meaning.
pub fn is_built_in<'db>(
    ctx: &InferenceContext<'db>,
    convention: ConventionName,
    receiver: &InferTy<'db>,
    args: &[ExprId<'db>],
) -> bool {
    use ConventionName as C;
    use PrimitiveType as P;
    let db = ctx.db;
    let is_nullable = |ty: &InferTy<'db>| {
        matches!(
            ty,
            InferTy::Resolved(ty) if ty.nullability(db) == vlie_type_model::Nullability::Nullable
        )
    };
    if is_nullable(receiver) {
        return false;
    }
    let arg = args.first().map(|&arg| ctx.expr_ty(arg));
    let left = number(db, receiver);
    let is_arithmetic = |ty: Option<P>| ty.is_some_and(|ty| !matches!(ty, P::Boolean | P::Char));
    match (convention, arg.as_ref()) {
        (C::Plus, _) if matches!(receiver, InferTy::Resolved(ty) if is_string(db, *ty)) => true,
        (C::Plus | C::Minus | C::Times | C::Div | C::Rem, Some(arg)) if !is_nullable(arg) => {
            let right = number(db, arg);
            match left {
                Some(P::Char) => match convention {
                    C::Plus => right == Some(P::Int),
                    C::Minus => matches!(right, Some(P::Int | P::Char)),
                    _ => false,
                },
                left if is_arithmetic(left) => is_arithmetic(right),
                _ => is_unsigned(db, receiver) && is_unsigned(db, arg),
            }
        }
        (C::UnaryPlus | C::UnaryMinus, _) => is_arithmetic(left),
        (C::Not, _) => left == Some(P::Boolean),
        (C::Inc | C::Dec, _) => {
            left.is_some_and(|ty| ty != P::Boolean) || is_unsigned(db, receiver)
        }
        (C::CompareTo, Some(arg)) if !is_nullable(arg) => {
            let text =
                |ty: &InferTy<'db>| matches!(ty, InferTy::Resolved(ty) if is_string(db, *ty));
            let right = number(db, arg);
            (text(receiver) && text(arg))
                || (is_unsigned(db, receiver) && is_unsigned(db, arg))
                || if is_arithmetic(left) {
                    is_arithmetic(right)
                } else {
                    left.is_some() && left == right
                }
        }
        _ => false,
    }
}

/// Publish the parameter and result of a selected intrinsic member.
pub fn record_intrinsic_binary<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    args: &[ExprId<'db>],
    parameter: Type<'db>,
    result: Type<'db>,
) {
    record_intrinsic_signature(ctx, expr, Box::new([parameter]), result);
    ctx.call_arg_targets
        .insert(expr, args.iter().map(|&arg| (arg, parameter)).collect());
}
