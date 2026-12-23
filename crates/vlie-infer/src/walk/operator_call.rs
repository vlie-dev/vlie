// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin operator conventions typed as the calls they stand for.
//!
//! Kotlin resolves `a + b` as the call `a.plus(b)`, `-a` as `a.unaryMinus()`,
//! `a in b` as `b.contains(a)` and `a[i]` as `a.get(i)`, a member or an
//! extension alike (Kotlin specification, "Operator overloading"). Each is
//! typed here through the same call resolution a named call takes, so the
//! selected function's result, an omitted return type included, types the
//! operator and records its implicit-return edge, and the resolution is
//! recorded at the operator expression as at a named call. An operator on
//! numbers takes the result its built-in declaration states without a lookup.

use vlie_hir::{BinaryOp, ExprId, UnaryOp};
use vlie_resolve::ConventionName;
use vlie_types::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

use crate::context::InferenceContext;

/// The convention the Kotlin binary operator `op` calls, and whether its
/// left operand receives the call: `a + b` calls `a.plus(b)`, `a in b`
/// calls `b.contains(a)`. `None` for an operator with no convention call
/// whose result reaches the expression's type; a comparison reads only the
/// sign of `compareTo`, which kotlinc types without reading its return type.
pub(super) fn binary_convention(op: BinaryOp) -> Option<(ConventionName, Receives)> {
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

/// The convention the Kotlin binary operator `op` calls on its left operand,
/// a comparison's `compareTo` included, which is unsafe on a nullable one.
pub(super) fn left_receiver_convention(op: BinaryOp) -> Option<ConventionName> {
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

/// Which operand of a binary operator receives its convention call.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Receives {
    /// `a + b` is `a.plus(b)`.
    Left,
    /// `a in b` is `b.contains(a)`.
    Right,
}

/// The convention the Kotlin prefix operator `op` calls on its operand.
pub(super) fn unary_convention(op: UnaryOp) -> Option<ConventionName> {
    match op {
        UnaryOp::Plus => Some(ConventionName::UnaryPlus),
        UnaryOp::Neg => Some(ConventionName::UnaryMinus),
        UnaryOp::Not => Some(ConventionName::Not),
        UnaryOp::BitNot => None,
    }
}

/// Which receivers a convention goes through the call path for.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Operands {
    /// Every receiver of a known type.
    Any,
    /// A receiver whose type the walk gives no operator typing of its own:
    /// not a number, `Boolean`, `Char` or `String`, whose arithmetic and
    /// logic the walk types as the compiler's built-in operators.
    UserDefined,
}

/// The type of the Kotlin operator expression `expr_id` as the call
/// `receiver.convention(args)` it stands for, its resolution recorded at
/// `expr_id`. `None`, leaving the operator to its own typing, when the
/// receiver's type is unknown, or built in where `operands` asks so, or
/// when no function takes the call. The operator keeps its own checks: what
/// the call path would report for the call it stands for isn't reported,
/// because the operator's nullable receiver has its own report (K12005) and
/// a missing convention has kotlinc keys of its own.
pub(super) fn infer_operator_call<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: ExprId<'db>,
    convention: ConventionName,
    args: &[ExprId<'db>],
    operands: Operands,
) -> Option<InferTy<'db>> {
    let InferTy::Resolved(receiver_ty) = ctx.expr_ty(receiver) else {
        return None;
    };
    if matches!(receiver_ty.kind(ctx.db), TypeKind::Error)
        || (operands == Operands::UserDefined && is_built_in_operand(ctx, receiver_ty))
    {
        return None;
    }
    let reported = ctx.in_progress.diagnostics.len();
    let ty = super::call::infer_call_combine(
        ctx,
        expr_id,
        Some(receiver),
        convention.as_str(),
        args,
        &[],
    );
    ctx.in_progress.diagnostics.truncate(reported);
    let resolved = ctx
        .in_progress
        .call_resolutions
        .get(expr_id)
        .copied()
        .flatten()
        .is_some();
    resolved.then_some(ty)
}

/// Whether the walk types an operator on `ty` itself: a number, `Boolean`,
/// `Char` or `String`, as a Kotlin class or a Java type.
fn is_built_in_operand<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    let operand = InferTy::Resolved(ty);
    is_string(ctx.db, ty)
        || number(ctx.db, &operand).is_some()
        || unsigned_class(ctx.db, &operand).is_some()
}

/// Whether `ty` is `kotlin.String` or `java.lang.String`.
fn is_string<'db>(db: &'db dyn vlie_salsa::Db, ty: Type<'db>) -> bool {
    let TypeKind::Applied { base, .. } = ty.kind(db) else {
        return false;
    };
    base.is(db, vlie_salsa::WellKnownType::JavaLangString)
        || vlie_def::kotlin_builtin_type_id(db, "String") == Some(*base)
}

