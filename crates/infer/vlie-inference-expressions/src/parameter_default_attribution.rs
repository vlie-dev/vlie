// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Attributes a parameter default against its declared type.

use vlie_type_model::InferTy;

use vlie_inference_context::context::{Expected, InferenceContext};

// ── Well-known TypeIds ────────────────────────────────────────────────────

/// Type the default value `default` of the parameter `pat` against the
/// parameter's type, as a local's initializer is typed against the local's.
pub fn infer_param_default<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    pat: vlie_hir_queries::PatId<'db>,
    default: vlie_hir_queries::ExprId<'db>,
) {
    let declared = match &ctx.bwsm.body.pats[pat] {
        vlie_hir_queries::Pat::Bind { binding, .. } => ctx.binding_types.get(binding).cloned(),
        _ => None,
    };
    ctx.push_expected(Expected::of_argument(declared.clone()));
    let value_ty = Walk::infer_expr(ctx, default);
    ctx.pop_expected();
    if let Some(InferTy::Resolved(declared)) = declared {
        crate::property_value_checks::check_value(ctx, declared, default, value_ty);
    }
}
