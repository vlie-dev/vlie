// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Constant primitive conversions and shared HIR literal/operator decoding.

use vlie_hir_queries::{BinaryOp, LiteralKind, UnaryOp};
use vlie_type_model::PrimitiveType;
use vlie_type_model::constant::{BinaryOperator, Constant, UnaryOperator};

/// The type of a constant variable: a primitive or `String`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ConstType {
    Primitive(PrimitiveType),
    String,
}

/// Widening primitive conversion (JLS 5.1.2).
fn widens(from: PrimitiveType, to: PrimitiveType) -> bool {
    use PrimitiveType as P;
    matches!(
        (from, to),
        (P::Byte, P::Short | P::Int | P::Long | P::Float | P::Double)
            | (P::Short | P::Char, P::Int | P::Long | P::Float | P::Double)
            | (P::Int, P::Long | P::Float | P::Double)
            | (P::Long, P::Float | P::Double)
            | (P::Float, P::Double)
    )
}

/// The value a constant takes in a variable of type `target` by assignment
/// conversion (JLS 5.2): identity, widening, or narrowing of a `byte`,
/// `short`, `char` or `int` constant whose value fits.
pub fn assign(value: Constant, target: ConstType) -> Option<Constant> {
    let ConstType::Primitive(to) = target else {
        return matches!(value, Constant::String(_)).then_some(value);
    };
    let from = value.primitive()?;
    if from == to {
        return Some(value);
    }
    let narrows = matches!(
        to,
        PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char
    ) && value.fits(to);
    (widens(from, to) || narrows)
        .then(|| value.cast(to))
        .flatten()
}

pub fn binary_operator(op: BinaryOp) -> Option<BinaryOperator> {
    use BinaryOperator as B;
    Some(match op {
        BinaryOp::Add => B::Add,
        BinaryOp::Sub => B::Sub,
        BinaryOp::Mul => B::Mul,
        BinaryOp::Div => B::Div,
        BinaryOp::Mod => B::Rem,
        BinaryOp::And => B::CondAnd,
        BinaryOp::Or => B::CondOr,
        BinaryOp::BitAnd => B::BitAnd,
        BinaryOp::BitOr => B::BitOr,
        BinaryOp::Xor => B::BitXor,
        BinaryOp::Shl => B::Shl,
        BinaryOp::Shr => B::Shr,
        BinaryOp::UShr => B::UShr,
        BinaryOp::Eq => B::Eq,
        BinaryOp::Ne => B::Ne,
        BinaryOp::Lt => B::Lt,
        BinaryOp::Gt => B::Gt,
        BinaryOp::Le => B::Le,
        BinaryOp::Ge => B::Ge,
        _ => return None,
    })
}

pub fn unary_operator(op: UnaryOp) -> UnaryOperator {
    match op {
        UnaryOp::Plus => UnaryOperator::Plus,
        UnaryOp::Neg => UnaryOperator::Neg,
        UnaryOp::Not => UnaryOperator::Not,
        UnaryOp::BitNot => UnaryOperator::BitNot,
    }
}

pub fn literal(kind: &LiteralKind) -> Option<Constant> {
    Some(match kind {
        LiteralKind::Bool(b) => Constant::Boolean(*b),
        // An `int` literal holds its 32 bits; `2147483648` is legal only
        // under unary minus, which wraps back to `Integer.MIN_VALUE`.
        LiteralKind::Int(v) => Constant::Int(*v as i32),
        LiteralKind::Long(v) => Constant::Long(*v),
        LiteralKind::Float(v) => Constant::Float(*v),
        LiteralKind::Double(v) => Constant::Double(*v),
        LiteralKind::Char(c) => Constant::Char(*c),
        LiteralKind::String(s) => Constant::String(s.clone().into()),
        _ => return None,
    })
}

