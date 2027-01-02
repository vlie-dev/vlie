// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Import of body constraints into a candidate's own constraint system, and
//! export of what the candidate contributes to the body.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_hir_queries::ExprId;
use vlie_inference_constraints::{Bound, BoundSource, InferenceSession, contains_unresolved_type};
use vlie_salsa::Db;
use vlie_type_model::{InferVarFlavour, InferVarId, Type, TypeKind};

use crate::context::InferenceContext;

/// Allocate a trial's variable for a stable invocation identity. Other
/// inference variables, including Java captures, have session-local IDs.
pub fn candidate_var<'db>(
    ctx: &InferenceContext<'db>,
    session: &mut InferenceSession<'db>,
    call: Option<ExprId<'db>>,
    index: usize,
) -> InferVarId {
    if let Some(call) = call
        && let Ok(index) = u8::try_from(index)
    {
        return session.postponed_alias(ctx.pcla.variable(call, u16::from(index)));
    }
    session.new_var(InferVarFlavour::Invocation)
}

/// Register the variables of all committed calls in the invocation's body
/// before reducing constraints, including calls with no proper bound yet.
pub fn register_body_variables<'db>(
    ctx: &InferenceContext<'db>,
    session: &mut InferenceSession<'db>,
    call: ExprId<'db>,
) {
    for id in ctx.pcla.body_variables(ctx, call) {
        session.postponed_alias(id);
    }
}

/// Every `BuilderReceiver` inference variable `ty` mentions, a class type's
/// arguments before its enclosing type and a warning enhancement last. Visits
/// each distinct part once on a stack of its own.
pub(super) fn builder_vars<'db>(db: &'db dyn Db, ty: Type<'db>) -> Vec<InferVarId> {
    let mut found = Vec::new();
    let mut visited = FxHashSet::default();
    let mut work = vec![ty];
    while let Some(part) = work.pop() {
        db.unwind_if_revision_cancelled();
        if !part.has_infer_var(db) || !visited.insert(part) {
            continue;
        }
        let first = work.len();
        match part.kind(db) {
            TypeKind::InferVar {
                id,
                flavour: InferVarFlavour::BuilderReceiver,
            } => found.push(*id),
            kind => kind.for_each_part(|inner| work.push(inner)),
        }
        work.extend(part.warning_enhancement(db).map(|enhanced| enhanced.ty));
        work[first..].reverse();
    }
    found
}

/// Replace `BuilderReceiver` variables in `ty` that already have local aliases
/// in `session`, without triggering additional component imports.
fn substitute_aliased_vars<'db>(
    db: &'db dyn Db,
    session: &InferenceSession<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    crate::utils::replace_infer_vars(db, ty, &|id, occurrence| {
        if matches!(
            occurrence.kind(db),
            TypeKind::InferVar {
                flavour: InferVarFlavour::BuilderReceiver,
                ..
            }
        ) && let Some(local) = session.known_postponed_alias(id)
        {
            return session
                .var_type(db, local)
                .with_top_nullability(db, occurrence.nullability(db));
        }
        occurrence
    })
}

/// Import related body variables into a candidate's own namespace and keep
/// their constraints alongside ordinary candidate constraints. Existing aliases
/// already belong to this candidate (possibly an enclosing or joined call).
fn import_component<'db>(
    ctx: &InferenceContext<'db>,
    session: &mut InferenceSession<'db>,
    id: InferVarId,
) {
    if session.known_postponed_alias(id).is_some() {
        return;
    }
    let component = ctx.pcla.component(ctx.db, &[id]);
    let mut imported = FxHashSet::default();
    for var in component.vars() {
        if session.known_postponed_alias(var.id).is_none() {
            session.postponed_alias(var.id);
            imported.insert(var.id);
        }
    }
    session.postponed_alias(id);
    for (external, bound) in component.pending_bounds() {
        if imported.contains(&external) {
            let ty = substitute_aliased_vars(ctx.db, session, bound.ty);
            if !contains_unresolved_type(ctx.db, ty) {
                let local = session.postponed_alias(external);
                session.push_bound(local, Bound { ty, ..bound });
            }
        }
    }
}

