// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public bare, receiver, extension, Java argument, Kotlin candidate, property-invoke, and setter-access mapping tests.

use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::walk_query_hooks::{
    ResolveHooksProvider, SamFunctionShape, SamSignatureProvider,
};
use vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope;
use vlie_inference_overload_applicability::functional_descriptors::function_type;
use vlie_test_support as _;
use vlie_type_model::Type;

fn candidate_mapping_sam_function_shape<'db>(
    ty: Type<'db>,
    ctx: &InferenceContext<'db>,
) -> Option<SamFunctionShape<'db>> {
    let f = function_type(ty, ctx)?;
    Some((f.receiver, f.params, f.ret, f.suspend))
}

inventory::submit! {
    SamSignatureProvider {
        sam_function_shape: candidate_mapping_sam_function_shape,
    }
}

inventory::submit! {
    ResolveHooksProvider {
        resolve_type_ref_in_body_scope,
        kotlin_member_hidden: |_, _, _, _| false,
        resolve_narrow_target: |_, _| None,
    }
}

mod assignment_plugin_receiver_fit;
mod bare_candidate_mapping;
mod captured_type;
mod common;
mod extension_member_lookup;
mod extension_operator_cache_key;
mod extension_overload_mapping;
mod extension_property_receiver_fit;
mod java_argument_mapping;
mod kotlin_call_candidate;
mod kotlin_call_priority;
mod kotlin_candidate_members;
mod lambda_candidate_mapping;
mod mapped_members;
mod operator_extension_lookup;
mod property_assignment_types;
mod property_invoke_candidates;
mod receiver_call_candidates;
mod setter_access;
