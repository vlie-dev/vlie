// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks that an attributed value is compatible with the declaring property type.

use vlie_hir_queries::ExprId;
use vlie_type_model::{InferTy, Type};

use vlie_inference_context::context::InferenceContext;

use crate::statement_attribution::let_binding_type;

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
