// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Builder inference constraint import and publication.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_hir::{ExprId, ScopeIdx};
use vlie_types::{InferTy, InferVarFlavour, InferVarId, Type, TypeKind};

use crate::context::{DeferredAssignability, InferenceContext, LambdaReceiver};
use crate::infer::kotlin::KotlinPolicy;
use crate::infer::{
    Bound, BoundKind, BoundSource, CompletionMode, InferenceSession, KotlinCompletionMode,
    PendingCheckpoint,
};

/// The common base of the candidate constraint systems in postponed bodies.
/// Variables retain their call-site identities while pending constraints are
/// owned by the inference engine, including constraints between calls.
pub(crate) struct Pcla<'db> {
    session: InferenceSession<'db>,
    completed: FxHashMap<InferVarId, Type<'db>>,
    committed_calls: FxHashSet<ExprId<'db>>,
    trials: Vec<BodyTrial<'db>>,
}

/// The changes made during a speculative call attribution. Pending bounds
/// are append-only; maps retain just the old values of touched entries.
struct BodyTrial<'db> {
    pending: PendingCheckpoint,
    completed: FxHashMap<InferVarId, Option<Type<'db>>>,
    committed: FxHashSet<ExprId<'db>>,
    consumed: FxHashSet<ExprId<'db>>,
    receivers: FxHashMap<ScopeIdx<'db>, Option<LambdaReceiver<'db>>>,
    checks: FxHashMap<InferVarId, Option<Vec<DeferredAssignability<'db>>>>,
}

impl<'db> Pcla<'db> {
    /// A body's constraint storage, kept open until its calls are completed.
    pub(crate) fn new(view: vlie_def::ClassViewKey<'db>) -> Self {
        let mut session = InferenceSession::new(view);
        session.nullable_occurrences = true;
        Self {
            session,
            completed: FxHashMap::default(),
            committed_calls: FxHashSet::default(),
            trials: Vec::new(),
        }
    }

    /// Begin a speculative attribution without cloning the body's storage.
    pub(super) fn begin_trial(&mut self) {
        self.trials.push(BodyTrial {
            pending: self.session.pending_checkpoint(),
            completed: FxHashMap::default(),
            committed: FxHashSet::default(),
            consumed: FxHashSet::default(),
            receivers: FxHashMap::default(),
            checks: FxHashMap::default(),
        });
    }

    /// Finish the trial, restoring only changed state if it was rejected.
    fn finish_trial(
        &mut self,
        accepted: bool,
        scopes: &mut FxHashMap<ScopeIdx<'db>, LambdaReceiver<'db>>,
        consumed: &mut FxHashSet<ExprId<'db>>,
        checks: &mut FxHashMap<InferVarId, Vec<DeferredAssignability<'db>>>,
    ) {
        let Some(trial) = self.trials.pop() else {
            return;
        };
        if accepted {
            return;
        }
        self.session.restore_pending(trial.pending);
        restore_entries(&mut self.completed, trial.completed);
        restore_entries(scopes, trial.receivers);
        restore_entries(checks, trial.checks);
        for call in trial.committed {
            self.committed_calls.remove(&call);
        }
        for expr in trial.consumed {
            consumed.remove(&expr);
        }
    }

    /// Mark a consuming expression and remember a new insertion in trials.
    fn consume(&mut self, consumed: &mut FxHashSet<ExprId<'db>>, expr: ExprId<'db>) {
        if consumed.insert(expr) {
            for trial in &mut self.trials {
                trial.consumed.insert(expr);
            }
        }
    }

    /// Save the deferred checks of a variable before changing them.
    fn before_check_change(
        &mut self,
        checks: &FxHashMap<InferVarId, Vec<DeferredAssignability<'db>>>,
        id: InferVarId,
    ) {
        for trial in &mut self.trials {
            trial
                .checks
                .entry(id)
                .or_insert_with(|| checks.get(&id).cloned());
        }
    }

