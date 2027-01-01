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
