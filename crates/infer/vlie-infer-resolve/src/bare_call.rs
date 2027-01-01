// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `bare_call` in `vlie-infer-resolve`.

use vlie_hir::{ExprId, ScopeIdx};
use vlie_resolve::ResolvedName;

use vlie_infer_ctx::context::InferenceContext;

use vlie_infer_ctx::state::Candidate;

/// Declarations of one name in one layer.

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

