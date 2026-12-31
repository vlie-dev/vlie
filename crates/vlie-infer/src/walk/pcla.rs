// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Builder inference constraint import and publication.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_hir::{ExprId, FunctionLoc, ScopeIdx};
use vlie_types::{InferTy, InferVarFlavour, InferVarId, Type, TypeKind};

use crate::context::{DeferredAssignability, InferenceContext, LambdaReceiver};
use crate::infer::kotlin::KotlinPolicy;
use crate::infer::kotlin::bounds_check::contains_unresolved_type;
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
    input_views: Vec<Vec<(InferVarId, Type<'db>)>>,
    trials: Vec<BodyTrial<'db>>,
    namespace: BodyNamespace<'db>,
    namespaces: Vec<BodyNamespace<'db>>,
    next_expression: u32,
    /// Variables imported from a child body, associated with the class
    /// declaration in this body's source coordinates.
    inner_variables: FxHashMap<InferVarId, rowan::TextRange>,
}

/// A body's expression identities occupy a disjoint range within a live
/// postponed constraint environment. The low bits of a variable identify
/// the parameter of its invocation; the high bits identify the invocation
/// and, through this range, its owning HIR body.
#[derive(Copy, Clone)]
struct BodyNamespace<'db> {
    body: FunctionLoc<'db>,
    first: u32,
    count: u32,
}

impl<'db> BodyNamespace<'db> {
    fn call(self, id: InferVarId) -> Option<ExprId<'db>> {
        let expression = (id.0 >> 8).checked_sub(self.first)?;
        (expression < self.count).then(|| ExprId::from_raw(la_arena::RawIdx::from_u32(expression)))
    }

    fn expression(self, expr: ExprId<'db>) -> u32 {
        let raw = expr.into_raw().into_u32();
        self.first.saturating_add(raw)
    }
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
    inner_variables: FxHashSet<InferVarId>,
    namespace_count: usize,
    next_expression: u32,
}

impl<'db> Pcla<'db> {
    /// A body's constraint storage, kept open until its calls are completed.
    pub(crate) fn new(
        view: vlie_def::ClassViewKey<'db>,
        body: FunctionLoc<'db>,
        expressions: usize,
    ) -> Self {
        let namespace = BodyNamespace {
            body,
            first: 0,
            count: u32::try_from(expressions).unwrap_or(u32::MAX),
        };
        let mut session = InferenceSession::new(view);
        session.nullable_occurrences = true;
        Self {
            session,
            completed: FxHashMap::default(),
            committed_calls: FxHashSet::default(),
            input_views: Vec::new(),
            trials: Vec::new(),
            namespace,
            namespaces: vec![namespace],
            next_expression: namespace.count,
            inner_variables: FxHashMap::default(),
        }
    }

    /// Identity of an invocation parameter in the current HIR body.
    pub(crate) fn variable(&self, call: ExprId<'db>, index: u16) -> InferVarId {
        let expression = self.namespace.expression(call).min(u32::MAX >> 8);
        let slot = u32::from(index.min(u16::from(u8::MAX)));
        InferVarId::new((expression << 8) | slot)
    }