    /// Save the prior receiver binding before a speculative update.
    fn before_receiver_change(&mut self, scope: ScopeIdx<'db>, old: Option<LambdaReceiver<'db>>) {
        for trial in &mut self.trials {
            trial.receivers.entry(scope).or_insert(old);
        }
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
            if matches!(
                occurrence.kind(db),
                TypeKind::InferVar {
                    flavour: InferVarFlavour::BuilderReceiver,
                    ..
                }
            ) {
                referenced.borrow_mut().push(id);
            }
            occurrence
        });
        for id in referenced.into_inner() {
            self.session
                .register_var(id, InferVarFlavour::BuilderReceiver);
        }
    }

    /// Commit a bound from an attributed expression to the body system.
    pub(super) fn record(
        &mut self,
        db: &'db dyn vlie_salsa::Db,
        id: InferVarId,
        mut bound: Bound<'db>,
        expr: ExprId<'db>,
    ) -> bool {
        if bound.ty.has_error(db) {
            return false;
        }
        bound.source = BoundSource::BuilderBody(expr.into_raw().into_u32());
        self.session
            .register_var(id, InferVarFlavour::BuilderReceiver);
        self.register_type(db, bound.ty);
        self.session.push_bound(id, bound);
        true
    }

    /// Whether a selected call contributed its own constraint system.
    pub(crate) fn committed(&self, call: ExprId<'db>) -> bool {
        self.committed_calls.contains(&call)
    }

    /// Commit only the selected candidate's trial. The local identities in
    /// `bounds` have been translated back to body variable identities.
    pub(super) fn commit_candidate(
        &mut self,
        db: &'db dyn vlie_salsa::Db,
        call: ExprId<'db>,
        args: &[ExprId<'db>],
        count: usize,
        bounds: &[(InferVarId, Bound<'db>)],
    ) {
        if self.committed_calls.insert(call) {
            for trial in &mut self.trials {
                trial.committed.insert(call);
            }
        }
        for index in 0..count {
            if let Ok(index) = u8::try_from(index) {
                self.session.register_var(
                    InferVarId::new(super::call::mint_postponed_var_id(call, u16::from(index))),
                    InferVarFlavour::BuilderReceiver,
                );
            }
        }
        for &(id, mut bound) in bounds {
            bound.source = match bound.source {
                BoundSource::Argument(index) => BoundSource::BuilderBody(
                    args.get(usize::from(index))
                        .copied()
                        .unwrap_or(call)
                        .into_raw()
                        .into_u32(),
                ),
                BoundSource::ExpectedType | BoundSource::Receiver => {
                    BoundSource::BuilderBody(call.into_raw().into_u32())
                }
                source => source,
            };
            self.session
                .register_var(id, InferVarFlavour::BuilderReceiver);
            self.register_type(db, bound.ty);
            self.session.push_bound(id, bound);
        }
    }

    /// All variables owned by calls committed inside this invocation. Source
    /// ranges distinguish nested calls from an enclosing or sibling builder.
    fn body_variables(&self, ctx: &InferenceContext<'db>, call: ExprId<'db>) -> Vec<InferVarId> {
        self.session
            .vars()
            .iter()
            .filter_map(|var| {
                let owner = super::call::postponed_var_call(var.id);
                (owner != call && self.committed(owner) && ctx.encloses(call, owner))
                    .then_some(var.id)
            })
            .collect()
    }

    /// All bounds of committed body calls, including independent components.
    pub(super) fn body_bounds(
        &self,
        ctx: &InferenceContext<'db>,
        call: ExprId<'db>,
    ) -> Vec<(InferVarId, Bound<'db>)> {
        let variables: FxHashSet<_> = self.body_variables(ctx, call).into_iter().collect();
        self.session
            .pending_bounds()
            .filter(|(id, _)| variables.contains(id))
            .collect()
    }

    /// Publish the outer candidate's informed instantiations of body variables.
    pub(super) fn complete(&mut self, substitutions: &[(InferVarId, Type<'db>)]) {
        for &(id, ty) in substitutions {
            if self.session.var(id).is_some() {
                let old = self.completed.insert(id, ty);
                for trial in &mut self.trials {
                    trial.completed.entry(id).or_insert(old);
                }
            }
        }
    }

    /// Read a body expression using already fixed variables, leaving the
    /// other variables open for later calls to constrain.
    pub(crate) fn substitute_fixed(&self, db: &'db dyn vlie_salsa::Db, ty: Type<'db>) -> Type<'db> {
        if self.completed.is_empty() {
            return ty;
        }
        super::call::replace_infer_vars(db, ty, &|id, occurrence| {
            let Some(&fixed) = self.completed.get(&id) else {
                return occurrence;
            };
            match occurrence.nullability(db) {
                vlie_types::Nullability::Nullable => fixed.or_null(db),
                vlie_types::Nullability::Unknown if !matches!(fixed.kind(db), TypeKind::Never) => {
                    fixed.with_top_nullability(db, vlie_types::Nullability::Unknown)
                }
                _ => fixed,
            }
        })
    }

    /// Copy the connected constraint components of variables into a fresh
    /// candidate system. Unrelated builders in the same body stay separate.
    fn component(
        &self,
        db: &'db dyn vlie_salsa::Db,
        roots: &[InferVarId],
    ) -> InferenceSession<'db> {
        let mut references: FxHashMap<InferVarId, Vec<InferVarId>> = FxHashMap::default();
        for (id, bound) in self.session.pending_bounds() {
            for other in self.session.vars_in(db, bound.ty) {
                references.entry(id).or_default().push(other);
                references.entry(other).or_default().push(id);
            }
        }
        let mut visited = FxHashSet::default();
        let mut work = roots.to_vec();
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

    /// Whether a partially completed variable still belongs to another
    /// invocation's open component. An independent proper solution can be
    /// used immediately; connected variables remain open to body constraints.
    pub(super) fn related_to_other_call(
        &self,
        db: &'db dyn vlie_salsa::Db,
        id: InferVarId,
    ) -> bool {
        let owner = super::call::postponed_var_call(id);
        self.component(db, &[id])
            .vars()
            .iter()
            .any(|var| super::call::postponed_var_call(var.id) != owner)
    }

    /// Test an extension's receiver constraints against the connected body
    /// constraints without committing it or approximating integer literals.
    pub(super) fn receiver_fits(
        &self,
        db: &'db dyn vlie_salsa::Db,
        bounds: &[(InferVarId, Bound<'db>)],
    ) -> bool {
        if bounds.is_empty() {
            return true;
        }
        let roots: Vec<_> = bounds.iter().map(|(id, _)| *id).collect();
        let mut candidate = self.component(db, &roots);
        for &(id, bound) in bounds {
            candidate.register_var(id, InferVarFlavour::BuilderReceiver);
            candidate.push_bound(id, bound);
        }
        candidate.incorporate(db, &KotlinPolicy);
        !candidate.inconsistent && !candidate.unsettled
    }

    /// The proper type available from the body's constraints before this
    /// nested callback is analyzed, and whether it is grounded by a lower
    /// or equality bound. A purely upper-constrained variable can type a
    /// callback input but may still narrow in the enclosing body.
    pub(super) fn callback_input_type(
        &self,
        db: &'db dyn vlie_salsa::Db,
        id: InferVarId,
    ) -> Option<(Type<'db>, bool)> {
        self.session.var(id)?;
        let mut candidate = self.component(db, &[id]);
        candidate.incorporate(db, &KotlinPolicy);
        let lower = candidate.var(id)?.bounds.all().any(|bound| {
            matches!(bound.kind, BoundKind::Lower | BoundKind::Equal)
                && !bound.source.is_from_declared_bound()
                && candidate.is_ground(db, bound.ty)
                && !bound.ty.has_error(db)
        });
        candidate.solve(
            db,
            &KotlinPolicy,
            CompletionMode::Kotlin(KotlinCompletionMode::PclaPostponedCall),
        );
        if candidate.inconsistent || candidate.unsettled {
            return None;
        }
        let ty = candidate.substitute(db, candidate.var(id)?.instantiation?);
        (!ty.has_error(db) && !ty.has_solver_state(db)).then_some((ty, lower))
    }

    /// Resolve a postponed receiver from the constraints known at the use
    /// site. K2 semi-fixes only a variable with a proper constraint, not the
    /// type arguments of an already nominal receiver.
    fn receiver_type(&self, db: &'db dyn vlie_salsa::Db, id: InferVarId) -> Option<Type<'db>> {
        self.callback_input_type(db, id).map(|(ty, _)| ty)
    }
}

fn restore_entries<K: std::hash::Hash + Eq, V>(
    map: &mut FxHashMap<K, V>,
    saved: FxHashMap<K, Option<V>>,
) {
    for (key, old) in saved {
        if let Some(value) = old {
            map.insert(key, value);
        } else {
            map.remove(&key);
        }
    }
}

/// Finish a speculative body attribution and undo its effects on rejection.
pub(super) fn finish_trial(ctx: &mut InferenceContext<'_>, accepted: bool) {
    ctx.pcla.finish_trial(
        accepted,
        &mut ctx.lambda_receiver_scopes,
        &mut ctx.postponed_consumed_args,
        &mut ctx.postponed_assignability,
    );
}

/// Record that the expression contributes constraints to the body.
pub(super) fn consume<'db>(ctx: &mut InferenceContext<'db>, expr: ExprId<'db>) {
    ctx.pcla.consume(&mut ctx.postponed_consumed_args, expr);
}

/// File a deferred statement check under its postponed variable.
pub(super) fn defer_check<'db>(
    ctx: &mut InferenceContext<'db>,
    id: InferVarId,
    check: DeferredAssignability<'db>,
) {
    ctx.pcla
        .before_check_change(&ctx.postponed_assignability, id);
    ctx.postponed_assignability
        .entry(id)
        .or_default()
        .push(check);
}

/// Take the deferred checks for a completed variable.
pub(super) fn take_checks<'db>(
    ctx: &mut InferenceContext<'db>,
    id: InferVarId,
) -> Option<Vec<DeferredAssignability<'db>>> {
    if ctx.postponed_assignability.contains_key(&id) {
        ctx.pcla
            .before_check_change(&ctx.postponed_assignability, id);
    }
    ctx.postponed_assignability.remove(&id)
}

/// Remove duplicate entries for statements already checked.
pub(super) fn remove_checked<'db>(
    ctx: &mut InferenceContext<'db>,
    checked: &FxHashSet<ExprId<'db>>,
) {
    let affected: Vec<_> = ctx
        .postponed_assignability
        .iter()
        .filter_map(|(&id, checks)| {
            checks
                .iter()
                .any(|check| checked.contains(&check.expr))
                .then_some(id)
        })
        .collect();
    for id in affected {
        ctx.pcla
            .before_check_change(&ctx.postponed_assignability, id);
        if let Some(checks) = ctx.postponed_assignability.get_mut(&id) {
            checks.retain(|check| !checked.contains(&check.expr));
            if checks.is_empty() {
                ctx.postponed_assignability.remove(&id);
            }
        }
    }
}

/// Insert or replace the receiver of a lambda's implicit scope.
pub(super) fn bind_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    scope: ScopeIdx<'db>,
    receiver: LambdaReceiver<'db>,
) {
    let old = ctx.lambda_receiver_scopes.insert(scope, receiver);
    ctx.pcla.before_receiver_change(scope, old);
}

