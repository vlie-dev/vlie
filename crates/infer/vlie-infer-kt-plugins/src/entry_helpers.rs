// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `entry_helpers` in `vlie-infer-kt-plugins`.

use vlie_types::InferTy;

use vlie_infer_ctx::context::InferenceContext;

use crate::flow::infer_pat;

// ── Well-known TypeIds ────────────────────────────────────────────────────

/// Establish the types of lexical context parameter bindings.
pub fn bind_context_params<'db, Walk: vlie_infer_ctx::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    params: &[(vlie_hir::PatId<'db>, vlie_def::TypeRef)],
    at: Option<rowan::TextSize>,
) {
    for (pat, written) in params {
        let ty = vlie_infer_java_call::resolve::resolve_type_ref_in_body_scope(ctx, written, at);
        infer_pat::<Walk>(ctx, *pat, InferTy::Resolved(ty));
    }
}
