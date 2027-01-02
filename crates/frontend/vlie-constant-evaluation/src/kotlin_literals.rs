// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin integer expressions whose type can depend on context.

use vlie_hir_queries::{BinaryOp, BodyWithSourceMap, Expr, ExprId, LiteralKind, UnaryOp};

/// Whether `expr` is an integer literal without a suffix, or an operator on
/// such literals alone, whose type kotlinc takes from what is expected of it.
/// A `Byte` or a `Short` takes a signed literal, and only a `Long` the result
/// of a `binary` operator.
pub fn is_of_integer_literals<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    expr: ExprId<'db>,
    binary: bool,
) -> bool {
    let mut pending = vec![(expr, binary)];
    while let Some((current, allow_binary)) = pending.pop() {
        match &bwsm.body.exprs[current] {
            Expr::Literal(literal) => {
                if !matches!(literal.kind, LiteralKind::Int(_)) {
                    return false;
                }
            }
            Expr::UnaryOp {
                expr,
                op: UnaryOp::Neg | UnaryOp::Plus,
            } => pending.push((*expr, allow_binary)),
            Expr::BinaryOp {
                lhs,
                rhs,
                op: BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod,
            } => {
                if !allow_binary {
                    return false;
                }
                pending.push((*rhs, true));
                pending.push((*lhs, true));
            }
            // The named forms of the operators, and the ones that have no
            // other form.
            Expr::Call {
                receiver: Some(receiver),
                method_name,
                args,
                ..
            } if allow_binary => {
                match (method_name.as_str(), args.as_ref()) {
                    (
                        "plus" | "minus" | "times" | "div" | "rem" | "shl" | "shr" | "ushr" | "and"
                        | "or" | "xor",
                        [argument],
                    ) => pending.push((*argument, true)),
                    ("unaryMinus" | "unaryPlus" | "inv", []) => {}
                    _ => return false,
                }
                pending.push((*receiver, true));
            }
            _ => return false,
        }
    }
    true
}

/// A literal with a `u` suffix can take an unsigned type from context.
pub fn unsigned_literal<'db>(bwsm: &BodyWithSourceMap<'db>, expr: ExprId<'db>) -> Option<u64> {
    match &bwsm.body.exprs[expr] {
        Expr::Literal(literal) if let LiteralKind::UInt(value) = literal.kind => Some(value),
        _ => None,
    }
}

/// Whether a UInt expression can widen to ULong after evaluation. Kotlin
/// allows a tree of operators on unsuffixed-width unsigned literals in this
/// context, including a signed integer shift distance.
pub fn is_unsigned_literal_operator_tree<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    expr: ExprId<'db>,
) -> bool {
    let mut pending = vec![expr];
    while let Some(expr) = pending.pop() {
        match &bwsm.body.exprs[expr] {
            Expr::Literal(lit) if matches!(lit.kind, LiteralKind::UInt(_)) => {}
            Expr::BinaryOp {
                lhs,
                rhs,
                op: BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod,
            } => pending.extend([*lhs, *rhs]),
            Expr::Call {
                receiver: Some(receiver),
                method_name,
                args,
                ..
            } if let [argument] = args.as_ref() => match method_name.as_str() {
                "shl" | "shr" if is_of_integer_literals(bwsm, *argument, true) => {
                    pending.push(*receiver);
                }
                "and" | "or" | "xor" | "plus" | "minus" | "times" | "div" | "rem" => {
                    pending.extend([*receiver, *argument]);
                }
                _ => return false,
            },
            _ => return false,
        }
    }
    true
}
