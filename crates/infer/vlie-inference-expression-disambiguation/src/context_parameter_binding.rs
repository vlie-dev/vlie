// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Binds context parameters to the resolved body types.

use vlie_type_model::InferTy;

use vlie_inference_context::context::InferenceContext;

use crate::patterns::infer_pat;

// ── Well-known TypeIds ────────────────────────────────────────────────────

/// Establish the types of lexical context parameter bindings.
pub fn bind_context_params<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    params: &[(vlie_hir_queries::PatId<'db>, vlie_item_tree::TypeRef)],
    at: Option<rowan::TextSize>,
) {
    for (pat, written) in params {
        let ty = vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(ctx, written, at);
        infer_pat::<Walk>(ctx, *pat, InferTy::Resolved(ty));
    }
}
