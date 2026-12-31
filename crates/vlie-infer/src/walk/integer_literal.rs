// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin's untyped integer constants: which expressions are one, and the
//! integer literal type each brings to a call's argument or an initializer.

use vlie_hir::{BinaryOp, Expr, ExprId, LiteralKind, UnaryOp};
use vlie_salsa::WellKnownType;
use vlie_types::{InferTy, IntegerConstant, Nullability, PrimitiveType, Type, TypeKind};

use crate::context::InferenceContext;
use crate::subtype_checker::integer_literal::common_constant;

/// The functions of `kotlin.Int` that, called on an untyped constant with
/// untyped constants, give another one.
const CONSTANT_FUNCTIONS: [&str; 14] = [
    "plus",
    "minus",
    "times",
    "div",
    "rem",
    "and",
    "or",
    "xor",
    "shl",
    "shr",
    "ushr",
    "unaryPlus",
    "unaryMinus",
    "inv",
];

/// The type of the Kotlin integer literal `value`: untyped while an `Int`
/// holds it, and `Long` past that.
pub(super) fn literal_type<'db>(ctx: &InferenceContext<'db>, value: i64) -> InferTy<'db> {
    if super::flow::is_java(ctx) || i32::try_from(value).is_ok() {
        InferTy::IntLiteral
    } else {
        InferTy::Resolved(ctx.value_type(PrimitiveType::Long))
    }
}

/// The type of `-operand` where `operand` is the literal `2147483648`, whose
/// negation an `Int` holds though the literal is a `Long`.
pub(super) fn negated_minimum<'db>(
    ctx: &InferenceContext<'db>,
    operand: ExprId<'db>,
) -> Option<InferTy<'db>> {
    matches!(
        &ctx.bwsm.body.exprs[operand],
        Expr::Literal(l) if matches!(l.kind, LiteralKind::Int(v) if v == -i64::from(i32::MIN))
    )
    .then_some(InferTy::IntLiteral)
}

/// Whether the call of `name` on `receiver` with `args` is an operator on
/// untyped constants, whose result is one too.
pub(super) fn is_constant_call<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Option<ExprId<'db>>,
    name: &str,
    args: &[ExprId<'db>],
) -> bool {
    let untyped = |e: ExprId<'db>| matches!(ctx.expr_ty(e), InferTy::IntLiteral);
    !super::flow::is_java(ctx)
        && CONSTANT_FUNCTIONS.contains(&name)
        && receiver.is_some_and(untyped)
        && args.len() <= 1
        && args.iter().all(|a| untyped(*a))
}

/// The integer literal type of `constant`.
fn literal<'db>(ctx: &InferenceContext<'db>, constant: IntegerConstant) -> InferTy<'db> {
    InferTy::Resolved(Type::new(
        ctx.db,
        TypeKind::IntegerLiteral(constant),
        Nullability::NotNull,
    ))
}

/// What the Kotlin expression `expr` brings to the parameter or variable it
/// is given to: its integer literal type where it is an untyped constant, or
/// a branching expression that gives only those, and its own type otherwise.
pub(super) fn given_type<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> InferTy<'db> {
    let ty = ctx.expr_ty(expr);
    if super::flow::is_java(ctx) {
        return ty;
    }
    let constant = match &ty {
        InferTy::IntLiteral => Some(IntegerConstant {
            value: constant(ctx, expr),
            unsigned: false,
        }),
        InferTy::Resolved(t) if t.is_bare(ctx.db, WellKnownType::KotlinUInt) => {
            unsigned_constant(ctx, expr)
        }
        _ => None,
    };
    constant.map_or(ty, |constant| literal(ctx, constant))
}

