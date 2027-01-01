// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Constructs a candidate from the extension declaration reached by lookup.

use vlie_hir_queries::ExprId;
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_name_resolution::ResolvedName;

use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::{Candidate, Site};
use vlie_inference_overload_applicability::receiver_reachability::Reached;

/// The extension `name` as a candidate of a call on a value, its receiver
/// left out of its parameters: a file's facade class and a class file list it
/// first, as the method Java calls takes it.
pub fn candidate<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &Reached<'db>,
) -> Option<Candidate<'db>> {
    if matches!(
        name.name,
        ResolvedName::Local(_) | ResolvedName::Captured { .. }
    ) {
        return crate::bare_call_receiver_selection::candidate(ctx, expr, name);
    }
    declared_candidate(ctx, name, name.site(ctx))
}

/// The signature of a declared extension reached through `site`, excluding
/// its receiver parameter.
pub fn declared_candidate<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
    site: Site<'db>,
) -> Option<Candidate<'db>> {
    let mut candidate = Candidate::of(ctx, name, site)?;
    let (ResolvedName::Member {
        owner,
        member_index,
    }
    | ResolvedName::Extension {
        receiver: owner,
        member_index,
    }) = *name
    else {
        return Some(candidate);
    };
    let decl = ctx.type_decl(owner);
    let declared = match decl.kotlin_member(member_index).and_then(|m| m.function()) {
        Some(function) => function.value_parameters.len(),
        // A class file without Kotlin metadata doesn't say which parameters
        // are the source's own.
        None if decl.is_kotlin_file_facade(ctx.db) => candidate.params.len().saturating_sub(1),
        None => return Some(candidate),
    };
    if candidate.params.len() > declared {
        candidate.params.remove(0);
    }
    Some(candidate)
}
