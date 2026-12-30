// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Builder inference constraint import and publication.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_hir::ExprId;
use vlie_types::{InferTy, InferVarFlavour, InferVarId, Type, TypeKind};

use crate::context::InferenceContext;
use crate::infer::kotlin::KotlinPolicy;
use crate::infer::{Bound, BoundKind, BoundSource, CompletionMode, InferenceSession, KotlinCompletionMode};

/// The common base of the candidate constraint systems in postponed bodies.
/// Variables retain their call-site identities while pending constraints are
/// owned by the inference engine, including constraints between calls.
#[derive(Clone)]
pub(crate) struct Pcla<'db> {
    session: InferenceSession<'db>,
    completed: FxHashMap<InferVarId, Type<'db>>,
    committed_calls: FxHashSet<ExprId<'db>>,
}

impl<'db> Pcla<'db> {
    /// A body's constraint storage, kept open until its calls are completed.
    pub(crate) fn new(view: vlie_def::ClassViewKey<'db>) -> Self {
        let mut session = InferenceSession::new(view);
        session.nullable_occurrences = true;
        Self { session, completed: FxHashMap::default(), committed_calls: FxHashSet::default() }
    }

    /// The pending constraints directly targeting a postponed variable.
    pub(super) fn bounds(&self, id: InferVarId) -> impl Iterator<Item = Bound<'db>> + '_ {
        self.session.queued_bounds_for(id)
    }