/// A callback first attributed with common overload inputs has no expected
/// result. Keep its untyped constant exits available when testing each
/// candidate's numeric result type. Other typed expression exits must
/// already fit the target, and no explicitly typed `fun` is converted.
pub(super) fn contextual_lambda_type<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
    formal: Type<'db>,
    actual: Type<'db>,
) -> Option<Type<'db>> {
    use crate::subtype_checker::integer_literal::is_integer_type;

    let exits = ctx.lambda_value_exits.get(&lambda)?;
    let target = super::call::callback_return_type(ctx, formal)?;
    let TypeKind::Function {
        receiver,
        params,
        ret,
        suspend,
    } = actual.kind(ctx.db)
    else {
        return None;
    };
    let numeric = |ty| is_integer_type(ctx.db, ty, false) || is_integer_type(ctx.db, ty, true);
    if exits.frame_target.is_some()
        || *ret == target
        || ctx.bwsm.is_function_expression(lambda)
        || !numeric(target)
        || !(numeric(*ret) || matches!(ret.kind(ctx.db), TypeKind::IntegerLiteral(_)))
    {
        return None;
    }
    let mut has_literal = false;
    let mut checker = crate::SubtypeChecker::new(ctx.db, ctx.view);
    for &exit in exits.returns.iter().chain(&exits.tails) {
        let ty = super::overload::arg_type(ctx, &given_type(ctx, exit));
        has_literal |= matches!(ty.kind(ctx.db), TypeKind::IntegerLiteral(_));
        if !checker.is_subtype(ty, target) {
            return None;
        }
    }
    if !has_literal {
        return None;
    }
    Some(Type::new(
        ctx.db,
        TypeKind::Function {
            receiver: *receiver,
            params: params.clone(),
            ret: target.with_top_nullability(ctx.db, ret.nullability(ctx.db)),
            suspend: *suspend,
        },
        actual.nullability(ctx.db),
    ))
}

/// Publish the selected numeric callback's result and literal contexts,
/// including the enclosing block type. Candidate probes never mutate these
/// facts; the selected invocation alone supplies the final result target.
pub(super) fn finish_contextual_lambda<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    formal: Type<'db>,
) {
    let InferTy::Resolved(actual) = ctx.expr_ty(lambda) else {
        return;
    };
    let Some(adapted) = contextual_lambda_type(ctx, lambda, formal, actual) else {
        return;
    };
    let Some(target) = super::call::callback_return_type(ctx, formal) else {
        return;
    };
    let TypeKind::Function { ret, .. } = adapted.kind(ctx.db) else {
        return;
    };
    let literal_target = target.with_top_nullability(ctx.db, Nullability::NotNull);
    let Some(exits) = ctx.lambda_value_exits.get(&lambda).cloned() else {
        return;
    };
    for exit in exits.returns.into_iter().chain(exits.tails) {
        let given = super::overload::arg_type(ctx, &given_type(ctx, exit));
        if matches!(given.kind(ctx.db), TypeKind::IntegerLiteral(_)) {
            ctx.in_progress
                .contextual_integer_types
                .insert(exit, literal_target);
            ctx.in_progress
                .record_expr(exit, InferTy::Resolved(literal_target));
        }
    }
    if let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] {
        let mut block = body;
        while let Expr::Block {
            tail: Some(next), ..
        } = ctx.bwsm.body.exprs[block]
        {
            ctx.in_progress.record_expr(block, InferTy::Resolved(*ret));
            block = next;
        }
    }
    ctx.lambda_targets.insert(lambda, target);
    ctx.in_progress
        .record_expr(lambda, InferTy::Resolved(adapted));
}

