// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The results of a Kotlin branching expression, which each meet what the
//! expression is given to: `if`, `when`, and `try`.

use vlie_hir_queries::{Expr, ExprId};
use vlie_type_model::{InferTy, Type};

use vlie_inference_context::context::InferenceContext;
use vlie_type_relations::SubtypeChecker;

/// The expressions whose value `expr` can have: `expr` itself unless it
/// branches. A branch that ends in a jump is among them, with the type
/// `Nothing`.
pub fn results<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> Vec<ExprId<'db>> {
    let mut root = expr;
    while let Expr::Annotated { expr: inner, .. } = ctx.bwsm.body.exprs[root] {
        root = inner;
    }
    let mut work = Vec::new();
    // An annotation alone does not make an expression branch.
    if !push_results(ctx, root, false, &mut work) {
        return vec![expr];
    }
    let mut found = Vec::new();
    while let Some(e) = work.pop() {
        if !push_results(ctx, e, true, &mut work) {
            found.push(e);
        }
    }
    found
}

/// Add the immediate values of a branch or transparent wrapper to a
/// worklist; true if expanded.
pub(crate) fn push_results<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    unwrap_block: bool,
    work: &mut Vec<ExprId<'db>>,
) -> bool {
    match &ctx.bwsm.body.exprs[expr] {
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
        } if unwrap_block => work.push(*tail),
        Expr::Annotated { expr: inner, .. } => work.push(*inner),
        _ => return false,
    }
    true
}

/// Whether the Kotlin expression `value` branches and each of its results is
/// a `target`, though their common supertype is none: of `c` and `d`, both an
/// `A` and a `B`, one supertype alone stands for the branching expression.
pub fn each_result_fits<'db>(
    ctx: &InferenceContext<'db>,
    value: ExprId<'db>,
    target: Type<'db>,
) -> bool {
    let results = results(ctx, value);
    if results.is_empty() || results.as_slice() == [value] {
        return false;
    }
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
    results.into_iter().all(|e| {
        matches!(
            crate::integer_literal::given_type(ctx, e),
            InferTy::Resolved(ty) if checker.is_assignable(ty, target)
        )
    })
}
