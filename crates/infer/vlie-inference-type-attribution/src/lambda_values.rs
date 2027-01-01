// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether anything uses the value a Kotlin lambda gives.

use vlie_hir_queries::{Expr, ExprId};
use vlie_type_model::{Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// The Kotlin lambdas, typed as `expr_types` has them, whose function
/// type or functional interface returns no value.
pub fn discarded_lambda_values<'db>(
    ctx: &InferenceContext<'db>,
    expr_types: &[Option<Type<'db>>],
) -> Vec<ExprId<'db>> {
    if vlie_inference_context::utils::is_java(ctx) {
        return Vec::new();
    }
    let gives_unit = |ty: Type<'db>| {
        let ret = match ty.kind(ctx.db) {
            TypeKind::Function { ret, .. } => Some(*ret),
            _ => {
                vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(ty, ctx)
                    .map(|(_, ret)| ret)
            }
        };
        ret.is_some_and(|ret| vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, ret))
    };
    ctx.bwsm
        .body
        .exprs
        .iter()
        .filter(|(_, expr)| matches!(expr, Expr::Lambda { .. }))
        .filter_map(|(id, _)| {
            let slot = id.into_raw().into_u32() as usize;
            let own = expr_types.get(slot).copied().flatten();
            own.is_some_and(gives_unit).then_some(id)
        })
        .collect()
}
