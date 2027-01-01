// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use rowan::TextSize;
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use vlie_hir_queries::flow::FlowPoint;
use vlie_hir_queries::{
    BindingId, BodyScopes, Expr, ExprId, FunctionLoc, HirNode, ScopeIdx, each_child,
};
use vlie_salsa::Db;
use vlie_type_model::Type;

use crate::context::InferenceContext;
use vlie_type_relations::SubtypeChecker;

use super::NarrowTarget;

mod scan;
pub use scan::{
    DelayedArgument, MemberPlacement, compute_captured_mutated_locals, delayed_arguments,
};

/// Grounded capture values at one validation state, keyed by the body and
/// expression that perform each write.
pub type CaptureValueSnapshot<'db> = Box<[(FunctionLoc<'db>, ExprId<'db>, Type<'db>)]>;

/// K17005/K17006: the local `var`s of a Kotlin body that a closure inside
/// it reassigns, and where a smart cast on each is unstable.
///
/// kotlinc's `FirLocalVariableAssignmentAnalyzer` makes such a variable
/// unstable once its traversal enters the capturing closure, and inside
/// every closure that does not run in place, since that closure can run
/// after any write. A read before the first capturing closure and outside
/// such closures keeps its smart cast
/// (`CapturedVariableSmartcastImpossible_read_before_closure.kt`,
/// `CapturedVariableSmartcastImpossible_read_in_earlier_closure.kt`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CapturedLocals<'db> {
    owner: Option<FunctionLoc<'db>>,
    captures: FxHashMap<BindingId<'db>, Vec<Capture<'db>>>,
    /// Writes that may execute after a closure has been created.
    later: FxHashMap<BindingId<'db>, Vec<LaterWrite<'db>>>,
    /// The member bodies through which a read reaches the declaring body.
    members: FxHashMap<FunctionLoc<'db>, MemberPlacement<'db>>,
    /// Direct anonymous class initialization bodies with captured places.
    initializers: FxHashMap<vlie_hir_queries::InnerClass, InitializerPlacement<'db>>,
    /// Their attributed normal continuations.
    initializer_flows:
        FxHashMap<vlie_hir_queries::InnerClass, vlie_hir_queries::InitializerFlow<'db>>,
    /// Delayed argument bodies, ordered outermost first.
    delayed: Vec<DelayedArgument>,
    /// In-place classifications of the finished declaring body.
    in_place: FxHashSet<ExprId<'db>>,
    /// The type stored by each candidate, identified in its own body.
    stored: FxHashMap<(FunctionLoc<'db>, ExprId<'db>), Stored<'db>>,
    /// Candidate expressions indexed by their performing body.
    writes_by_body: FxHashMap<FunctionLoc<'db>, Vec<ExprId<'db>>>,
    /// The declaring scope of each captured local.
    declared_in: FxHashMap<BindingId<'db>, ScopeIdx<'db>>,
    /// Each lambda of the body, by the scope its parameters live in.
    lambdas: FxHashMap<ScopeIdx<'db>, ExprId<'db>>,
}

/// The body of a directly executed anonymous initializer and local writes
/// that must also end the caller's implications or value identities.
#[derive(Clone, Debug, PartialEq, Eq)]
struct InitializerPlacement<'db> {
    member: FunctionLoc<'db>,
    writes: Vec<(ExprId<'db>, NarrowTarget<'db>)>,
}

impl<'db> InitializerPlacement<'db> {
    fn flow(
        &self,
        result: &vlie_hir_queries::InferenceResult<'db>,
    ) -> vlie_hir_queries::InitializerFlow<'db> {
        let mut flow = result.initializer_flow().cloned().unwrap_or_default();
        let mut cleared = flow.cleared.into_vec();
        for (expr, target) in &self.writes {
            if result.compound_assign_operator(*expr)
                != Some(vlie_hir_queries::CompoundAssignOperator::Assign)
                && !cleared.contains(target)
            {
                cleared.push(target.clone());
            }
        }
        flow.cleared = cleared.into_boxed_slice();
        flow
    }
}