    /// The invocation owning an open variable, if it belongs to this body.
    pub(super) fn local_call(&self, id: InferVarId) -> Option<ExprId<'db>> {
        self.namespace.call(id)
    }

    /// A variable belonging to an inner attributed body whose declaration
    /// stands within this body's invocation range.
    pub(super) fn inner_variable_in(&self, id: InferVarId, range: rowan::TextRange) -> bool {
        self.inner_variables
            .get(&id)
            .is_some_and(|site| range.contains_range(*site))
    }

    /// A variable carried into this body from a lexical ancestor.
    pub(super) fn ancestor_variable(&self, id: InferVarId) -> bool {
        self.local_call(id).is_none() && !self.inner_variables.contains_key(&id)
    }

    /// The body-qualified invocation identity used in connected components.
    fn owner(&self, id: InferVarId) -> Option<(FunctionLoc<'db>, ExprId<'db>)> {
        self.namespaces
            .iter()
            .find_map(|namespace| namespace.call(id).map(|call| (namespace.body, call)))
    }

    /// Begin attribution of a class member with the parent's pending
    /// constraint component and a new namespace for the member's calls.
    /// The copy is private to the live walk; only its selected constraints
    /// are merged into the parent.
    pub(super) fn fork_body(&mut self, body: FunctionLoc<'db>, expressions: usize) -> Self {
        let namespace = BodyNamespace {
            body,
            first: self.next_expression,
            count: u32::try_from(expressions).unwrap_or(u32::MAX),
        };
        let next_expression = namespace.first.saturating_add(namespace.count);
        self.next_expression = next_expression;
        let mut namespaces = self.namespaces.clone();
        namespaces.push(namespace);
        Self {
            session: self.session.clone(),
            completed: self.completed.clone(),
            committed_calls: FxHashSet::default(),
            input_views: self.input_views.clone(),
            trials: Vec::new(),
            namespace,
            namespaces,
            next_expression,
            inner_variables: FxHashMap::default(),
        }
    }

    /// Import the child constraints connected to the captured open
    /// variables. Independent components are attributed again by the
    /// child's normal query once the enclosing body has completed.
    pub(super) fn merge_body(
        &mut self,
        db: &'db dyn vlie_salsa::Db,
        child: Self,
        captured: &[InferVarId],
        declaration: rowan::TextRange,
    ) -> Vec<(InferVarId, Type<'db>)> {
        let component = child.component(db, captured);
        let connected: FxHashSet<_> = component.vars().iter().map(|var| var.id).collect();
        let previous_count = self.session.pending_bounds().count();
        self.next_expression = child.next_expression;
        self.namespaces = child.namespaces;
        for var in component.vars() {
            if self.session.var(var.id).is_none() {
                self.session.register_var(var.id, var.flavour);
                if var.id.0 >> 8 >= child.namespace.first {
                    self.inner_variables.insert(var.id, declaration);
                    for trial in &mut self.trials {
                        trial.inner_variables.insert(var.id);
                    }
                }
            }
        }
        let mut receiver_fixes = Vec::new();
        for (id, bound) in child.session.pending_bounds().skip(previous_count) {
            if connected.contains(&id) {
                self.session.push_bound(id, bound);
                if bound.kind == BoundKind::Equal
                    && !bound.ty.has_solver_state(db)
                    && !contains_unresolved_type(db, bound.ty)
                {
                    receiver_fixes.push((id, bound.ty));
                }
            }
        }
        let mut fixed: Vec<_> = child
            .completed
            .into_iter()
            .filter(|(id, ty)| {
                connected.contains(id)
                    && self.completed.get(id) != Some(ty)
                    && !ty.has_solver_state(db)
                    && !contains_unresolved_type(db, *ty)
            })
            .collect();
        fixed.sort_by_key(|(id, _)| id.0);
        self.complete(&fixed);
        receiver_fixes.extend(fixed);
        receiver_fixes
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
            inner_variables: FxHashSet::default(),
            namespace_count: self.namespaces.len(),
            next_expression: self.next_expression,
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
        self.namespaces.truncate(trial.namespace_count);
        self.next_expression = trial.next_expression;
        for id in trial.inner_variables {
            self.inner_variables.remove(&id);
        }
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
        if !ty.has_infer_var(db) {
            return;
        }
        let mut referenced = Vec::new();
        collect_builder_vars(db, ty, &mut referenced);
        for id in referenced {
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
        if contains_unresolved_type(db, bound.ty) {
            return false;
        }
        bound.source = BoundSource::BuilderBody(self.namespace.expression(expr));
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
                let id = self.variable(call, u16::from(index));
                self.session
                    .register_var(id, InferVarFlavour::BuilderReceiver);
            }
        }
        for &(id, mut bound) in bounds {
            bound.source = match bound.source {
                BoundSource::Argument(index) => BoundSource::BuilderBody(
                    self.namespace
                        .expression(args.get(usize::from(index)).copied().unwrap_or(call)),
                ),
                BoundSource::ExpectedType | BoundSource::Receiver => {
                    BoundSource::BuilderBody(self.namespace.expression(call))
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
                let included = self.local_call(var.id).is_some_and(|owner| {
                    owner != call && self.committed(owner) && ctx.encloses(call, owner)
                }) || self
                    .inner_variables
                    .get(&var.id)
                    .is_some_and(|site| ctx.expr_diagnostic_range(call).contains_range(*site));
                included.then_some(var.id)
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

    /// While attributing a selected callback, retain its enclosing input
    /// variable in value types. Member lookup alone may use the proper
    /// representative known at that point. This does not fix a variable.
    pub(super) fn push_input_view(&mut self, representatives: Vec<(InferVarId, Type<'db>)>) {
        self.input_views.push(representatives);
    }

    pub(super) fn pop_input_view(&mut self) {
        self.input_views.pop().expect("callback member lookup view");
    }

    fn input_representative(&self, id: InferVarId) -> Option<Type<'db>> {
        self.input_views
            .iter()
            .rev()
            .flatten()
            .find_map(|&(variable, ty)| (variable == id).then_some(ty))
    }

    /// Resolve directly exposed callback input variables for member lookup.
    /// A nominal receiver still carries its type arguments into constraints.
    pub(crate) fn receiver_lookup_type(
        &self,
        db: &'db dyn vlie_salsa::Db,
        ty: Type<'db>,
    ) -> Type<'db> {
        if self.input_views.is_empty() || receiver_variable(db, ty).is_none() {
            return ty;
        }
        super::call::replace_infer_vars(db, ty, &|id, occurrence| {
            let Some(representative) = self.input_representative(id) else {
                return occurrence;
            };
            match occurrence.nullability(db) {
                vlie_types::Nullability::Nullable => representative.or_null(db),
                vlie_types::Nullability::Unknown
                    if !matches!(representative.kind(db), TypeKind::Never) =>
                {
                    representative.with_top_nullability(db, vlie_types::Nullability::Unknown)
                }
                _ => representative,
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
        let owner = self.owner(id);
        self.component(db, &[id])
            .vars()
            .iter()
            .any(|var| self.owner(var.id) != owner)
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

    /// A prospective proper argument constraint conflicts with the bounds
    /// already contributed by the body. An earlier erroneous statement
    /// must not make every subsequent invocation inapplicable.
    pub(super) fn argument_conflicts(
        &self,
        db: &'db dyn vlie_salsa::Db,
        bounds: &[(InferVarId, Bound<'db>)],
    ) -> bool {
        let proper: Vec<_> = bounds
            .iter()
            .copied()
            .filter(|(_, bound)| {
                !bound.ty.has_solver_state(db) && !contains_unresolved_type(db, bound.ty)
            })
            .collect();
        if proper.is_empty() {
            return false;
        }
        let roots: Vec<_> = proper.iter().map(|(id, _)| *id).collect();
        let mut candidate = self.component(db, &roots);
        candidate.incorporate(db, &KotlinPolicy);
        if candidate.inconsistent || candidate.unsettled {
            return false;
        }
        for (id, bound) in proper {
            candidate.register_var(id, InferVarFlavour::BuilderReceiver);
            candidate.push_bound(id, bound);
        }
        candidate.incorporate(db, &KotlinPolicy);
        candidate.inconsistent && !candidate.unsettled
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
                && !contains_unresolved_type(db, bound.ty)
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
        (!contains_unresolved_type(db, ty) && !ty.has_solver_state(db)).then_some((ty, lower))
    }

    /// An open callback result constrained above by Unit already has the
    /// lambda-literal Unit adaptation, before the result variable is fixed.
    pub(super) fn has_unit_upper_bound(&self, db: &'db dyn vlie_salsa::Db, id: InferVarId) -> bool {
        let mut candidate = self.component(db, &[id]);
        candidate.incorporate(db, &KotlinPolicy);
        candidate.var(id).is_some_and(|var| {
            var.bounds.all().any(|bound| {
                matches!(bound.kind, BoundKind::Upper | BoundKind::Equal)
                    && (crate::kotlin_view::is_unit(db, self.session.view, bound.ty)
                        || bound.ty.is_bare(db, vlie_salsa::WellKnownType::KotlinUnit))
                    && bound.ty.nullability(db) == vlie_types::Nullability::NotNull
            })
        })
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
            if other == id {
                InferenceSession::occurrence(db, ty, fixed)
            } else {
                ty
            }
        });
        if ty != receiver.ty {
            ctx.pcla.before_receiver_change(scope, Some(*receiver));
            receiver.ty = ty;
        }
    }
}

/// The builder-inference receiver variable exposed directly by `ty`,
/// unwrapping definitely non-null intersections, platform (`Flexible`) types
/// from Java generics (such as `E!` substituted with a builder variable), and
/// transparent type aliases.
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
            TypeKind::Intersection(parts) => work.extend(parts.iter().rev().copied()),
            TypeKind::Flexible { lower, upper } => {
                work.push(*upper);
                work.push(*lower);
            }
            TypeKind::Alias { expansion, .. } => work.push(*expansion),
            _ => {}
        }
    }
    None
}

/// K2 considers an unfixed builder variable exposed directly by an explicit
/// receiver illegal; a selected callable on such a receiver receives K2's
/// `TypeVariableAsExplicitReceiver` diagnostic at the receiver source.
pub(super) fn unfixed_explicit_receiver<'db>(
    ctx: &InferenceContext<'db>,
    receiver: ExprId<'db>,
) -> Option<rowan::TextRange> {
    if super::flow::is_java(ctx) {
        return None;
    }
    let InferTy::Resolved(ty) = ctx.receiver_ty(receiver) else {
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
    if ctx.pcla.input_representative(id).is_some() {
        return;
    }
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
pub(super) fn candidate_var<'db>(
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
pub(super) fn register_body_variables<'db>(
    ctx: &InferenceContext<'db>,
    session: &mut InferenceSession<'db>,
    call: ExprId<'db>,
) {
    for id in ctx.pcla.body_variables(ctx, call) {
        session.postponed_alias(id);
    }
}

/// Collect every `BuilderReceiver` inference variable mentioned in `ty` via a
/// read-only DAG-memoized iterative traversal.
fn collect_builder_vars<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: Type<'db>,
    out: &mut Vec<InferVarId>,
) {
    if !ty.has_infer_var(db) {
        return;
    }
    let mut visited = FxHashSet::default();
    let mut work = vec![ty];
    while let Some(cur) = work.pop() {
        db.unwind_if_revision_cancelled();
        if !cur.has_infer_var(db) || !visited.insert(cur) {
            continue;
        }
        if let Some(ew) = cur.warning_enhancement(db) {
            work.push(ew.ty);
        }
        match cur.kind(db) {
            TypeKind::InferVar {
                id,
                flavour: InferVarFlavour::BuilderReceiver,
            } => out.push(*id),
            TypeKind::Applied { args, outer, .. } => {
                if let Some(outer) = outer {
                    work.push(*outer);
                }
                for arg in args.iter().rev() {
                    if let Some(inner) = arg.inner() {
                        work.push(inner);
                    }
                }
            }
            TypeKind::Array(elem) => work.push(*elem),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                work.push(*ret);
                for param in params.iter().rev() {
                    work.push(*param);
                }
                if let Some(receiver) = receiver {
                    work.push(*receiver);
                }
            }
            TypeKind::Intersection(parts) => {
                for part in parts.iter().rev() {
                    work.push(*part);
                }
            }
            TypeKind::Flexible { lower, upper } => {
                work.push(*upper);
                work.push(*lower);
            }
            TypeKind::Alias { expansion, .. } => work.push(*expansion),
            captured @ TypeKind::Captured { .. } => {
                work.extend(captured.capture_bounds());
            }
            _ => {}
        }
    }
}

