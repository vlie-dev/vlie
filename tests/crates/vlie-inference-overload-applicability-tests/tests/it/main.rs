// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public call constraints, callable-reference signatures, functional descriptors, overload, and receiver checks tests.

use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::walk_query_hooks::{
    ResolveHooksProvider, SamFunctionShape, SamSignatureProvider,
};
use vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope;
use vlie_inference_overload_applicability::functional_descriptors::function_type;
use vlie_test_support as _;
use vlie_type_model::Type;

fn overload_sam_function_shape<'db>(
    ty: Type<'db>,
    ctx: &InferenceContext<'db>,
) -> Option<SamFunctionShape<'db>> {
    let f = function_type(ty, ctx)?;
    Some((f.receiver, f.params, f.ret, f.suspend))
}

inventory::submit! {
    SamSignatureProvider {
        sam_function_shape: overload_sam_function_shape,
    }
}

inventory::submit! {
    ResolveHooksProvider {
        resolve_type_ref_in_body_scope,
        kotlin_member_hidden: |_, _, _, _| false,
        resolve_narrow_target: |_, _| None,
    }
}

mod call_constraints;
mod callable_reference_signatures;
mod candidate_constraints;
mod common;
mod delegate_receiver_solving;
mod functional_descriptors;
mod member_type_lookup;
mod overload_selection;
mod receiver_applicability;
mod receiver_reachability;
mod source_extension_property;