/// Preserve the concrete numeric context for editor transformations that
/// move a constant out of it. The walk still uses the untyped constant for
/// overload selection and the standalone expression type remains unchanged.
pub(super) fn record_contextual_type<'db>(ctx: &mut InferenceContext<'db>, expr: ExprId<'db>) {
    if super::flow::is_java(ctx) {
        return;
    }
    let Some(ty) = ctx.in_progress.expr_tys.get(expr) else {
        return;
    };
    if !ctx.in_progress.contextual_integer_types.is_empty() {
        ctx.in_progress.contextual_integer_types.remove(&expr);
    }
    if !matches!(ty, InferTy::IntLiteral)
        && !matches!(ty, InferTy::Resolved(t) if matches!(t.kind(ctx.db), TypeKind::IntegerLiteral(_)) || t.is_bare(ctx.db, WellKnownType::KotlinUInt))
    {
        return;
    }
    let crate::context::Expected::Type(InferTy::Resolved(target)) = ctx.expected() else {
        return;
    };
    let target = target.with_top_nullability(ctx.db, Nullability::NotNull);
    if !crate::subtype_checker::integer_literal::is_integer_type(ctx.db, target, false)
        && !crate::subtype_checker::integer_literal::is_integer_type(ctx.db, target, true)
    {
        return;
    }
    let InferTy::Resolved(given) = given_type(ctx, expr) else {
        return;
    };
    let TypeKind::IntegerLiteral(constant) = given.kind(ctx.db) else {
        return;
    };
    if target != crate::subtype_checker::integer_literal::default_type(ctx.db, ctx.view, *constant)
        && crate::SubtypeChecker::new(ctx.db, ctx.view).is_subtype(given, target)
    {
        ctx.in_progress
            .contextual_integer_types
            .insert(expr, target);
    }
}

/// The type the operand `ty` of a Kotlin branching expression has beside
/// another: an integer literal type for an untyped constant.
pub(super) fn operand_type<'db>(
    ctx: &InferenceContext<'db>,
    ty: &InferTy<'db>,
) -> Option<Type<'db>> {
    let ty = match ty {
        InferTy::IntLiteral => &literal(
            ctx,
            IntegerConstant {
                value: None,
                unsigned: false,
            },
        ),
        ty => ty,
    };
    match ty {
        InferTy::Resolved(t) => Some(*t),
        _ => None,
    }
}

/// The untyped constant the expression `expr` of type `UInt` is: a literal
/// with the suffix `u`, a branching expression that gives only those, or an
/// operator on them, whose result has no value. `None` where `expr` reads
/// anything that has a type of its own.
fn unsigned_constant<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<IntegerConstant> {
    let mut found: Option<IntegerConstant> = None;
    let mut work = vec![(expr, true)];
    while let Some((e, valued)) = work.pop() {
        match &ctx.bwsm.body.exprs[e] {
            Expr::Literal(l) if let LiteralKind::UInt(value) = l.kind => {
                let value = i64::from(u32::try_from(value).ok()?);
                let constant = IntegerConstant {
                    value: valued.then_some(value),
                    unsigned: true,
                };
                found = match found {
                    None => Some(constant),
                    Some(other) => common_constant(other, constant),
                };
            }
            Expr::Annotated { expr, .. } => work.push((*expr, valued)),
            Expr::BinaryOp {
                lhs,
                rhs,
                op: BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod,
            } => work.extend([(*lhs, false), (*rhs, false)]),
            Expr::Call {
                receiver: Some(receiver),
                method_name,
                args,
                ..
            } => {
                match (method_name.as_str(), &**args) {
                    ("inv", []) => {}
                    ("plus" | "minus" | "times" | "div" | "rem" | "and" | "or" | "xor", [arg]) => {
                        work.push((*arg, false));
                    }
                    ("shl" | "shr", [arg]) if matches!(ctx.expr_ty(*arg), InferTy::IntLiteral) => {}
                    _ => return None,
                }
                work.push((*receiver, false));
            }
            _ => {
                let results = super::branches::results(ctx, e);
                if results.as_slice() != [e] {
                    work.extend(results.into_iter().map(|r| (r, valued)));
                } else if !matches!(ctx.expr_ty(e), InferTy::Resolved(t)
                    if matches!(t.kind(ctx.db), TypeKind::Never))
                {
                    return None;
                }
            }
        }
    }
    found
}

