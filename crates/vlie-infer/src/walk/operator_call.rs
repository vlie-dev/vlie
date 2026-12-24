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
//! recorded at the operator expression as at a named call. An operator a
//! built-in class declares for its operands takes the result that
//! declaration states without a lookup.

use vlie_hir::{BinaryOp, Expr, ExprId, UnaryOp};
use vlie_resolve::ConventionName;
use vlie_types::{InferTy, PrimitiveType, Type, TypeKind};

use crate::context::{Expected, InferenceContext};

use super::drive::{PostStep, Step, push_post, sched_child_with_expected, sched_operand};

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

/// Schedule `operand`, the argument of the call that the operator
/// `operator` stands for, to run after the operand scheduled next, which
/// receives the call. A callback waits for the receiver's type, which says
/// what the callback takes. `standalone` is as in [`sched_operand`].
pub(super) fn schedule_argument<'db>(
    ctx: &InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    operator: ExprId<'db>,
    operand: ExprId<'db>,
    standalone: bool,
) {
    if super::flow::is_java(ctx) || !super::call::is_callback_argument(ctx, operand) {
        sched_operand(stack, operand, standalone);
    } else {
        push_post(stack, PostStep::OperatorCallback(operator));
    }
}

/// The step of the Kotlin operator `operator` once the operand that receives
/// its call is typed: schedule the callback operand with the type the called
/// function's parameter gives it, as a named call schedules an argument.
pub(super) fn post_receiver<'db>(
    ctx: &InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    operator: ExprId<'db>,
) {
    let (receiver, callback, conventions) = match ctx.bwsm.body.exprs[operator] {
        Expr::Index { base, index } => (base, index, [Some(ConventionName::Get.as_str()), None]),
        Expr::BinaryOp { lhs, rhs, op } => {
            let convention = left_receiver_convention(op).map(ConventionName::as_str);
            (lhs, rhs, [convention, None])
        }
        Expr::CompoundAssign { target, value, op } => {
            let (assign, plain) = super::assign_operator::operator_names(op).unzip();
            (target, value, [assign, plain])
        }
        _ => return,
    };
    // An operator the language defines itself, `a == { it }`, calls no
    // function that expects anything.
    if conventions.iter().all(Option::is_none) {
        sched_child_with_expected(stack, callback, Expected::Nothing);
        return;
    }
    let receiver_ty = ctx.expr_ty(receiver);
    let args = [callback];
    let expected = conventions.into_iter().flatten().find_map(|name| {
        let signature = super::func::resolve_call_signature(
            ctx,
            operator,
            Some(&receiver_ty),
            name,
            &args,
            &[None],
        )?;
        let disagree = super::func::positions_candidates_disagree_on(
            ctx,
            operator,
            Some(&receiver_ty),
            name,
            &args,
        );
        signature
            .into_iter()
            .next()
            .filter(|expected| !matches!(expected, Expected::Unknown))
            .filter(|_| disagree.first() != Some(&true))
    });
    let expected = expected.unwrap_or(Expected::Unknown);
    sched_child_with_expected(stack, callback, expected);
}

/// The type of the Kotlin operator expression `expr_id` as the call
/// `receiver.convention(args)` it stands for, its resolution recorded at
/// `expr_id`. `None`, leaving the operator to its own typing, when the
/// receiver's type is unknown, when the walk types the operator itself
/// ([`is_built_in`]), or when no function takes the call. The operator keeps
/// its own checks: what the call path would report for the call it stands
/// for isn't reported, because the operator's nullable receiver has its own
/// report (K12005) and a missing convention has kotlinc keys of its own.
pub(super) fn infer_operator_call<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: ExprId<'db>,
    convention: ConventionName,
    args: &[ExprId<'db>],
) -> Option<InferTy<'db>> {
    let receiver_ty = ctx.expr_ty(receiver);
    let arg_tys: Vec<InferTy<'db>> = args.iter().map(|&arg| ctx.expr_ty(arg)).collect();
    if is_unknown(ctx.db, &receiver_ty)
        || is_built_in(ctx.db, convention, &receiver_ty, arg_tys.first())
    {
        return None;
    }
    let reported = ctx.in_progress.diagnostics.len();
    let ty = if is_built_in_operand(ctx.db, &receiver_ty) {
        // A built-in class declares each operator for a few operand types, so
        // the call means one of those only when it takes the operand, and an
        // extension or nothing otherwise.
        let call = super::call::ReceiverCall {
            expr_id,
            method_name: convention.as_str(),
            args,
            arg_tys: &arg_tys,
            type_args: &[],
        };
        let receiver = super::overload::arg_type(ctx, &receiver_ty);
        let known = !arg_tys.iter().any(|arg| is_unknown(ctx.db, arg));
        known
            .then(|| super::invoke::operator_call(ctx, &call, receiver))
            .flatten()
            .or_else(|| Some(ctx.error_ty()))
    } else {
        let ty = super::call::infer_call_combine(
            ctx,
            expr_id,
            Some(receiver),
            convention.as_str(),
            args,
            &[],
        );
        let resolved = ctx
            .in_progress
            .call_resolutions
            .get(expr_id)
            .copied()
            .flatten()
            .is_some();
        resolved.then_some(ty)
    };
    ctx.in_progress.diagnostics.truncate(reported);
    ty
}

