// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public Kotlin/Java branch joining, call selection, diagnostics, operator selection, SAM, and unstable smartcast tests.

use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::walk_query_hooks::{
    ResolveHooksProvider, SamFunctionShape, SamSignatureProvider,
};
use vlie_inference_contract_attribution_kotlin::narrow_places::resolve_narrow_target;
use vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope;
use vlie_inference_overload_applicability::functional_descriptors::function_type;
use vlie_test_support as _;
use vlie_type_model::Type;

fn call_selection_sam_function_shape<'db>(
    ty: Type<'db>,
    ctx: &InferenceContext<'db>,
) -> Option<SamFunctionShape<'db>> {
    let f = function_type(ty, ctx)?;
    Some((f.receiver, f.params, f.ret, f.suspend))
}

fn call_selection_resolve_narrow_target<'db>(
    ctx: &InferenceContext<'db>,
    expr: vlie_hir_queries::ExprId<'db>,
) -> Option<vlie_hir_queries::NarrowTarget<'db>> {
    resolve_narrow_target::<common::StubWalk>(ctx, expr)
}

inventory::submit! {
    SamSignatureProvider {
        sam_function_shape: call_selection_sam_function_shape,
    }
}

inventory::submit! {
    ResolveHooksProvider {
        resolve_type_ref_in_body_scope,
        kotlin_member_hidden: |_, _, _, _| false,
        resolve_narrow_target: call_selection_resolve_narrow_target,
    }
}

mod branch_type_facts;
mod branch_type_join;
mod common;
mod delegate_operator_selection;
mod invoke_modifier_checks;
mod java_nullability_sam;
mod kotlin_call_applicability;
mod kotlin_call_diagnostics;
mod kotlin_call_selection;
mod postponed_argument_facts;
mod unstable_smartcast;
