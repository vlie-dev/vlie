// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finds the receiver scopes that precede an unqualified call candidate.

use vlie_hir_queries::ExprId;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::Type;

use vlie_inference_context::context::InferenceContext;

/// The implicit receivers at `expr` that a bare name asks before it reaches
/// `found`, the declarations a lookup by name alone gives it, innermost
/// first: all those inside the one `found` is a member of. A local
/// declaration comes before every receiver.
pub fn receivers_before<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    found: &[ResolvedName<'db>],
) -> Vec<Type<'db>> {
    vlie_inference_receiver_lookup::lexical_receiver_tower::scoped_receivers_before(
        ctx, expr, found,
    )
    .into_iter()
    .map(|receiver| receiver.ty)
    .collect()
}
