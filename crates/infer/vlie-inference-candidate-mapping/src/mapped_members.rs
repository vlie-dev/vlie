// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Applicability of candidates on Kotlin receivers whose members are mapped from Java.

use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::{Candidate, Receiver, Site};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_type_model::Type;

/// Whether a call with `args` has the shape one of the extensions
/// `candidates` takes on `receiver`: `map.forEach { (k, v) -> }` is the
/// standard library's, and `map.forEach { k, v -> }` is Java's.
pub fn takes_shape<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    candidates: &[vlie_name_resolution::ResolvedName<'db>],
    expr: vlie_hir_queries::ExprId<'db>,
    args: &[vlie_hir_queries::ExprId<'db>],
) -> bool {
    let site = Site::Receiver(Receiver::written(receiver));
    candidates
        .iter()
        .filter_map(|name| {
            let mut candidate = if vlie_inference_type_attribution::invocation_types::is_extension_function(ctx, name) {
                let reached =
                    vlie_inference_overload_applicability::receiver_reachability::Reached::on_value(ctx, expr, name, receiver);
                let mut candidate = vlie_inference_candidate_preparation::extension_candidate::candidate(ctx, expr, &reached)?;
                candidate.called_on = Some(receiver);
                candidate
            } else {
                Candidate::of(ctx, name, site)?
            };
            vlie_inference_candidate_preparation::kotlin_call_mapping::apply_expected_argument_mapping(
                ctx,
                &mut candidate,
                expr,
                args,
            )
            .then_some(candidate)
        })
        .any(|c| vlie_inference_callback_attribution::method_reference_attribution::potentially_applicable(ctx, &c, args))
}