/// The value of the untyped constant `expr`: a literal with its signs, or
/// the one that stands for every result of a branching expression. `None`
/// for the result of an operator, which has no value of its own here.
fn constant<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> Option<i64> {
    let body = &ctx.bwsm.body;
    let mut found: Option<IntegerConstant> = None;
    let mut work = vec![(expr, 1_i64)];
    while let Some((e, sign)) = work.pop() {
        match &body.exprs[e] {
            Expr::Literal(literal) if let LiteralKind::Int(value) = literal.kind => {
                let value = i32::try_from(value.checked_mul(sign)?).ok()?;
                let constant = IntegerConstant {
                    value: Some(i64::from(value)),
                    unsigned: false,
                };
                found = match found {
                    None => Some(constant),
                    Some(other) => common_constant(other, constant),
                };
            }
            Expr::UnaryOp { op, expr } => match op {
                UnaryOp::Neg => work.push((*expr, -sign)),
                UnaryOp::Plus => work.push((*expr, sign)),
                UnaryOp::Not | UnaryOp::BitNot => return None,
            },
            Expr::Annotated { expr, .. } => work.push((*expr, sign)),
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => work.extend([(*then_branch, sign), (*else_branch, sign)]),
            Expr::Block {
                tail: Some(tail), ..
            } => work.push((*tail, sign)),
            Expr::Match { arms, .. } => work.extend(arms.iter().map(|arm| (arm.body, sign))),
            Expr::Try { body, catches, .. } => {
                work.push((*body, sign));
                work.extend(catches.iter().map(|c| (c.body, sign)));
            }
            Expr::Elvis { expr, fallback } => work.extend([(*expr, sign), (*fallback, sign)]),
            // A branch that ends in a jump gives no value.
            _ if !matches!(ctx.expr_ty(e), InferTy::IntLiteral) => {}
            _ => return None,
        }
    }
    found?.value
}

#[cfg(test)]
mod tests {
    use vlie_def::ItemLoc;
    use vlie_hir::FunctionLoc;
    use vlie_resolve::import_map::file_import_map;
    use vlie_salsa::TestDb;

    use super::*;

    #[test]
    fn constant_extracts_value_from_null_elvis() {
        let (mut fixture, sf) = TestDb::single_kotlin("fun f() { val x = null ?: 1 }");
        fixture.seal_workspace();
        let db = fixture.db();
        let func = FunctionLoc::of_member(db, sf.file_id(db), ItemLoc::top_level(0), 0);
        let body = vlie_hir::function_body(db, func);
        let imports = file_import_map(db, sf);
        let mut ctx = InferenceContext::new(db, func, body, imports);
        super::super::entry::walk_body(&mut ctx);
        let elvis = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| matches!(e, Expr::Elvis { .. }).then_some(id))
            .expect("elvis expression present");
        assert_eq!(constant(&ctx, elvis), Some(1));
    }

    #[test]
    fn unsigned_constant_accepts_zero_arg_inv() {
        let mut fixture = TestDb::new();
        fixture.add_kotlin("package kotlin\nclass UInt { fun inv(): UInt = this }");
        let (sf, file_id) = fixture.add_kotlin("fun f() { val x = 1u.inv() }");
        fixture.seal_workspace();
        let db = fixture.db();
        let func = FunctionLoc::of_member(db, file_id, ItemLoc::top_level(0), 0);
        let body = vlie_hir::function_body(db, func);
        let imports = file_import_map(db, sf);
        let mut ctx = InferenceContext::new(db, func, body, imports);
        super::super::entry::walk_body(&mut ctx);
        let inv_call = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| {
                matches!(e, Expr::Call { method_name, .. } if method_name == "inv").then_some(id)
            })
            .expect("1u.inv() call present");
        assert_eq!(
            unsigned_constant(&ctx, inv_call),
            Some(IntegerConstant {
                value: None,
                unsigned: true,
            })
        );
    }
}
