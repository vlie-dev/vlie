// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inference variables inside a type: their replacement, and the bounds the
//! walk records for them.

use rustc_hash::FxHashMap;
use vlie_hir_queries::ExprId;
use vlie_inference_constraints::{Bound, BoundKind, InferenceSession};
use vlie_salsa::Db;
use vlie_type_model::{InferVarId, Type, TypeKind};

use crate::context::InferenceContext;

/// Replace inference variables throughout `ty` with their solved bindings.
/// An id absent from `solved` becomes `TypeKind::Error`, so no inference
/// variable reaches a final, diagnostic-visible type (REQ-2401). Traverse
/// the stored bounds of captures to keep their self-placeholders acyclic.
///
/// Needed by the fixup phase (`InferenceContext::fixup`) for the
/// return-position postponed-variable design: a deferred lambda's own body
/// (`infer_lambda_deferred`, Phase 2 of the walk) can solve an id *after*
/// the call whose return type embedded it was already recorded (Phase 1
/// finishes the whole function body, including that recording, before
/// Phase 2 ever runs) — this re-walk is what lets the already-recorded
/// expression type catch up. Takes `db` directly rather than
/// `&InferenceContext` so the fixup phase (which is consuming `self`, with
/// `self.table` already mutably borrowed in the same loop) can call it
/// without a borrow conflict.
pub fn substitute_solved_infer_vars<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    solved: &FxHashMap<InferVarId, Type<'db>>,
) -> Type<'db> {
    // Any flavour, not just `BuilderReceiver`: invariant 2 of
    // `SPC-0570` ("Invariants") is that no inference variable escapes a
    // call's own resolution, so an unsolved one becomes `Error` here
    // rather than reaching `InferenceResult` or a diagnostic message.
    replace_infer_vars(db, ty, &|id, variable| {
        let solution = solved.get(&id).copied();
        let solution = solution.unwrap_or_else(|| Type::new_error(db));
        InferenceSession::occurrence(db, variable, solution)
    })
}

/// `ty` with each inference variable replaced by what `of` gives for the
/// variable and its type there.
pub fn replace_infer_vars<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    of: &dyn Fn(InferVarId, Type<'db>) -> Type<'db>,
) -> Type<'db> {
    if !ty.has_infer_var(db) {
        return ty;
    }
    let inside = |part: Type<'db>| replace_infer_vars(db, part, of);
    let replaced = match ty.kind(db) {
        TypeKind::InferVar { id, .. } => of(*id, ty),
        kind => Type::new(db, kind.map_parts(inside), ty.nullability(db)),
    };
    match ty.warning_enhancement(db) {
        Some(warning) => replaced.with_warning_enhancement(db, inside(warning.ty), warning.origin),
        None => replaced,
    }
}

/// Whether `ty` structurally contains *any* [`TypeKind::InferVar`] variable
/// (unlike `type_contains_postponed`, which checks for one specific id).
pub fn type_contains_any_postponed<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    ty.has_infer_var(ctx.db)
}

/// The type parameter index encoded in a postponed variable's identity.
pub(crate) fn postponed_var_index(id: InferVarId) -> usize {
    (id.0 & 255) as usize
}

/// Commit the attributed expression's bounds to the body's constraint
/// system. An equality to a proper type also informs implicit receivers.
pub fn record_postponed_bindings<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    bindings: Vec<(InferVarId, Bound<'db>)>,
) {
    let db = ctx.db;
    for (id, bound) in bindings {
        if !ctx.pcla.record(db, id, bound, expr) {
            continue;
        }
        if bound.kind == BoundKind::Equal && !bound.ty.has_solver_state(db) {
            crate::pcla::fix_implicit_receivers(ctx, id, bound.ty);
        }
    }
}