/// Update implicit receivers whose type mentions a newly fixed variable.
pub(super) fn fix_implicit_receivers<'db>(
    ctx: &mut InferenceContext<'db>,
    id: InferVarId,
    fixed: Type<'db>,
) {
    let db = ctx.db;
    for (&scope, receiver) in &mut ctx.lambda_receiver_scopes {
        let ty = super::call::replace_infer_vars(db, receiver.ty, &|other, ty| {
            if other == id { fixed } else { ty }
        });
        if ty != receiver.ty {
            ctx.pcla.before_receiver_change(scope, Some(*receiver));
            receiver.ty = ty;
        }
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
            TypeKind::InferVar {
                id,
                flavour: InferVarFlavour::BuilderReceiver,
            } => return Some(*id),
            TypeKind::Flexible { lower, .. } => work.push(*lower),
            TypeKind::Intersection(parts) => work.extend(parts.iter().rev().copied()),
            _ => {}
        }
    }
    None
}

/// A selected callable on a still unfixed explicit PCLA receiver receives
/// K2's TypeVariableAsExplicitReceiver diagnostic at the receiver source.
pub(super) fn unfixed_explicit_receiver<'db>(
    ctx: &InferenceContext<'db>,
    receiver: ExprId<'db>,
) -> Option<rowan::TextRange> {
    if super::flow::is_java(ctx) {
        return None;
    }
    let InferTy::Resolved(ty) = ctx.expr_ty(receiver) else {
        return None;
    };
    receiver_variable(ctx.db, ty)?;
    let range = ctx.expr_diagnostic_range(receiver);
    (!range.is_empty()).then_some(range)
}

