// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Determines the argument types supplied to a conventional operator call.

use vlie_hir_queries::ExprId;
use vlie_type_model::InferTy;

use vlie_inference_context::context::InferenceContext;

/// The arguments' types of an operator's call as selection reads them.
pub fn argument_types<'db>(ctx: &InferenceContext<'db>, args: &[ExprId<'db>]) -> Vec<InferTy<'db>> {
    args.iter()
        .map(|&arg| crate::integer_literal::given_type(ctx, arg))
        .collect()
}
