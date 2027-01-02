// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public Java assignment, nullable receiver, lambda congruence, invocation check, and constructor selection tests.

use vlie_inference_context::context::{InferenceContext, resolve_type_ref_with_owner};
use vlie_inference_context::walk_query_hooks::{SamFunctionShape, SamSignatureProvider};
use vlie_test_support as _;
use vlie_type_model::{Type, TypeKind};
use vlie_type_relations::functional::{FunctionalShape, functional_shape};
use vlie_type_relations::member_parameters::declared_signature;
use vlie_type_relations::subtype_checker::SamDescriptorAdaptation;

/// Minimal link-time SAM signature provider for isolated unit tests of
/// `vlie-inference-invocation-checks` without linking `vlie-inference-bodies`.
fn test_sam_function_shape<'db>(
    ty: Type<'db>,
    ctx: &InferenceContext<'db>,
) -> Option<SamFunctionShape<'db>> {
    let TypeKind::Applied { base, args, outer } = ty.kind(ctx.db) else {
        return None;
    };
    let Some(FunctionalShape::Functional {
        method: (owner, member_index),
        ..
    }) = functional_shape(ctx.db, ctx.view, *base, ctx.sam_rule())
    else {
        return None;
    };
    let sig = declared_signature(ctx.db, ctx.view, owner, member_index)?;
    let adaptation = SamDescriptorAdaptation::new(ctx.db, ctx.view, owner, args, *outer)?;
    let resolve = |tr| {
        let t = resolve_type_ref_with_owner(ctx.db, ctx.fim(), tr, Some(owner));
        adaptation.adapt(ctx.db, ctx.view, t)
    };
    let params = sig.params.iter().map(resolve).collect();
    let ret = sig.ret.as_ref().map_or_else(|| ctx.unit_type(), resolve);
    Some((None, params, ret, false))
}

inventory::submit! {
    SamSignatureProvider {
        sam_function_shape: test_sam_function_shape,
    }
}

mod assignment_and_nullability_checks;
mod common;
mod functional_argument_checks;
mod invocation_checks;
mod java_polymorphic_argument_checks;
mod operator_diagnostic_range;
mod receiver_and_constructor_selection;
