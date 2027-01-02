// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Builder inference constraint import and publication.

mod candidate;
mod component;
mod receivers;
mod trials;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_hir_queries::{ExprId, FunctionLoc};
use vlie_inference_constraints::{
    Bound, BoundKind, BoundSource, InferenceSession, contains_unresolved_type,
};
use vlie_salsa::Db;
use vlie_type_model::{InferVarFlavour, InferVarId, Type};

use crate::context::InferenceContext;

use self::candidate::builder_vars;
use self::receivers::receiver_variable;
use self::trials::BodyTrial;

pub use self::candidate::{
    candidate_var, export_bounds, import_bounds, register_body_variables, substitutions,
    translate_type,
};
pub use self::receivers::{report_stub_receiver, semi_fix_receiver, unfixed_explicit_receiver};
pub use self::trials::{
    bind_receiver, consume, defer_check, finish_trial, fix_implicit_receivers, remove_checked,
    take_checks,
};

/// The common base of the candidate constraint systems in postponed bodies.
/// Variables retain their call-site identities while pending constraints are
/// owned by the inference engine, including constraints between calls.
pub struct Pcla<'db> {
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

impl<'db> Pcla<'db> {
    /// A body's constraint storage, kept open until its calls are completed.
    pub fn new(
        view: vlie_declaration_index::ClassViewKey<'db>,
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

    /// Whether no postponed constraints or attribution trials remain.
    #[cfg(feature = "test-utils")]
    pub fn is_empty(&self) -> bool {
        self.session.vars().is_empty()
            && self.session.pending_bounds().next().is_none()
            && self.completed.is_empty()
            && self.committed_calls.is_empty()
            && self.input_views.is_empty()
            && self.trials.is_empty()
            && self.inner_variables.is_empty()
    }

    /// Identity of an invocation parameter in the current HIR body.
    pub fn variable(&self, call: ExprId<'db>, index: u16) -> InferVarId {
        let expression = self.namespace.expression(call).min(u32::MAX >> 8);
        let slot = u32::from(index.min(u16::from(u8::MAX)));
        InferVarId::new((expression << 8) | slot)
    }

    /// The invocation owning an open variable, if it belongs to this body.
    pub fn local_call(&self, id: InferVarId) -> Option<ExprId<'db>> {
        self.namespace.call(id)
    }

    /// A variable belonging to an inner attributed body whose declaration
    /// stands within this body's invocation range.
    pub fn inner_variable_in(&self, id: InferVarId, range: rowan::TextRange) -> bool {
        self.inner_variables
            .get(&id)
            .is_some_and(|site| range.contains_range(*site))
    }

    /// A variable carried into this body from a lexical ancestor.
    pub fn ancestor_variable(&self, id: InferVarId) -> bool {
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
    pub fn fork_body(&mut self, body: FunctionLoc<'db>, expressions: usize) -> Self {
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
    pub fn merge_body(
        &mut self,
        db: &'db dyn Db,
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

    /// The pending constraints directly targeting a postponed variable.
    pub fn bounds(&self, id: InferVarId) -> impl Iterator<Item = Bound<'db>> + '_ {
        self.session.queued_bounds_for(id)
    }

    /// Register all variable occurrences before adding a constraint to the
    /// base system. The candidate receives a copy for incorporation.
    fn register_type(&mut self, db: &'db dyn Db, ty: Type<'db>) {
        for id in builder_vars(db, ty) {
            self.session
                .register_var(id, InferVarFlavour::BuilderReceiver);
        }
    }

    /// Commit a bound from an attributed expression to the body system.
    pub fn record(
        &mut self,
        db: &'db dyn Db,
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
    pub fn committed(&self, call: ExprId<'db>) -> bool {
        self.committed_calls.contains(&call)
    }

    /// Commit only the selected candidate's trial. The local identities in
    /// `bounds` have been translated back to body variable identities.
    pub fn commit_candidate(
        &mut self,
        db: &'db dyn Db,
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
        for index in (0..=u8::MAX).take(count) {
            self.session.register_var(
                self.variable(call, u16::from(index)),
                InferVarFlavour::BuilderReceiver,
            );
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
    pub fn body_bounds(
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
    pub fn complete(&mut self, substitutions: &[(InferVarId, Type<'db>)]) {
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
    pub fn substitute_fixed(&self, db: &'db dyn Db, ty: Type<'db>) -> Type<'db> {
        crate::utils::replace_infer_vars(db, ty, &|id, occurrence| {
            self.completed.get(&id).map_or(occurrence, |&fixed| {
                InferenceSession::occurrence(db, occurrence, fixed)
            })
        })
    }

    /// While attributing a selected callback, retain its enclosing input
    /// variable in value types. Member lookup alone may use the proper
    /// representative known at that point. This does not fix a variable.
    pub fn push_input_view(&mut self, representatives: Vec<(InferVarId, Type<'db>)>) {
        self.input_views.push(representatives);
    }

    pub fn pop_input_view(&mut self) {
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
    pub fn receiver_lookup_type(&self, db: &'db dyn Db, ty: Type<'db>) -> Type<'db> {
        if self.input_views.is_empty() || receiver_variable(db, ty).is_none() {
            return ty;
        }
        crate::utils::replace_infer_vars(db, ty, &|id, occurrence| {
            self.input_representative(id)
                .map_or(occurrence, |representative| {
                    InferenceSession::occurrence(db, occurrence, representative)
                })
        })
    }
}

/// Publish the substitutions determined by completed calls. Expected types
/// alone can determine a builder parameter, even when its body adds nothing.
pub fn complete_body_variables<'db>(
    ctx: &InferenceContext<'db>,
) -> FxHashMap<InferVarId, Type<'db>> {
    let mut solved = FxHashMap::default();
    for (&call, (_, types)) in &ctx.in_progress.method_type_args {
        for (index, &ty) in (0..=u8::MAX).zip(types) {
            if !ty.has_solver_state(ctx.db) && !contains_unresolved_type(ctx.db, ty) {
                let id = ctx.pcla.variable(call, u16::from(index));
                solved.insert(id, ty);
            }
        }
    }
    solved.extend(ctx.pcla.completed.iter().map(|(&id, &ty)| (id, ty)));
    solved
}