/// Replace `BuilderReceiver` variables in `ty` that already have local aliases
/// in `session`, without triggering additional component imports.
fn substitute_aliased_vars<'db>(
    db: &'db dyn vlie_salsa::Db,
    session: &InferenceSession<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    if !ty.has_infer_var(db) {
        return ty;
    }
    super::call::replace_infer_vars(db, ty, &|id, occurrence| {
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
pub(super) fn translate_type<'db>(
    ctx: &InferenceContext<'db>,
    session: &mut InferenceSession<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    if !ty.has_infer_var(ctx.db) {
        return ty;
    }
    let mut referenced = Vec::new();
    collect_builder_vars(ctx.db, ty, &mut referenced);
    if referenced.is_empty() {
        return ty;
    }
    for id in referenced {
        import_component(ctx, session, id);
    }
    substitute_aliased_vars(ctx.db, session, ty)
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
            None if ctx.pcla.session.var(external).is_some() => {
                import_component(ctx, session, external);
                session.postponed_alias(external)
            }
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
            (!contains_unresolved_type(ctx.db, ty) && !ty.has_solver_state(ctx.db))
                .then_some((external, ty))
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
            if !ty.has_solver_state(ctx.db) && !contains_unresolved_type(ctx.db, ty) {
                let id = ctx.pcla.variable(call, u16::from(index));
                solved.insert(id, ty);
            }
        }
    }
    solved.extend(ctx.pcla.completed.iter().map(|(&id, &ty)| (id, ty)));
    solved
}