/// Whether nothing is known of the type `ty`.
fn is_unknown<'db>(db: &'db dyn vlie_salsa::Db, ty: &InferTy<'db>) -> bool {
    match ty {
        InferTy::Resolved(ty) => matches!(ty.kind(db), TypeKind::Error),
        InferTy::Var(_) => true,
        _ => false,
    }
}

/// Whether the walk types an operator on `ty` itself for some operands: a
/// literal, a number, `Boolean`, `Char` or `String`, as a Kotlin class or a
/// Java type.
fn is_built_in_operand<'db>(db: &'db dyn vlie_salsa::Db, ty: &InferTy<'db>) -> bool {
    matches!(ty, InferTy::Resolved(ty) if is_string(db, *ty))
        || number(db, ty).is_some()
        || is_unsigned(db, ty)
}

/// Whether the call of `convention` on `receiver` with the argument `arg` is
/// one the walk types itself ([`super::flow::binary_op_combine`],
/// [`built_in_sign`]):
/// a concatenation, arithmetic on two numbers of the same signedness, or on
/// a `Char`, the sign of a number, and the negation of a `Boolean`. A member
/// wins over an extension, so no declaration in scope changes its meaning.
fn is_built_in<'db>(
    db: &'db dyn vlie_salsa::Db,
    convention: ConventionName,
    receiver: &InferTy<'db>,
    arg: Option<&InferTy<'db>>,
) -> bool {
    use ConventionName as C;
    use PrimitiveType as P;
    let left = number(db, receiver);
    let is_arithmetic = |ty: Option<P>| ty.is_some_and(|ty| !matches!(ty, P::Boolean | P::Char));
    match (convention, arg) {
        (C::Plus, _) if matches!(receiver, InferTy::Resolved(ty) if is_string(db, *ty)) => true,
        (C::Plus | C::Minus | C::Times | C::Div | C::Rem, Some(arg)) => {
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
        _ => false,
    }
}

/// Whether `ty` is `kotlin.String` or `java.lang.String`.
pub(super) fn is_string<'db>(db: &'db dyn vlie_salsa::Db, ty: Type<'db>) -> bool {
    let TypeKind::Applied { base, .. } = ty.kind(db) else {
        return false;
    };
    base.is(db, vlie_salsa::WellKnownType::JavaLangString)
        || vlie_def::kotlin_builtin_type_id(db, "String") == Some(*base)
}

/// The type of the Kotlin prefix `+` or `-` on the built-in operand `ty`:
/// `Int` for a `Byte` or a `Short`, as `kotlin.Byte.unaryMinus` declares,
/// and the operand's own type otherwise.
pub(super) fn built_in_sign<'db>(ctx: &InferenceContext<'db>, ty: InferTy<'db>) -> InferTy<'db> {
    match number(ctx.db, &ty) {
        Some(PrimitiveType::Byte | PrimitiveType::Short) => {
            InferTy::Resolved(ctx.value_type(PrimitiveType::Int))
        }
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

/// Whether `ty` is an unsigned integer class.
fn is_unsigned<'db>(db: &'db dyn vlie_salsa::Db, ty: &InferTy<'db>) -> bool {
    matches!(ty, InferTy::Resolved(ty) if crate::kotlin_view::unsigned_name(db, *ty).is_some())
}
