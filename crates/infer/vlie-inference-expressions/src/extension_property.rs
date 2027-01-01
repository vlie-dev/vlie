// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `extension_property` in `vlie-inference-expressions`.

use vlie_inference_overload_applicability::candidate::CandidateOps as _;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::Type;

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::state::Candidate;
use vlie_inference_call_completion_kotlin::kotlin_call_selection::KotlinSelection;

/// The property of `level` whose extension receiver is the most specific, by
/// the rule that selects among overloaded functions (Kotlin specification,
/// "Choosing the most specific candidate from the overload candidate set").
/// The first one stands for an ambiguous level.
pub fn most_specific<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    names: &[ResolvedName<'db>],
    dispatch: Option<Type<'db>>,
    receiver: Type<'db>,
) -> Option<ResolvedName<'db>> {
    let first = names.first()?.clone();
    if names.len() == 1 {
        return Some(first);
    }
    let candidates = names
        .iter()
        .filter_map(|name| Candidate::extension_property(ctx, name, dispatch))
        .collect();
    Some(
        KotlinSelection::among::<Walk>(ctx, candidates, &[receiver], &[])
            .applicable_candidate()
            .map_or(first, |candidate| candidate.name.clone()),
    )
}
