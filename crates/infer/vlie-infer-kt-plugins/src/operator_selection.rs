// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `operator_selection` in `vlie-infer-kt-plugins`.

use vlie_hir::ExprId;
use vlie_types::InferTy;

use vlie_infer_ctx::context::InferenceContext;


/// What an operator's call selects.

/// The arguments' types of an operator's call as selection reads them.
pub fn argument_types<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
) -> Vec<InferTy<'db>> {
    args.iter()
        .map(|&arg| crate::integer_literal::given_type(ctx, arg))
        .collect()
}