/// A syntactically later write, related to the closure whose creation
/// precedes it on the structural graph.
#[derive(Clone, Debug, PartialEq, Eq)]
struct LaterWrite<'db> {
    closure: FlowPoint<'db>,
    expr: ExprId<'db>,
    available_at: TextSize,
}

/// One write that can reassign a local from a closure.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Capture<'db> {
    /// The closure the write runs in.
    closure: CapturingClosure<'db>,
    /// The body and expression that perform the write.
    site: (FunctionLoc<'db>, ExprId<'db>),
    /// Where inference has finished resolving this write's value.
    available_at: TextSize,
}

/// The closure a capturing write runs in.
#[derive(Clone, Debug, PartialEq, Eq)]
enum CapturingClosure<'db> {
    /// The lambdas and local functions around the write that the local's
    /// declaring scope encloses, the outermost first, each with where it is
    /// entered. Which of them runs in place is known only once the walk
    /// selects the call it is an argument of.
    Lambdas(SmallVec<[(ExprId<'db>, TextSize); 2]>),
    /// A deferred member body of a class the body declares (method, local
    /// class member, or closure inside a member body), together with any
    /// enclosing lambdas in the scanned body around the class's declaration.
    Member {
        lambdas: SmallVec<[(ExprId<'db>, TextSize); 2]>,
        class_start: TextSize,
    },
}

impl<'db> CapturingClosure<'db> {
    /// Where the closure that can run the write after the code around it is
    /// entered: the outermost lambda around the write that doesn't run in
    /// place, since kotlinc's `FirLocalVariableAssignmentAnalyzer` makes a
    /// local unstable only on entering such a closure. `None` when every
    /// lambda around the write runs in place, so the write is an ordinary
    /// one of the code around it
    /// (`CapturedVariableSmartcastImpossible_written_in_in_place_closure.kt`).
    fn entered(&self, runs_in_place: &impl Fn(ExprId<'db>) -> bool) -> Option<TextSize> {
        match self {
            CapturingClosure::Lambdas(lambdas) => lambdas
                .iter()
                .find(|(lambda, _)| !runs_in_place(*lambda))
                .map(|&(_, entered_at)| entered_at),
            CapturingClosure::Member {
                lambdas,
                class_start,
            } => lambdas
                .iter()
                .find(|(lambda, _)| !runs_in_place(*lambda))
                .map(|&(_, entered_at)| entered_at)
                .or(Some(*class_start)),
        }
    }
}

/// The value a candidate write stores, once its body has been typed.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Stored<'db> {
    /// A member body whose first-stage inference has not been read yet.
    Deferred,
    /// An as-yet unresolved write cannot prove type preservation.
    Unknown,
    /// The grounded type of the written value.
    Value(Type<'db>),
}

impl<'db> Stored<'db> {
    fn breaks(self, ctx: &InferenceContext<'db>, narrowed: Option<Type<'db>>) -> bool {
        match self {
            Self::Deferred => narrowed.is_none(),
            Self::Unknown => true,
            Self::Value(ty) => narrowed.is_none_or(|narrowed| {
                // A resolved error type already has its own diagnostic.
                if ty.has_error(ctx.db) {
                    return false;
                }
                if ty.has_solver_state(ctx.db) {
                    return true;
                }
                let mut owners = FxHashSet::default();
                vlie_type_views::type_keys::collect_type_variable_owners(ctx.db, ty, &mut owners);
                vlie_type_views::type_keys::collect_type_variable_owners(
                    ctx.db,
                    narrowed,
                    &mut owners,
                );
                !SubtypeChecker::with_distinct_rigid(ctx.db, ctx.view, owners)
                    .with_flexible_platform()
                    .is_subtype(ty, narrowed)
            }),
        }
    }
}

/// A smart-cast read of a local, as [`CapturedLocals::is_unstable`] judges
/// it.
#[derive(Copy, Clone, Debug)]
pub struct LocalRead<'db> {
    /// The body and expression that consume the narrowing.
    pub body: FunctionLoc<'db>,
    pub expr: ExprId<'db>,
    /// The scope the read sits in.
    pub scope: ScopeIdx<'db>,
    /// Where the read starts in `body`.
    pub at: TextSize,
    /// The narrowed type the read needs, or no type for an aliasing read
    /// that requires stable variable identity.
    pub narrowed: Option<Type<'db>>,
}

impl<'db> CapturedLocals<'db> {
    /// Whether structural reachability found a write after closure creation.
    pub fn has_later_writes(&self) -> bool {
        !self.later.is_empty()
    }

    /// Delayed arguments in the enclosing body's source coordinates.
    pub fn delayed_arguments(&self) -> &[DelayedArgument] {
        &self.delayed
    }

    /// Whether the body has no closure writes or initializer transfers.
    pub fn is_empty(&self) -> bool {
        self.captures.is_empty() && self.later.is_empty() && self.initializers.is_empty()
    }

    /// Whether `binding` has any candidate closure write in the body (before
    /// filtering by `runs_in_place`).
    pub fn has_captures(&self, binding: BindingId<'db>) -> bool {
        self.captures.contains_key(&binding) || self.later.contains_key(&binding)
    }

    /// Whether some closure of the body that doesn't run in place, as
    /// `runs_in_place` judges each lambda, reassigns `binding`.
    pub fn reassigns(
        &self,
        binding: BindingId<'db>,
        runs_in_place: impl Fn(ExprId<'db>) -> bool,
    ) -> bool {
        self.captures.get(&binding).is_some_and(|captures| {
            captures
                .iter()
                .any(|capture| capture.closure.entered(&runs_in_place).is_some())
        })
    }

    /// Whether a smart cast on `binding` at `read` is unstable: a write that
    /// can break the narrowing runs in a closure that doesn't run in place
    /// and starts before the read, or the read is inside a closure the
    /// local's declaring scope encloses and that `runs_in_place` doesn't
    /// accept, which can run after any capturing write.
    pub fn is_unstable(
        &self,
        binding: BindingId<'db>,
        ctx: &InferenceContext<'db>,
        read: &LocalRead<'db>,
        runs_in_place: impl Fn(ExprId<'db>) -> bool,
    ) -> bool {
        if self.later_write_breaks(binding, ctx, read, &runs_in_place) {
            return true;
        }
        let Some(captures) = self.captures.get(&binding) else {
            return false;
        };
        let offset = self
            .members
            .get(&read.body)
            .map_or_else(TextSize::default, |member| member.offset);
        let read_at = self.position(read.at + offset);
        let mut captured = false;
        for capture in captures {
            let fallback_stored = || {
                self.stored
                    .get(&capture.site)
                    .copied()
                    .unwrap_or(Stored::Unknown)
            };
            let stored = if self.owner != Some(read.body) && capture.site.0 == read.body {
                ctx.enclosing_write_values
                    .get(&capture.site.1)
                    .map_or_else(fallback_stored, |ty| {
                        ty.map_or(Stored::Unknown, Stored::Value)
                    })
            } else {
                fallback_stored()
            };
            // K2 resolves lambda arguments after ordinary arguments. The
            // ordering is also shared by member reads, so a later member's
            // write is unknown at an earlier member even when its type has
            // already been collected by the inference pass.
            let update_read = capture.site.0 == read.body
                && (capture.site.1 == read.expr
                    || written_target(&ctx.bwsm.body.exprs[capture.site.1]) == Some(read.expr));
            if (stored == Stored::Deferred && read.narrowed.is_some())
                || ((self.position(capture.available_at) < read_at || update_read)
                    && !stored.breaks(ctx, read.narrowed))
            {
                continue;
            }
            let Some(entered_at) = capture.closure.entered(&runs_in_place) else {
                continue;
            };
            if self.position(entered_at) < read_at {
                return true;
            }
            captured = true;
        }
        if !captured {
            return false;
        }
        let Some(&declared) = self.declared_in.get(&binding) else {
            return false;
        };
        if self.owner != Some(read.body) {
            return self
                .members
                .get(&read.body)
                .is_some_and(|member| member.deferred || in_lambda(&ctx.bwsm.scopes, read.scope));
        }
        lambdas_within(&ctx.bwsm.scopes, declared, read.scope)
            .filter_map(|scope| self.lambdas.get(&scope))
            .any(|&lambda| !runs_in_place(lambda))
    }

    fn later_write_breaks(
        &self,
        binding: BindingId<'db>,
        ctx: &InferenceContext<'db>,
        read: &LocalRead<'db>,
        runs_in_place: &impl Fn(ExprId<'db>) -> bool,
    ) -> bool {
        let Some(writes) = self.later.get(&binding) else {
            return false;
        };
        let Some(&declared) = self.declared_in.get(&binding) else {
            return false;
        };
        let Some(owner) = self.owner else {
            return false;
        };
        if owner == read.body && !in_lambda(&ctx.bwsm.scopes, read.scope) {
            return false;
        }
        let owner_body;
        let source = if owner == read.body {
            &*ctx.bwsm
        } else {
            owner_body = vlie_hir_queries::function_body(ctx.db, owner);
            &*owner_body
        };
        let member = self.members.get(&read.body);
        let scope = member.map_or(read.scope, |member| member.scope);
        let active: FxHashSet<_> = lambdas_within(&source.scopes, declared, scope)
            .filter_map(|scope| self.lambdas.get(&scope).copied())
            .filter(|&lambda| !runs_in_place(lambda))
            .map(|lambda| FlowPoint::Exit(HirNode::Expr(lambda)))
            .chain(
                member
                    .filter(|member| member.deferred || in_lambda(&ctx.bwsm.scopes, read.scope))
                    .map(|member| FlowPoint::Class(member.class)),
            )
            .collect();
        if active.is_empty() {
            return false;
        }
        let offset = member.map_or(TextSize::default(), |member| member.offset);
        let read_at = self.position(read.at + offset);
        writes.iter().any(|write| {
            active.contains(&write.closure)
                && (self.position(write.available_at) >= read_at
                    || self
                        .stored
                        .get(&(owner, write.expr))
                        .copied()
                        .unwrap_or(Stored::Unknown)
                        .breaks(ctx, read.narrowed))
        })
    }

    /// Judge a read from a member using the declaring body's completed
    /// classification of its lambdas.
    pub fn member_read_unstable(
        &self,
        ctx: &InferenceContext<'db>,
        binding: BindingId<'db>,
        read: &LocalRead<'db>,
    ) -> bool {
        self.is_unstable(binding, ctx, read, |lambda| self.in_place.contains(&lambda))
    }

    /// The source position in body-resolution order. Delayed arguments of
    /// one call share an anchor and are ordered by their written starts.
    fn position(&self, at: TextSize) -> SmallVec<[(TextSize, Option<TextSize>); 2]> {
        self.delayed
            .iter()
            .filter(|argument| argument.range.contains(at))
            .map(|argument| (argument.after, Some(argument.range.start())))
            .chain(std::iter::once((at, None)))
            .collect()
    }

    /// Member bodies that perform candidate writes, and the member bodies
    /// that lexically enclose them, in source order.
    pub fn writing_members(&self, db: &'db dyn Db) -> Vec<FunctionLoc<'db>> {
        let mut members = FxHashSet::default();
        for mut member in self.writes_by_body.keys().copied().chain(
            self.initializers
                .values()
                .map(|initializer| initializer.member),
        ) {
            while self.owner != Some(member) && members.insert(member) {
                let Some(site) = vlie_name_resolution::capture_site(db, member) else {
                    break;
                };
                member = site.owner;
            }
        }
        let mut members: Vec<_> = members.into_iter().collect();
        use salsa::plumbing::AsId;
        members.sort_by_cached_key(|&member| {
            let body = vlie_hir_queries::function_body(db, member);
            let at = body.body.body_expr.map_or(TextSize::from(0), |expr| {
                body.source_map.expr_range_in_body(expr).start()
            });
            let at = at
                + self
                    .owner
                    .and_then(|owner| vlie_hir_queries::body_offset_in_ancestor(db, member, owner))
                    .unwrap_or_default();
            (self.position(at), member.as_id())
        });
        members
    }

    /// Replace the types of the writes performed by a member after its
    /// lexical capture facts have been checked.
    pub fn update_member_types(
        &mut self,
        owner: FunctionLoc<'db>,
        result: &vlie_hir_queries::InferenceResult<'db>,
    ) -> bool {
        let mut changed = false;
        for &expr in self.writes_by_body.get(&owner).into_iter().flatten() {
            if let Some(stored) = self.stored.get_mut(&(owner, expr)) {
                let next = result
                    .assignment_value_type(expr)
                    .map_or(Stored::Unknown, Stored::Value);
                changed |= *stored != next;
                *stored = next;
            }
        }
        if let Some((&class, initializer)) = self
            .initializers
            .iter()
            .find(|(_, initializer)| initializer.member == owner)
        {
            self.initializer_flows
                .insert(class, initializer.flow(result));
        }
        changed
    }

    /// Flow projected from an anonymous object's initializer at creation.
    pub fn initializer_flow(
        &self,
        class: vlie_hir_queries::InnerClass,
    ) -> Option<vlie_hir_queries::InitializerFlow<'db>> {
        let initializer = self.initializers.get(&class)?;
        Some(
            self.initializer_flows
                .get(&class)
                .cloned()
                .unwrap_or_else(|| vlie_hir_queries::InitializerFlow {
                    cleared: initializer
                        .writes
                        .iter()
                        .map(|(_, target)| target.clone())
                        .collect(),
                    ..Default::default()
                }),
        )
    }

    /// Grounded capture values to publish with the declaring body's result.
    pub fn value_types(&self) -> CaptureValueSnapshot<'db> {
        use salsa::plumbing::AsId;
        let mut values: Vec<_> = self
            .stored
            .iter()
            .filter_map(|(&(owner, expr), &stored)| match stored {
                Stored::Value(ty) => Some((owner, expr, ty)),
                _ => None,
            })
            .collect();
        values
            .sort_unstable_by_key(|&(owner, expr, _)| (owner.as_id(), expr.into_raw().into_u32()));
        values.into_boxed_slice()
    }

    /// Grounded captured mutable locals and their closure/member writes in
    /// deterministic binding and site order, for `crate::BodyLoweringFacts`.
    pub fn entries_for_lowering(&self) -> Box<[crate::state::CapturedMutableLocal<'db>]> {
        use crate::state::{CapturedMutableLocal, CapturedWrite};
        use salsa::plumbing::AsId;

        let mut entries: Vec<_> = self
            .captures
            .iter()
            .map(|(&binding, captures)| {
                let mut writes: Vec<CapturedWrite<'db>> = captures
                    .iter()
                    .map(|capture| {
                        let (body, expr) = capture.site;
                        let value_type = match self.stored.get(&capture.site).copied() {
                            Some(Stored::Value(ty)) => Some(ty),
                            _ => None,
                        };
                        CapturedWrite {
                            body,
                            expr,
                            value_type,
                        }
                    })
                    .collect();
                writes.sort_unstable_by_key(|w| (w.body.as_id(), w.expr.into_raw().into_u32()));
                writes.dedup_by_key(|w| (w.body, w.expr));
                CapturedMutableLocal {
                    binding,
                    writes: writes.into_boxed_slice(),
                }
            })
            .collect();
        entries.sort_unstable_by_key(|entry| entry.binding.into_raw().into_u32());
        entries.into_boxed_slice()
    }

    /// An actual cycle in revalidation has no settled type proof for the
    /// values that vary around that cycle.
    pub fn invalidate_cyclic_members(&mut self, states: &[CaptureValueSnapshot<'db>]) {
        for (&(owner, expr), stored) in &mut self.stored {
            if Some(owner) == self.owner {
                continue;
            }
            let value = match *stored {
                Stored::Value(ty) => Some(ty),
                _ => None,
            };
            if states.iter().any(|state| {
                state
                    .iter()
                    .find(|&&(body, id, _)| body == owner && id == expr)
                    .map(|&(_, _, ty)| ty)
                    != value
            }) {
                *stored = Stored::Unknown;
            }
        }
    }

    /// Reconstruct the resolved capture relation of a completed ancestor.
    pub fn load_snapshot(&mut self, result: &vlie_hir_queries::InferenceResult<'db>) {
        self.stored
            .values_mut()
            .for_each(|stored| *stored = Stored::Unknown);
        for &(owner, expr, ty) in result.capture_value_types() {
            self.record_type(owner, expr, Some(ty));
        }
        self.in_place = result.capture_in_place_closures().iter().copied().collect();
    }

    /// Fill the capture sites from first-stage inference. Since first-stage
    /// member inference reads only first-stage enclosing inference, no query
    /// in that graph can reach the completing pass.
    pub fn load_types(
        &mut self,
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        types: &vlie_hir_queries::InferenceResult<'db>,
    ) {
        self.in_place = types.capture_in_place_closures().iter().copied().collect();
        let mut results = FxHashMap::default();
        for (&(owner, expr), stored) in &mut self.stored {
            let result: &vlie_hir_queries::InferenceResult<'db> = if owner == func {
                types
            } else {
                results.entry(owner).or_insert_with(|| {
                    vlie_inference_interface::body_inference_hooks::first_stage_inference(db, owner)
                })
            };
            *stored = result
                .assignment_value_type(expr)
                .map_or(Stored::Unknown, Stored::Value);
        }
        for (&class, initializer) in &self.initializers {
            let result = results.entry(initializer.member).or_insert_with(|| {
                vlie_inference_interface::body_inference_hooks::first_stage_inference(
                    db,
                    initializer.member,
                )
            });
            self.initializer_flows
                .insert(class, initializer.flow(result));
        }
    }

    /// Update a local candidate with the result of its own inference walk.
    pub fn record_type(
        &mut self,
        owner: FunctionLoc<'db>,
        expr: ExprId<'db>,
        ty: Option<Type<'db>>,
    ) {
        if let Some(stored) = self.stored.get_mut(&(owner, expr)) {
            *stored = ty.map_or(Stored::Unknown, Stored::Value);
        }
    }

    /// Whether this write is a candidate for one of this body's locals.
    pub fn contains_write(&self, func: FunctionLoc<'db>, expr: ExprId<'db>) -> bool {
        self.stored.contains_key(&(func, expr))
    }

    fn record(&mut self, binding: BindingId<'db>, capture: Capture<'db>, stored: Stored<'db>) {
        self.writes_by_body
            .entry(capture.site.0)
            .or_default()
            .push(capture.site.1);
        self.stored.insert(capture.site, stored);
        self.captures.entry(binding).or_default().push(capture);
    }
}

/// The completed relation shared by all members of a declaring body.
// SAFETY: `ExprId`, `BindingId`, and `ScopeIdx` contain foreign
// `la_arena::Idx<T>` indices, each a u32 with a phantom marker and no
// borrow. The remaining fields contain owned collections and interned
// handles (`FunctionLoc` and `Type`).
#[salsa::tracked(
    cycle_initial = capture_relation_initial,
    returns(clone),
    unsafe(non_salsa_values)
)]
/// Completed capture relation.
pub fn completed_capture_relation<'db>(
    db: &'db dyn Db,
    owner: FunctionLoc<'db>,
) -> Arc<CapturedLocals<'db>> {
    let result =
        vlie_inference_interface::body_inference_hooks::completed_lexical_ancestor(db, owner);
    let mut captures =
        compute_captured_mutated_locals(db, owner, &vlie_hir_queries::function_body(db, owner));
    captures.load_snapshot(&result);
    Arc::new(captures)
}

fn capture_relation_initial<'db>(
    _db: &'db dyn Db,
    _id: salsa::Id,
    _previous: Option<&Arc<CapturedLocals<'db>>>,
    _owner: FunctionLoc<'db>,
) -> Arc<CapturedLocals<'db>> {
    Arc::new(CapturedLocals::default())
}

