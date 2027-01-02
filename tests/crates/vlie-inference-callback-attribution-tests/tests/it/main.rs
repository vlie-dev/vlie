// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public lambda target, deferred callback compatibility, implicit `it`, throws, and method-reference attribution tests.

use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::walk_query_hooks::{SamFunctionShape, SamSignatureProvider};
use vlie_inference_overload_applicability::functional_descriptors::function_type;
use vlie_test_support as _;
use vlie_type_model::Type;

fn callback_sam_function_shape<'db>(
    ty: Type<'db>,
    ctx: &InferenceContext<'db>,
) -> Option<SamFunctionShape<'db>> {
    let f = function_type(ty, ctx)?;
    Some((f.receiver, f.params, f.ret, f.suspend))
}

inventory::submit! {
    SamSignatureProvider {
        sam_function_shape: callback_sam_function_shape,
    }
}

mod callable_ref_target;
mod common;
mod deferred_lambda_compatibility;
mod function_throws;
mod implicit_parameter_entry;
mod method_reference_attribution;
