// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Locates declaration and property scopes for an unqualified call.

use vlie_hir_queries::{ExprId, ScopeIdx};
use vlie_name_resolution::ResolvedName;

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::state::Candidate;

/// A property's call candidates at its own level and at the later level of
/// a top-level extension `invoke`.
#[derive(Default)]
pub struct PropertyCandidates<'db> {
    pub own: Vec<Candidate<'db>>,
    pub deferred: Vec<Candidate<'db>>,
}

/// Whether a body declares `name`, this one or one around its class.
pub fn is_local(name: &ResolvedName<'_>) -> bool {
    matches!(name, ResolvedName::Local(_) | ResolvedName::Captured { .. })
}

/// Scope of.
pub fn scope_of<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> ScopeIdx<'db> {
    let scopes = &ctx.bwsm.scopes;
    scopes
        .expr_scopes
        .get(&expr)
        .copied()
        .unwrap_or(scopes.root)
}
