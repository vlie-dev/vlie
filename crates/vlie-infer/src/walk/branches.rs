// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The results of a Kotlin branching expression, which each meet what the
//! expression is given to: `if`, `when`, and `try`.

use vlie_hir::{Expr, ExprId};
use vlie_types::{InferTy, Type};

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
    if results.is_empty() || results.as_slice() == [value] {
        return false;
    }
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
    results.into_iter().all(|e| {
        matches!(
            super::integer_literal::given_type(ctx, e),
            InferTy::Resolved(ty) if checker.is_assignable(ty, target)
        )
    })
}

#[cfg(test)]
mod tests {
    use vlie_def::ItemLoc;
    use vlie_hir::FunctionLoc;
    use vlie_resolve::import_map::file_import_map;
    use vlie_salsa::TestDb;

    use super::*;

    #[test]
    fn empty_when_returns_false_from_each_result_fits() {
        let (mut fixture, sf) = TestDb::single_kotlin("fun f() { when {} }");
        fixture.seal_workspace();
        let db = fixture.db();
        let func = FunctionLoc::of_member(db, sf.file_id(db), ItemLoc::top_level(0), 0);
        let body = vlie_hir::function_body(db, func);
        let imports = file_import_map(db, sf);
        let mut ctx = InferenceContext::new(db, func, body, imports);
        super::super::entry::walk_body(&mut ctx);
        let when_expr = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| matches!(e, Expr::Match { .. }).then_some(id))
            .expect("empty when should lower to Expr::Match");
        let target = crate::kotlin_view::top_class(db, ctx.view);
        assert!(
            !each_result_fits(&ctx, when_expr, target),
            "empty when must not vacuously fit a target type"
        );
    }
}
