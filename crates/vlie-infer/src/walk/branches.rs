// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The results of a Kotlin branching expression, which each meet what the
//! expression is given to: `if`, `when`, `try` and `?:`.

use vlie_hir::{Expr, ExprId};
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use crate::SubtypeChecker;
use crate::context::InferenceContext;

/// The expressions whose value `expr` can have: `expr` itself unless it
/// branches. A branch that ends in a jump is among them, with the type
/// `Nothing`.
pub(super) fn results<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> Vec<ExprId<'db>> {
    let mut found = Vec::new();
    let mut work = vec![expr];
    while let Some(e) = work.pop() {
        match &ctx.bwsm.body.exprs[e] {
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => work.extend([*then_branch, *else_branch]),
            Expr::Match { arms, .. } => work.extend(arms.iter().map(|arm| arm.body)),
            Expr::Try { body, catches, .. } => {
                work.push(*body);
                work.extend(catches.iter().map(|c| c.body));
            }
            Expr::Block {
                tail: Some(tail), ..
            } if e != expr => work.push(*tail),
            _ => found.push(e),
        }
    }
    found
}

/// Whether the Kotlin expression `value` branches and each of its results is
/// a `target`, though their common supertype is none: of `c` and `d`, both an
/// `A` and a `B`, one supertype alone stands for the branching expression.
pub(super) fn each_result_fits<'db>(
    ctx: &InferenceContext<'db>,
    value: ExprId<'db>,
    target: Type<'db>,
) -> bool {
    let results = results(ctx, value);
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
    results.as_slice() != [value]
        && results.into_iter().all(|e| {
            matches!(
                super::integer_literal::given_type(ctx, e),
                InferTy::Resolved(ty) if checker.is_assignable(ty, target)
            )
        })
}

/// The type of the Kotlin callable reference `value` where it isn't converted to a
/// function type: `KFunction1<Int, String>` for `::f`, `KProperty1<T, V>` or
/// `KMutableProperty1<T, V>` for a property reference, and the plain function
/// type when callable-reference adaptation was applied.
pub(crate) fn reference_type<'db>(
    ctx: &InferenceContext<'db>,
    value: ExprId<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    if super::flow::is_java(ctx)
        || !matches!(ctx.bwsm.body.exprs[value], Expr::MethodRef { .. })
        || !matches!(ty.kind(ctx.db), TypeKind::Function { .. })
    {
        return ty;
    }
    super::callable_ref::reflected_type_of_reference(ctx, value, ty)
}

/// [`reference_type`] of the value the block `body` has, or of `body` when
/// it is no block, where the value is kept: by a variable, a result or a type
/// parameter. A reference to an extension function is both its reflection
/// class and an extension function type, `KFunction2<Int, String, String> &
/// Int.(String) -> String`: it has the members of the one and is called on a
/// receiver as the other.
pub(super) fn reference_value_type<'db>(
    ctx: &InferenceContext<'db>,
    body: ExprId<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    let mut value = body;
    while let Some(tail) = super::block_value(&ctx.bwsm.body, value) {
        value = tail;
    }
    let reflected = reference_type(ctx, value, ty);
    let is_extension =
        matches!(ty.kind(ctx.db), TypeKind::Function { receiver, .. } if receiver.is_some());
    if !is_extension || reflected == ty {
        return reflected;
    }
    Type::new(
        ctx.db,
        TypeKind::Intersection(Box::new([reflected, ty])),
        Nullability::NotNull,
    )
}
