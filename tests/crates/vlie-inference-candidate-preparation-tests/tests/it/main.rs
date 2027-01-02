// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public candidate preparation, Java/Kotlin call mapping, receiver members, and property lookup contract tests.

use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::walk_query_hooks::{
    ResolveHooksProvider, SamFunctionShape, SamSignatureProvider,
};
use vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope;
use vlie_inference_overload_applicability::functional_descriptors::function_type;
use vlie_test_support as _;
use vlie_type_model::Type;

fn candidate_prep_sam_function_shape<'db>(
    ty: Type<'db>,
    ctx: &InferenceContext<'db>,
) -> Option<SamFunctionShape<'db>> {
    let f = function_type(ty, ctx)?;
    Some((f.receiver, f.params, f.ret, f.suspend))
}

inventory::submit! {
    SamSignatureProvider {
        sam_function_shape: candidate_prep_sam_function_shape,
    }
}

inventory::submit! {
    ResolveHooksProvider {
        resolve_type_ref_in_body_scope,
        kotlin_member_hidden: |_, _, _, _| false,
        resolve_narrow_target: |_, _| None,
    }
}

mod bare_call_receiver_selection;
mod candidate_diagnostics;
mod candidate_preparation;
mod common;
mod delegate_extension_probe;
mod extension_candidate;
mod extension_property_lookup;
mod function_value_candidate;
mod java_property_lookup;
mod java_property_value;
mod kotlin_call_mapping;
mod kotlin_receiver_members;
mod mapped_member_projection;
mod member_property_receiver;
mod place_receivers;
mod value_member_lookup;
