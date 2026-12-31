// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Non-recursive helpers for Kotlin statement lowering.
//!
//! Recursive statement lowering runs on the explicit heap stack in
//! `super::driver`.

use super::super::LoweringCtx;
use crate::{Expr, ExprId};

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
