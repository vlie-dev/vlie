// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `bare_call` in `vlie-infer-java-call`.

use vlie_hir::ExprId;
use vlie_resolve::ResolvedName;
use vlie_types::Type;

use vlie_infer_ctx::context::InferenceContext;


/// Declarations of one name in one layer.

/// The implicit receivers at `expr` that a bare name asks before it reaches
/// `found`, the declarations a lookup by name alone gives it, innermost
/// first: all those inside the one `found` is a member of. A local
/// declaration comes before every receiver.
pub fn receivers_before<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    found: &[ResolvedName<'db>],
) -> Vec<Type<'db>> {
    crate::receivers_tower::scoped_receivers_before(ctx, expr, found)
        .into_iter()
        .map(|receiver| receiver.ty)
        .collect()
}