/// The scopes of the lambdas around `scope` that `declared`, a scope around
/// it, strictly encloses, nearest first. They come from the scope index, so
/// the statements between them cost nothing.
fn lambdas_within<'a, 'db>(
    scopes: &'a BodyScopes<'db>,
    declared: ScopeIdx<'db>,
    scope: ScopeIdx<'db>,
) -> impl Iterator<Item = ScopeIdx<'db>> + 'a {
    scopes
        .lambda_scopes(scope)
        .take_while(move |&lambda| scopes.strictly_encloses(declared, lambda))
}

/// Whether `scope` is inside a lambda or local function of its body.
fn in_lambda<'db>(scopes: &BodyScopes<'db>, scope: ScopeIdx<'db>) -> bool {
    scopes.lambda_scopes(scope).next().is_some()
}

fn unwrapped_target<'db>(
    body: &vlie_hir_queries::Body<'db>,
    mut target: ExprId<'db>,
) -> ExprId<'db> {
    while let Expr::Annotated { expr, .. } = &body.exprs[target] {
        target = *expr;
    }
    target
}

fn written_target<'db>(expr: &Expr<'db>) -> Option<ExprId<'db>> {
    match expr {
        Expr::Assign { target, .. }
        | Expr::CompoundAssign { target, .. }
        | Expr::PreIncrement { target }
        | Expr::PreDecrement { target }
        | Expr::PostIncrement { target }
        | Expr::PostDecrement { target } => Some(*target),
        _ => None,
    }
}

