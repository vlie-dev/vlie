// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `property` in `vlie-infer-flow`.

use vlie_hir::ExprId;
use vlie_types::{InferTy, Type};

use vlie_infer_ctx::context::InferenceContext;

use crate::flow::let_binding_type;

/// The property whose value or accessor the body under inference is.

/// Check the value `value` of the top-level or member property under
/// inference against the type it declares, as a local's initializer is.
pub fn check_value<'db>(
    ctx: &mut InferenceContext<'db>,
    declared: Type<'db>,
    value: ExprId<'db>,
    value_ty: InferTy<'db>,
) {
    let declared = Some(InferTy::Resolved(declared));
    let_binding_type(ctx, None, Some(value), declared, Some(value_ty));
}

