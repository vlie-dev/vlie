// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checked exceptions thrown by a Java lambda or method-reference argument
//! (delegated to `vlie-inference-diagnostics` via [`vlie_inference_context::walk_query_hooks`]).

use vlie_hir_queries::ExprId;
use vlie_type_model::Type;

use vlie_inference_context::context::InferenceContext;

/// The checked exceptions a lambda or method-reference argument can throw
/// (JLS 18.2.5).
pub fn callback_thrown<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
) -> Option<Vec<Type<'db>>> {
    vlie_inference_context::walk_query_hooks::callback_thrown(ctx, arg)
}