/// The type of the Kotlin arithmetic operator `op` on operands with no
/// convention call of their own: the result the built-in number classes
/// declare it with, so `Int + Long` is a `Long`, `Byte + Byte` an `Int` and
/// `Char - Char` an `Int` (Kotlin specification, "Built-in integer types"
/// and the members of `kotlin.Int` and its siblings). `String` for a
/// concatenation, whose left operand may be null, and the left operand's
/// type for any other operands.
pub(super) fn built_in_arithmetic<'db>(
    db: &'db dyn vlie_salsa::Db,
    lhs: InferTy<'db>,
    rhs: InferTy<'db>,
    op: BinaryOp,
) -> InferTy<'db> {
    if let Some(literal) = super::flow::literal_arithmetic(&lhs, &rhs) {
        return literal;
    }
    if let InferTy::Resolved(left) = lhs
        && is_string(db, left)
    {
        let kind = left.kind(db).clone();
        return InferTy::Resolved(Type::new(db, kind, Nullability::NotNull));
    }
    if let (Some(left), Some(right)) = (unsigned_class(db, &lhs), unsigned_class(db, &rhs)) {
        let wide = if left == "ULong" || right == "ULong" {
            "ULong"
        } else {
            "UInt"
        };
        return if left == wide {
            lhs
        } else if right == wide {
            rhs
        } else {
            vlie_def::resolve_type_id(db, "kotlin", wide).map_or(lhs, |base| {
                InferTy::Resolved(Type::new(
                    db,
                    TypeKind::Applied {
                        base,
                        args: Box::new([]),
                        outer: None,
                    },
                    Nullability::NotNull,
                ))
            })
        };
    }
    let (Some(left), Some(right)) = (number(db, &lhs), number(db, &rhs)) else {
        return lhs;
    };
    let result = match (left, right) {
        (PrimitiveType::Char, PrimitiveType::Char) if op == BinaryOp::Sub => PrimitiveType::Int,
        (PrimitiveType::Char | PrimitiveType::Boolean, _)
        | (_, PrimitiveType::Char | PrimitiveType::Boolean) => return lhs,
        _ => crate::subtype_checker::primitives::binary_numeric_promotion(left, right),
    };
    match (&lhs, &rhs) {
        (InferTy::Resolved(_), _) if left == result => lhs,
        (_, InferTy::Resolved(_)) if right == result => rhs,
        _ => kotlin_number(db, result),
    }
}

/// The type of the Kotlin prefix `+` or `-` on the built-in operand `ty`:
/// `Int` for a `Byte` or a `Short`, as `kotlin.Byte.unaryMinus` declares,
/// and the operand's own type otherwise.
pub(super) fn built_in_sign<'db>(db: &'db dyn vlie_salsa::Db, ty: InferTy<'db>) -> InferTy<'db> {
    match number(db, &ty) {
        Some(PrimitiveType::Byte | PrimitiveType::Short) => kotlin_number(db, PrimitiveType::Int),
        _ => ty,
    }
}

/// The primitive that the number, `Char` or `Boolean` type `ty` stands for,
/// as a Kotlin class, a Java type or a literal.
fn number<'db>(db: &'db dyn vlie_salsa::Db, ty: &InferTy<'db>) -> Option<PrimitiveType> {
    super::flow::unboxed_primitive_infer(db, ty).or_else(|| match ty {
        InferTy::Resolved(ty) => crate::kotlin_view::primitive_of_kotlin_class(db, *ty),
        _ => None,
    })
}

/// The name of the unsigned integer class `ty` is.
fn unsigned_class<'db>(db: &'db dyn vlie_salsa::Db, ty: &InferTy<'db>) -> Option<&'static str> {
    let InferTy::Resolved(ty) = ty else {
        return None;
    };
    let TypeKind::Applied { base, .. } = ty.kind(db) else {
        return None;
    };
    ["UByte", "UShort", "UInt", "ULong"]
        .into_iter()
        .find(|name| vlie_def::resolve_type_id(db, "kotlin", name) == Some(*base))
}

/// The Kotlin class of the number type `primitive`.
fn kotlin_number<'db>(db: &'db dyn vlie_salsa::Db, primitive: PrimitiveType) -> InferTy<'db> {
    let ty = Type::new_primitive(db, primitive);
    InferTy::Resolved(crate::kotlin_view::kotlin_class_of_primitive(db, ty).unwrap_or(ty))
}