/// Collect writes that can invalidate earlier facts in a guard or loop.
pub fn collect_assigned_targets<'db>(
    ctx: &InferenceContext<'db>,
    root: ExprId<'db>,
) -> FxHashSet<NarrowTarget<'db>> {
    collect_assigned_targets_with(ctx, root, crate::walk_query_hooks::resolve_narrow_target)
}

/// FIR's repeatable-scope assignment analysis tracks effectively local
/// declarations, excluding operator assignments (KT-57563).
pub fn collect_loop_assigned_targets<'db>(
    ctx: &InferenceContext<'db>,
    root: ExprId<'db>,
) -> FxHashSet<NarrowTarget<'db>> {
    collect_loop_assigned_targets_with(ctx, root, crate::walk_query_hooks::resolve_narrow_target)
}

/// Collect writes that can invalidate earlier facts in a guard or loop.
pub fn collect_assigned_targets_with<'db>(
    ctx: &InferenceContext<'db>,
    root: ExprId<'db>,
    resolve: impl Fn(&InferenceContext<'db>, ExprId<'db>) -> Option<NarrowTarget<'db>>,
) -> FxHashSet<NarrowTarget<'db>> {
    collect_targets(ctx, root, written_target, resolve)
}

/// FIR's repeatable-scope assignment analysis tracks effectively local
/// declarations, excluding operator assignments (KT-57563). Property
/// writes invalidate their facts at the write, not before the loop.
pub fn collect_loop_assigned_targets_with<'db>(
    ctx: &InferenceContext<'db>,
    root: ExprId<'db>,
    resolve: impl Fn(&InferenceContext<'db>, ExprId<'db>) -> Option<NarrowTarget<'db>>,
) -> FxHashSet<NarrowTarget<'db>> {
    let mut targets = collect_targets(
        ctx,
        root,
        |expr| match expr {
            Expr::Assign { target, .. } => Some(*target),
            _ => None,
        },
        resolve,
    );
    targets.retain(|target| match target {
        NarrowTarget::Local(binding) => !ctx.bwsm.body.constructor_properties.contains(binding),
        NarrowTarget::Captured { owner, binding } => {
            !vlie_hir_queries::function_body(ctx.db, *owner)
                .body
                .constructor_properties
                .contains(binding)
        }
        _ => false,
    });
    targets
}

fn collect_targets<'db>(
    ctx: &InferenceContext<'db>,
    root: ExprId<'db>,
    written: impl Fn(&Expr<'db>) -> Option<ExprId<'db>>,
    resolve: impl Fn(&InferenceContext<'db>, ExprId<'db>) -> Option<NarrowTarget<'db>>,
) -> FxHashSet<NarrowTarget<'db>> {
    let body = &ctx.bwsm.body;
    let mut assigned = FxHashSet::default();
    let mut pending = vec![HirNode::Expr(root)];
    let mut seen = FxHashSet::default();
    while let Some(node) = pending.pop() {
        if !seen.insert(node) {
            continue;
        }
        if let HirNode::Expr(id) = node
            && let Some(target) = written(&body.exprs[id])
            && let Some(key) = resolve(ctx, unwrapped_target(body, target))
        {
            assigned.insert(key);
        }
        each_child(body, node, |child| pending.push(child));
    }
    assigned
}
