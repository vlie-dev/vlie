// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Non-recursive helpers for Kotlin statement lowering.
//!
//! Recursive statement lowering runs on the explicit heap stack in
//! `super::driver`.

use super::super::LoweringCtx;
use crate::{Expr, ExprId, UnaryOp};

/// Allocate an empty `Expr::Block` with no source pointer, used as the HIR body for
/// control structures whose body is syntactically absent (`if (c);`, `while (c);`, etc.).
pub(super) fn empty_block<'db>(ctx: &mut LoweringCtx<'db>) -> ExprId<'db> {
    ctx.alloc_expr(
        Expr::Block {
            stmts: Box::new([]),
            tail: None,
            label: None,
        },
        None,
    )
}

/// The loop's own exit test `if (!cond) break`, recorded in
/// `Body::loop_condition_tests`: what a `while`, a `do`-`while` and a `for`
/// leave their [`Expr::Loop`] through.
pub(super) fn break_unless<'db>(ctx: &mut LoweringCtx<'db>, cond: ExprId<'db>) -> ExprId<'db> {
    let break_expr = ctx.alloc_expr(
        Expr::Break {
            label: None,
            value: None,
        },
        None,
    );
    let not_cond = ctx.alloc_expr(
        Expr::UnaryOp {
            expr: cond,
            op: UnaryOp::Not,
        },
        None,
    );
    let if_break = ctx.alloc_expr(
        Expr::If {
            condition: not_cond,
            then_branch: break_expr,
            else_branch: None,
        },
        None,
    );
    ctx.loop_condition_tests.push(if_break);
    if_break
}
