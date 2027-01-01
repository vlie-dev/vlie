// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checked exceptions thrown by a Java lambda or method-reference argument
//! (delegated to `vlie-infer-checks` via [`vlie_infer_ctx::provider`]).

use vlie_hir::ExprId;
use vlie_types::Type;

use vlie_infer_ctx::context::InferenceContext;

/// The checked exceptions a lambda or method-reference argument can throw
/// (JLS 18.2.5).
pub fn callback_thrown<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
) -> Option<Vec<Type<'db>>> {
    vlie_infer_ctx::provider::callback_thrown(ctx, arg)
}