/// Substitute the trial variables for open body variables in a type read
/// outside the solver. Import its connected constraints before reduction.
pub fn translate_type<'db>(
    ctx: &InferenceContext<'db>,
    session: &mut InferenceSession<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    for id in builder_vars(ctx.db, ty) {
        import_component(ctx, session, id);
    }
    substitute_aliased_vars(ctx.db, session, ty)
}

/// Import the invocation's body bounds. Joined calls attribute these bounds
/// to the enclosing argument, and compound error types contribute nothing.
pub fn import_bounds<'db>(
    ctx: &InferenceContext<'db>,
    session: &mut InferenceSession<'db>,
    ids: &[InferVarId],
    recorded: &[(InferVarId, Bound<'db>)],
    source: Option<BoundSource>,
) {
    for &(external, bound) in recorded {
        let id = match session.known_postponed_alias(external) {
            Some(id) => id,
            None if ctx.pcla.session.var(external).is_some() => {
                import_component(ctx, session, external);
                session.postponed_alias(external)
            }
            None => {
                let Some(&id) = ids.get(crate::utils::postponed_var_index(external)) else {
                    continue;
                };
                id
            }
        };
        let ty = if crate::utils::is_java(ctx) {
            if bound.ty.has_infer_var(ctx.db) {
                continue;
            }
            bound.ty
        } else {
            translate_type(ctx, session, bound.ty)
        };
        if contains_unresolved_type(ctx.db, ty) {
            continue;
        }
        session.push_bound(
            id,
            Bound {
                ty,
                source: source.unwrap_or(bound.source),
                ..bound
            },
        );
    }
}

/// Capture a trial's direct reduced bounds before it resolves variables.
/// The enclosing body receives their directions and relations and derives
/// incorporated consequences again with the full set of constraints.
pub fn export_bounds<'db>(
    ctx: &InferenceContext<'db>,
    session: &InferenceSession<'db>,
) -> Vec<(InferVarId, Bound<'db>)> {
    let aliases: FxHashMap<_, _> = session
        .postponed_aliases()
        .map(|(external, local)| (local, external))
        .collect();
    let mut bounds = Vec::new();
    for var in session.vars() {
        let Some(&external) = aliases.get(&var.id) else {
            continue;
        };
        for bound in var.bounds.all() {
            if matches!(
                bound.source,
                BoundSource::Incorporated | BoundSource::IncorporatedFromDeclaredBound
            ) {
                continue;
            }
            let missing = std::cell::Cell::new(false);
            let ty = crate::utils::replace_infer_vars(ctx.db, bound.ty, &|id, occurrence| {
                let Some(&id) = aliases.get(&id) else {
                    missing.set(true);
                    return occurrence;
                };
                Type::new(
                    ctx.db,
                    TypeKind::InferVar {
                        id,
                        flavour: InferVarFlavour::BuilderReceiver,
                    },
                    occurrence.nullability(ctx.db),
                )
            });
            if !missing.get()
                && !contains_unresolved_type(ctx.db, ty)
                && !ty.has_transient_capture(ctx.db)
            {
                bounds.push((external, Bound { ty, ..*bound }));
            }
        }
    }
    bounds
}

/// Extract an instantiated open variable's proper substitution for publication.
pub fn substitutions<'db>(
    ctx: &InferenceContext<'db>,
    session: &InferenceSession<'db>,
    evidence: Option<&FxHashSet<InferVarId>>,
) -> Vec<(InferVarId, Type<'db>)> {
    let mut solved: Vec<_> = session
        .postponed_aliases()
        .filter_map(|(external, local)| {
            if evidence.is_some_and(|known| !known.contains(&local)) {
                return None;
            }
            let ty = session.substitute(ctx.db, session.var(local)?.instantiation?);
            (!contains_unresolved_type(ctx.db, ty) && !ty.has_solver_state(ctx.db))
                .then_some((external, ty))
        })
        .collect();
    solved.sort_by_key(|(id, _)| id.0);
    solved
}
