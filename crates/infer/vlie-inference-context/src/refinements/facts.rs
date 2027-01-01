// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Flow facts read from the current body inference context.

use vlie_hir_queries::ExprId;
use vlie_inference_refinements::facts::{is_null_expr, is_null_only_type, place_read};

use crate::context::InferenceContext;

/// Whether `expr` has a resolved, non-null Kotlin `Boolean` type (so a failed
/// `== true` test guarantees `false`, and a failed `== false` test guarantees
/// `true`).
pub fn is_non_null_bool<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> bool {
    let db = ctx.db;
    matches!(
        ctx.expr_ty(expr),
        vlie_type_model::InferTy::Resolved(t)
            if !t.has_error(db)
                && t.nullability(db) == vlie_type_model::Nullability::NotNull
                && vlie_type_views::kotlin_view::primitive_of(db, t)
                    == Some(vlie_type_model::PrimitiveType::Boolean)
    )
}

/// Whether `operand` is guaranteed to evaluate to `null` (literal `null` or
/// nullable `Nothing?` in Kotlin).
pub fn is_null_value<'db>(ctx: &InferenceContext<'db>, operand: ExprId<'db>) -> bool {
    if is_null_expr(operand, &ctx.bwsm.body.exprs) {
        return true;
    }
    if ctx.fim().language == vlie_core::Language::Java {
        return false;
    }
    let read = place_read(&ctx.bwsm.body, operand);
    if ctx
        .in_progress
        .pending_local_smartcasts
        .get(&read)
        .is_some_and(|local| {
            ctx.local_read_unstable(local.owner, local.binding, &local.read, |lambda| {
                ctx.in_place_closures.contains(&lambda)
            })
        })
    {
        return false;
    }
    let Some(ty) = ctx.table.peek_resolved(&ctx.expr_ty(operand), ctx.db) else {
        return false;
    };
    is_null_only_type(ctx.db, ty)
}