    /// Whether this body has contributed any postponed constraints.
    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.session.pending_bounds().next().is_none()
    }

    /// Register all variable occurrences before adding a constraint to the
    /// base system. The candidate receives a copy for incorporation.
    fn register_type(&mut self, db: &'db dyn vlie_salsa::Db, ty: Type<'db>) {
        let referenced = std::cell::RefCell::new(Vec::new());
        super::call::replace_infer_vars(db, ty, &|id, occurrence| {
            if matches!(occurrence.kind(db), TypeKind::InferVar { flavour: InferVarFlavour::BuilderReceiver, .. }) {
                referenced.borrow_mut().push(id);
            }
            occurrence
        });
        for id in referenced.into_inner() {
            self.session.register_var(id, InferVarFlavour::BuilderReceiver);
        }
    }

    /// Commit a bound from an attributed expression to the body system.
    pub(super) fn record(
        &mut self,
        db: &'db dyn vlie_salsa::Db,
        id: InferVarId,
        mut bound: Bound<'db>,
        expr: ExprId<'db>,
        from_literal: bool,
    ) -> bool {
        if bound.ty.has_error(db) {
            return false;
        }
        let literal = |known: Bound<'db>| matches!(known.source, BoundSource::BuilderLiteral(_));
        if bound.kind == BoundKind::Equal && super::call::names_integer_type(db, bound.ty) {
            self.session.discard_pending_bounds(id, |known| literal(known) && known.kind == BoundKind::Lower);
        } else if from_literal && bound.kind == BoundKind::Lower && self.bounds(id).any(|known| {
            known.kind == BoundKind::Equal && super::call::names_integer_type(db, known.ty)
        }) {
            return false;
        }
        let position = expr.into_raw().into_u32();
        bound.source = if from_literal { BoundSource::BuilderLiteral(position) } else { BoundSource::BuilderBody(position) };
        self.session.register_var(id, InferVarFlavour::BuilderReceiver);
        self.register_type(db, bound.ty);
        self.session.push_bound(id, bound);
        true
    }

    /// Whether a selected call contributed its own constraint system.
    pub(super) fn committed(&self, call: ExprId<'db>) -> bool {
        self.committed_calls.contains(&call)
    }

    /// Commit only the selected candidate's trial. The local identities in
    /// `bounds` have been translated back to body variable identities.
    pub(super) fn commit_candidate(
        &mut self,
        db: &'db dyn vlie_salsa::Db,
        call: ExprId<'db>,
        args: &[ExprId<'db>],
        bounds: &[(InferVarId, Bound<'db>)],
    ) {
        self.committed_calls.insert(call);
        for &(id, mut bound) in bounds {
            bound.source = match bound.source {
                BoundSource::Argument(index) => BoundSource::BuilderBody(args.get(usize::from(index)).copied().unwrap_or(call).into_raw().into_u32()),
                BoundSource::ExpectedType | BoundSource::Receiver => BoundSource::BuilderBody(call.into_raw().into_u32()),
                source => source,
            };
            self.session.register_var(id, InferVarFlavour::BuilderReceiver);
            self.register_type(db, bound.ty);
            self.session.push_bound(id, bound);
        }
    }

    /// Publish the outer candidate's instantiations of connected variables.
    pub(super) fn complete(&mut self, substitutions: &[(InferVarId, Type<'db>)]) {
        self.completed.extend(substitutions.iter().copied().filter(|(id, _)| self.session.var(*id).is_some()));
    }

    /// Copy the connected constraint component of a variable into a fresh
    /// candidate system. Unrelated builders in the same body stay separate.
    fn component(&self, db: &'db dyn vlie_salsa::Db, root: InferVarId) -> InferenceSession<'db> {
        let mut references: FxHashMap<InferVarId, Vec<InferVarId>> = FxHashMap::default();
        for (id, bound) in self.session.pending_bounds() {
            for other in self.session.vars_in(db, bound.ty) {
                references.entry(id).or_default().push(other);
                references.entry(other).or_default().push(id);
            }
        }
        let mut visited = FxHashSet::default();
        let mut work = vec![root];
        while let Some(id) = work.pop() {
            db.unwind_if_revision_cancelled();
            if visited.insert(id) {
                work.extend(references.get(&id).into_iter().flatten().copied());
            }
        }
        let mut candidate = InferenceSession::new(self.session.view);
        candidate.nullable_occurrences = true;
        for var in self.session.vars() {
            if visited.contains(&var.id) {
                candidate.register_var(var.id, var.flavour);
            }
        }
        for (id, bound) in self.session.pending_bounds() {
            if visited.contains(&id) {
                candidate.push_bound(id, bound);
            }
        }
        candidate
    }

    /// Resolve a postponed receiver from the constraints known at the use
    /// site. K2 semi-fixes only a variable with a proper constraint, not the
    /// type arguments of an already nominal receiver.
    fn receiver_type(&self, db: &'db dyn vlie_salsa::Db, id: InferVarId) -> Option<Type<'db>> {
        if self.session.var(id).is_none() {
            return None;
        }
        let mut candidate = self.component(db, id);
        candidate.solve(db, &KotlinPolicy, CompletionMode::Kotlin(KotlinCompletionMode::PclaPostponedCall));
        if candidate.inconsistent || candidate.unsettled {
            return None;
        }
        candidate.var(id)?.instantiation.map(|ty| candidate.substitute(db, ty)).filter(|ty| !ty.has_error(db) && !ty.has_solver_state(db))
    }
}

/// K2 considers an unfixed variable exposed directly by an explicit receiver,
/// including through flexibility or a definitely non-null intersection.
fn receiver_variable<'db>(db: &'db dyn vlie_salsa::Db, ty: Type<'db>) -> Option<InferVarId> {
    let mut work = vec![ty];
    let mut visited = FxHashSet::default();
    while let Some(ty) = work.pop() {
        if !visited.insert(ty) {
            continue;
        }
        match ty.kind(db) {
            TypeKind::InferVar { id, flavour: InferVarFlavour::BuilderReceiver } => return Some(*id),
            TypeKind::Flexible { lower, .. } => work.push(*lower),
            TypeKind::Intersection(parts) => work.extend(parts.iter().rev().copied()),
            _ => {}
        }
    }
    None
}

/// Semi-fix an explicit receiver at the point where its members are needed.
/// A successful fixation contributes an equality to all later body calls.
pub(super) fn semi_fix_receiver<'db>(ctx: &mut InferenceContext<'db>, receiver: ExprId<'db>) {
    if super::flow::is_java(ctx) {
        return;
    }
    let InferTy::Resolved(ty) = ctx.expr_ty(receiver) else {
        return;
    };
    let Some(id) = receiver_variable(ctx.db, ty) else {
        return;
    };
    let Some(fixed) = ctx.pcla.receiver_type(ctx.db, id) else {
        return;
    };
    super::call::record_postponed_bindings(ctx, receiver, vec![(id, Bound::equal(fixed, BoundSource::Receiver))], false);
    let fixed = super::call::replace_infer_vars(ctx.db, ty, &|other, occurrence| {
        if other != id {
            return occurrence;
        }
        if occurrence.nullability(ctx.db) == vlie_types::Nullability::Nullable {
            fixed.or_null(ctx.db)
        } else {
            fixed
        }
    });
    ctx.in_progress.record_expr(receiver, InferTy::Resolved(fixed));
}

/// Allocate a trial's variable for a stable invocation identity. Other
/// inference variables, including Java captures, have session-local IDs.
pub(super) fn candidate_var(
    session: &mut InferenceSession<'_>,
    call: Option<ExprId<'_>>,
    index: usize,
) -> InferVarId {
    if let Some(call) = call
        && let Ok(index) = u8::try_from(index)
    {
        return session.postponed_alias(InferVarId::new(super::call::mint_postponed_var_id(call, u16::from(index))));
    }
    session.new_var(InferVarFlavour::Invocation)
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
    let component = ctx.pcla.component(ctx.db, id);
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
            let ty = translate_type(ctx, session, bound.ty);
            if !ty.has_error(ctx.db) {
                let local = session.postponed_alias(external);
                session.push_bound(local, Bound { ty, ..bound });
            }
        }
    }
}

/// Substitute the trial variables for open body variables in a type read
/// outside the solver. Import its connected constraints before reduction.
pub(super) fn translate_type<'db>(
    ctx: &InferenceContext<'db>,
    session: &mut InferenceSession<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    let referenced = std::cell::RefCell::new(Vec::new());
    super::call::replace_infer_vars(ctx.db, ty, &|id, occurrence| {
        if matches!(occurrence.kind(ctx.db), TypeKind::InferVar { flavour: InferVarFlavour::BuilderReceiver, .. }) {
            referenced.borrow_mut().push(id);
        }
        occurrence
    });
    for id in referenced.into_inner() {
        import_component(ctx, session, id);
    }
    super::call::replace_infer_vars(ctx.db, ty, &|id, occurrence| {
        if matches!(occurrence.kind(ctx.db), TypeKind::InferVar { flavour: InferVarFlavour::BuilderReceiver, .. })
            && let Some(local) = session.known_postponed_alias(id)
        {
            return session.var_type(ctx.db, local).with_top_nullability(ctx.db, occurrence.nullability(ctx.db));
        }
        occurrence
    })
}

/// Import the invocation's body bounds. Joined calls attribute these bounds
/// to the enclosing argument, and compound error types contribute nothing.
pub(super) fn import_bounds<'db>(
    ctx: &InferenceContext<'db>,
    session: &mut InferenceSession<'db>,
    ids: &[InferVarId],
    recorded: &[(InferVarId, Bound<'db>)],
    source: Option<BoundSource>,
) {
    for &(external, bound) in recorded {
        let Some(&id) = ids.get(super::call::postponed_var_index(external)) else {
            continue;
        };
        let ty = if super::flow::is_java(ctx) {
            if bound.ty.has_infer_var(ctx.db) { continue; }
            bound.ty
        } else {
            translate_type(ctx, session, bound.ty)
        };
        if ty.has_error(ctx.db) {
            continue;
        }
        session.push_bound(id, Bound { ty, source: source.unwrap_or(bound.source), ..bound });
    }
}

/// Capture a trial's accumulated bounds before it resolves variables. The
/// enclosing body receives the original directions and relations, including
/// relations derived from a generic call's argument and return constraints.
pub(super) fn export_bounds<'db>(
    ctx: &InferenceContext<'db>,
    session: &InferenceSession<'db>,
) -> Vec<(InferVarId, Bound<'db>)> {
    let aliases: FxHashMap<_, _> = session.postponed_aliases().map(|(external, local)| (local, external)).collect();
    let mut bounds = Vec::new();
    for var in session.vars() {
        let Some(&external) = aliases.get(&var.id) else {
            continue;
        };
        for bound in var.bounds.all() {
            let missing = std::cell::Cell::new(false);
            let ty = super::call::replace_infer_vars(ctx.db, bound.ty, &|id, occurrence| {
                let Some(&id) = aliases.get(&id) else {
                    missing.set(true);
                    return occurrence;
                };
                Type::new(ctx.db, TypeKind::InferVar { id, flavour: InferVarFlavour::BuilderReceiver }, occurrence.nullability(ctx.db))
            });
            if !missing.get() && !ty.has_error(ctx.db) && !ty.has_transient_capture(ctx.db) {
                bounds.push((external, Bound { ty, ..*bound }));
            }
        }
    }
    bounds
}

/// Extract an instantiated open variable's proper substitution for publication.
pub(super) fn substitutions<'db>(
    ctx: &InferenceContext<'db>,
    session: &InferenceSession<'db>,
    evidence: Option<&FxHashSet<InferVarId>>,
) -> Vec<(InferVarId, Type<'db>)> {
    let mut solved: Vec<_> = session.postponed_aliases().filter_map(|(external, local)| {
        if evidence.is_some_and(|known| !known.contains(&local)) {
            return None;
        }
        let ty = session.substitute(ctx.db, session.var(local)?.instantiation?);
        (!ty.has_error(ctx.db) && !ty.has_solver_state(ctx.db)).then_some((external, ty))
    }).collect();
    solved.sort_by_key(|(id, _)| id.0);
    solved
}

/// Publish the substitutions determined by completed calls. Expected types
/// alone can determine a builder parameter, even when its body adds nothing.
pub(crate) fn complete_body_variables<'db>(
    ctx: &InferenceContext<'db>,
) -> FxHashMap<InferVarId, Type<'db>> {
    let mut solved = FxHashMap::default();
    for (&call, (_, types)) in &ctx.in_progress.method_type_args {
        for (index, &ty) in types.iter().enumerate() {
            let Ok(index) = u8::try_from(index) else {
                continue;
            };
            if !ty.has_solver_state(ctx.db) && !ty.has_error(ctx.db) {
                let id = InferVarId::new(super::call::mint_postponed_var_id(call, u16::from(index)));
                solved.insert(id, ty);
            }
        }
    }
    solved.extend(ctx.pcla.completed.iter().map(|(&id, &ty)| (id, ty)));
    solved
}
