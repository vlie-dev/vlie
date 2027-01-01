// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks extension candidates for a language convention call.

use vlie_hir_queries::ExprId;
use vlie_type_model::Type;

use vlie_inference_context::context::InferenceContext;

use vlie_inference_candidate_preparation::delegate_extension_probe::extension_result;
use vlie_inference_candidate_mapping::operator_extension_lookup::{
    is_operator, operator_extension,
};

/// Whether an operator extension `name` without parameters in scope at `at`
/// takes `receiver`, a value that can be null.
pub fn extension_takes<'db>(
    ctx: &InferenceContext<'db>,
    at: ExprId<'db>,
    receiver: Type<'db>,
    name: &str,
) -> bool {
    crate::qualified_call_candidates::extensions_in_scope(ctx, at, name, receiver)
        .iter()
        .filter(|found| is_operator(ctx, found))
        .filter_map(|found| operator_extension(ctx, found))
        .any(|found| found.takes_arity(1) && extension_result(ctx, &found, receiver).is_some())
}
