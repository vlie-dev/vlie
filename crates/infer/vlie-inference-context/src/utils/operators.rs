// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The convention calls that Kotlin operators stand for.

use vlie_hir_queries::{BinaryOp, Expr, ExprId};
use vlie_name_resolution::ConventionName;

/// Which operand of a Kotlin binary operator receives the convention call.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Receives {
    /// Left operand receives the call (`a + b` -> `a.plus(b)`).
    Left,
    /// Right operand receives the call (`a in b` -> `b.contains(a)`).
    Right,
}

/// The convention the Kotlin binary operator `op` calls, and whether its
/// left operand receives the call.
pub fn binary_convention(op: BinaryOp) -> Option<(ConventionName, Receives)> {
    Some(match op {
        BinaryOp::Add => (ConventionName::Plus, Receives::Left),
        BinaryOp::Sub => (ConventionName::Minus, Receives::Left),
        BinaryOp::Mul => (ConventionName::Times, Receives::Left),
        BinaryOp::Div => (ConventionName::Div, Receives::Left),
        BinaryOp::Mod => (ConventionName::Rem, Receives::Left),
        BinaryOp::In | BinaryOp::NotIn => (ConventionName::Contains, Receives::Right),
        _ => return None,
    })
}

/// The argument operand of a Kotlin operator expression that desugars to a
/// convention call (`a[i]` -> `a.get(i)`, `a + b` -> `a.plus(b)`,
/// `a in b` -> `b.contains(a)`), so it participates in partial completion
/// and nested-call refresh like an `Expr::Call` argument.
pub fn convention_argument<'db>(expr: &Expr<'db>) -> Option<ExprId<'db>> {
    match expr {
        Expr::Index { index, .. } => Some(*index),
        Expr::BinaryOp { lhs, rhs, op } => match binary_convention(*op)? {
            (_, Receives::Left) => Some(*rhs),
            (_, Receives::Right) => Some(*lhs),
        },
        _ => None,
    }
}