pub(super) fn report_stub_receiver(ctx: &mut InferenceContext<'_>, range: rowan::TextRange) {
    let kind = vlie_common::DiagnosticKind::KBuilderInferenceStubReceiverEscapes;
    if !ctx
        .in_progress
        .diagnostics
        .iter()
        .any(|d| d.kind == kind && d.range == range)
    {
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::new(kind, range));
    }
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
    super::call::record_postponed_bindings(
        ctx,
        receiver,
        vec![(id, Bound::equal(fixed, BoundSource::Receiver))],
    );
    ctx.pcla.complete(&[(id, fixed)]);
    let fixed = ctx.pcla.substitute_fixed(ctx.db, ty);
    ctx.in_progress
        .record_expr(receiver, InferTy::Resolved(fixed));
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
        return session.postponed_alias(InferVarId::new(super::call::mint_postponed_var_id(
            call,
            u16::from(index),
        )));
    }
    session.new_var(InferVarFlavour::Invocation)
}

/// Register the variables of all committed calls in the invocation's body
/// before reducing constraints, including calls with no proper bound yet.
pub(super) fn register_body_variables<'db>(
    ctx: &InferenceContext<'db>,
    session: &mut InferenceSession<'db>,
    call: ExprId<'db>,
) {
    for id in ctx.pcla.body_variables(ctx, call) {
        session.postponed_alias(id);
    }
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
        if matches!(
            occurrence.kind(ctx.db),
            TypeKind::InferVar {
                flavour: InferVarFlavour::BuilderReceiver,
                ..
            }
        ) {
            referenced.borrow_mut().push(id);
        }
        occurrence
    });
    for id in referenced.into_inner() {
        import_component(ctx, session, id);
    }
    super::call::replace_infer_vars(ctx.db, ty, &|id, occurrence| {
        if matches!(
            occurrence.kind(ctx.db),
            TypeKind::InferVar {
                flavour: InferVarFlavour::BuilderReceiver,
                ..
            }
        ) && let Some(local) = session.known_postponed_alias(id)
        {
            return session
                .var_type(ctx.db, local)
                .with_top_nullability(ctx.db, occurrence.nullability(ctx.db));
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
        let id = match session.known_postponed_alias(external) {
            Some(id) => id,
            None => {
                let Some(&id) = ids.get(super::call::postponed_var_index(external)) else {
                    continue;
                };
                id
            }
        };
        let ty = if super::flow::is_java(ctx) {
            if bound.ty.has_infer_var(ctx.db) {
                continue;
            }
            bound.ty
        } else {
            translate_type(ctx, session, bound.ty)
        };
        if ty.has_error(ctx.db) {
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
pub(super) fn export_bounds<'db>(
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
            let ty = super::call::replace_infer_vars(ctx.db, bound.ty, &|id, occurrence| {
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
    let mut solved: Vec<_> = session
        .postponed_aliases()
        .filter_map(|(external, local)| {
            if evidence.is_some_and(|known| !known.contains(&local)) {
                return None;
            }
            let ty = session.substitute(ctx.db, session.var(local)?.instantiation?);
            (!ty.has_error(ctx.db) && !ty.has_solver_state(ctx.db)).then_some((external, ty))
        })
        .collect();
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
                let id =
                    InferVarId::new(super::call::mint_postponed_var_id(call, u16::from(index)));
                solved.insert(id, ty);
            }
        }
    }
    solved.extend(ctx.pcla.completed.iter().map(|(&id, &ty)| (id, ty)));
    solved
}