#[cfg(test)]
mod tests {
    use vlie_resolve::import_map::file_import_map;
    use vlie_salsa::TestDb;
    use vlie_types::Nullability;

    use super::*;

    #[test]
    fn pcla_preserves_kotlin_any_bounds_and_nullable_implicit_receiver() {
        let (mut db, sf) = TestDb::single_kotlin("fun test() { val x = 1 }");
        db.seal_workspace();
        let db = db.db();
        let func = vlie_hir::file_functions(db, sf)[0];
        let bwsm = vlie_hir::function_body(db, func);
        let expr_id = bwsm
            .body
            .exprs
            .iter()
            .next()
            .map(|(id, _)| id)
            .expect("body has expression");
        let scope = bwsm.scopes.scope_of(expr_id);
        let fim = file_import_map(db, sf);
        let mut ctx = InferenceContext::new(db, func, bwsm, fim);

        let any = crate::kotlin_view::builtin(db, ctx.view, "Any");
        let string_ty = crate::kotlin_view::builtin(db, ctx.view, "String");
        let var_id = ctx.pcla.variable(expr_id, 0);

        // `record` must keep `kotlin.Any` bounds (whose synthetic `TypeId` has
        // `has_error == true`).
        assert!(
            ctx.pcla.record(
                db,
                var_id,
                Bound::lower(any, BoundSource::Receiver),
                expr_id,
            ),
            "Pcla::record must accept kotlin.Any"
        );

        // `substitutions` must preserve `kotlin.Any` solutions.
        let mut sess = InferenceSession::new(ctx.view);
        sess.nullable_occurrences = true;
        let local = sess.postponed_alias(var_id);
        sess.fix(db, &KotlinPolicy, local, any);
        assert_eq!(substitutions(&ctx, &sess, None), vec![(var_id, any)]);

        // `fix_implicit_receivers` must preserve `?` on a nullable variable
        // occurrence (`α?` fixed to `String` becomes `String?`).
        let nullable_var = Type::new(
            db,
            TypeKind::InferVar {
                id: var_id,
                flavour: InferVarFlavour::BuilderReceiver,
            },
            Nullability::Nullable,
        );
        bind_receiver(
            &mut ctx,
            scope,
            LambdaReceiver {
                lambda: expr_id,
                ty: nullable_var,
            },
        );
        fix_implicit_receivers(&mut ctx, var_id, string_ty);
        assert_eq!(
            ctx.lambda_receiver_scopes.get(&scope).map(|r| r.ty),
            Some(string_ty.or_null(db))
        );
    }
}
