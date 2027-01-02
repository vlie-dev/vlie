// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public Kotlin `callsInPlace` contract resolution and narrow-place smart-cast stability contract tests.

use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::walk_query_hooks::{
    ResolveHooksProvider, SamFunctionShape, SamSignatureProvider,
};
use vlie_inference_contract_attribution_kotlin::narrow_places::resolve_narrow_target;
use vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope;
use vlie_inference_overload_applicability::functional_descriptors::function_type;
use vlie_test_support as _;
use vlie_type_model::Type;

fn contract_sam_function_shape<'db>(
    ty: Type<'db>,
    ctx: &InferenceContext<'db>,
) -> Option<SamFunctionShape<'db>> {
    let f = function_type(ty, ctx)?;
    Some((f.receiver, f.params, f.ret, f.suspend))
}

inventory::submit! {
    SamSignatureProvider {
        sam_function_shape: contract_sam_function_shape,
    }
}

fn resolve_narrow_target_hook<'db>(
    ctx: &InferenceContext<'db>,
    expr: vlie_hir_queries::ExprId<'db>,
) -> Option<vlie_hir_queries::NarrowTarget<'db>> {
    resolve_narrow_target::<narrow_places::StubWalk>(ctx, expr)
}

inventory::submit! {
    ResolveHooksProvider {
        resolve_type_ref_in_body_scope,
        kotlin_member_hidden: |_, _, _, _| false,
        resolve_narrow_target: resolve_narrow_target_hook,
    }
}

mod common;
mod contracts;
mod narrow_places;
