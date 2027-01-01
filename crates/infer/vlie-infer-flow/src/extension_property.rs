// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `extension_property` in `vlie-infer-flow`.

use vlie_infer_kt_lookup::candidate::CandidateOps as _;
use vlie_resolve::ResolvedName;
use vlie_types::Type;

use vlie_infer_ctx::context::InferenceContext;

use vlie_infer_ctx::state::Candidate;
use vlie_infer_kt_conventions::kotlin_call_selection::KotlinSelection;

/// A selected extension property and its type through both receivers.

/// The property of `level` whose extension receiver is the most specific, by
/// the rule that selects among overloaded functions (Kotlin specification,
/// "Choosing the most specific candidate from the overload candidate set").
/// The first one stands for an ambiguous level.
pub fn most_specific<'db, Walk: vlie_infer_ctx::ExprWalk<'db>>(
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

