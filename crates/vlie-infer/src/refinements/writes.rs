// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use vlie_hir::flow::{FlowEdgeKind, FlowPoint};
use vlie_hir::{
    BindingId, BodyScopes, BodyWithSourceMap, Expr, ExprId, FunctionLoc, HirNode, InnerClass,
    InnerMember, ScopeIdx, each_child,
};
use vlie_salsa::Db;
use vlie_types::Type;

use crate::context::InferenceContext;
use crate::subtype_checker::SubtypeChecker;
use crate::walk::resolve_narrow_target;

use super::{NarrowTarget, resolve_local};

/// Grounded capture values at one validation state, keyed by the body and
/// expression that perform each write.
pub(crate) type CaptureValueSnapshot<'db> = Box<[(FunctionLoc<'db>, ExprId<'db>, Type<'db>)]>;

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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CapturedLocals<'db> {
    owner: Option<FunctionLoc<'db>>,
    captures: FxHashMap<BindingId<'db>, Vec<Capture<'db>>>,
    /// Writes that may execute after a closure has been created.
    later: FxHashMap<BindingId<'db>, Vec<LaterWrite<'db>>>,
    /// The member bodies through which a read reaches the declaring body.
    members: FxHashMap<FunctionLoc<'db>, MemberPlacement<'db>>,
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
                crate::infer::constraints::collect_type_variable_owners(ctx.db, ty, &mut owners);
                crate::infer::constraints::collect_type_variable_owners(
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
pub(crate) struct LocalRead<'db> {
    /// The body and expression that consume the narrowing.
    pub(crate) body: FunctionLoc<'db>,
    pub(crate) expr: ExprId<'db>,
    /// The scope the read sits in.
    pub(crate) scope: ScopeIdx<'db>,
    /// Where the read starts in `body`.
    pub(crate) at: TextSize,
    /// The narrowed type the read needs, or no type for an aliasing read
    /// that requires stable variable identity.
    pub(crate) narrowed: Option<Type<'db>>,
}

impl<'db> CapturedLocals<'db> {
    /// Whether the body has no closure writes at all.
    pub(crate) fn is_empty(&self) -> bool {
        self.captures.is_empty() && self.later.is_empty()
    }

    /// Whether `binding` has any candidate closure write in the body (before
    /// filtering by `runs_in_place`).
    pub(crate) fn has_captures(&self, binding: BindingId<'db>) -> bool {
        self.captures.contains_key(&binding) || self.later.contains_key(&binding)
    }

    /// Whether some closure of the body that doesn't run in place, as
    /// `runs_in_place` judges each lambda, reassigns `binding`.
    pub(crate) fn reassigns(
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
    pub(crate) fn is_unstable(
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
            let stored = if self.owner != Some(read.body) && capture.site.0 == read.body {
                ctx.enclosing_write_values
                    .get(&capture.site.1)
                    .map_or(self.stored[&capture.site], |ty| {
                        ty.map_or(Stored::Unknown, Stored::Value)
                    })
            } else {
                self.stored[&capture.site]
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
        let source = if owner == read.body {
            ctx.bwsm.clone()
        } else {
            vlie_hir::function_body(ctx.db, owner)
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
        let read_at =
            self.position(read.at + member.map_or(TextSize::default(), |member| member.offset));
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
    pub(crate) fn member_read_unstable(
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
    pub(crate) fn writing_members(&self, db: &'db dyn Db) -> Vec<FunctionLoc<'db>> {
        let mut members = FxHashSet::default();
        for mut member in self.writes_by_body.keys().copied() {
            while self.owner != Some(member) && members.insert(member) {
                let Some(site) = vlie_resolve::capture_site(db, member) else {
                    break;
                };
                member = site.owner;
            }
        }
        let mut members: Vec<_> = members.into_iter().collect();
        use salsa::plumbing::AsId;
        members.sort_by_key(|&member| {
            let body = vlie_hir::function_body(db, member);
            let at = body.body.body_expr.map_or(TextSize::from(0), |expr| {
                body.source_map.expr_range(expr).start()
            });
            let at = at
                + self
                    .owner
                    .and_then(|owner| vlie_hir::body_offset_in_ancestor(db, member, owner))
                    .unwrap_or_default();
            (self.position(at), member.as_id())
        });
        members
    }

    /// Replace the types of the writes performed by a member after its
    /// lexical capture facts have been checked.
    pub(crate) fn update_member_types(
        &mut self,
        owner: FunctionLoc<'db>,
        result: &vlie_hir::InferenceResult<'db>,
    ) -> bool {
        let mut changed = false;
        for &expr in self.writes_by_body.get(&owner).into_iter().flatten() {
            let stored = self.stored.get_mut(&(owner, expr)).expect("indexed write");
            let next = result
                .assignment_value_type(expr)
                .map_or(Stored::Unknown, Stored::Value);
            changed |= *stored != next;
            *stored = next;
        }
        changed
    }

    /// Grounded capture values to publish with the declaring body's result.
    pub(crate) fn value_types(&self) -> CaptureValueSnapshot<'db> {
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
    /// deterministic binding and site order, for [`crate::BodyLoweringFacts`].
    pub(crate) fn entries_for_lowering(
        &self,
    ) -> Box<[crate::lowering_facts::CapturedMutableLocal<'db>]> {
        use crate::lowering_facts::{CapturedMutableLocal, CapturedWrite};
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
    pub(crate) fn invalidate_cyclic_members(&mut self, states: &[CaptureValueSnapshot<'db>]) {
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
    pub(crate) fn load_snapshot(&mut self, result: &vlie_hir::InferenceResult<'db>) {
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
    pub(crate) fn load_types(
        &mut self,
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        types: &vlie_hir::InferenceResult<'db>,
    ) {
        self.in_place = types.capture_in_place_closures().iter().copied().collect();
        let mut results = FxHashMap::default();
        for (&(owner, expr), stored) in &mut self.stored {
            let result: &vlie_hir::InferenceResult<'db> = if owner == func {
                types
            } else {
                results
                    .entry(owner)
                    .or_insert_with(|| crate::first_stage_inference(db, owner))
            };
            *stored = result
                .assignment_value_type(expr)
                .map_or(Stored::Unknown, Stored::Value);
        }
    }

    /// Update a local candidate with the result of its own inference walk.
    pub(crate) fn record_type(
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
    pub(crate) fn contains_write(&self, func: FunctionLoc<'db>, expr: ExprId<'db>) -> bool {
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
pub(crate) fn completed_capture_relation<'db>(
    db: &'db dyn Db,
    owner: FunctionLoc<'db>,
) -> Arc<CapturedLocals<'db>> {
    let result = crate::completed_lexical_ancestor(db, owner);
    let mut captures =
        compute_captured_mutated_locals(db, owner, &vlie_hir::function_body(db, owner));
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

/// The captured locals of `bwsm`, the body of the Kotlin function `func`.
///
/// A write is a simple or compound assignment or an increment or decrement
/// of a local `var` of `func`. It captures the variable when it can run
/// after the code around it, as kotlinc's capture analysis decides:
///
/// - inside a lambda or local function (both lower to `Expr::Lambda`) that
///   the variable's declaring scope strictly encloses;
/// - in a method of an anonymous object, at any depth of nested objects;
/// - in any member body of a local class;
/// - inside a closure within any of those member bodies, or inside an
///   anonymous object that a closure of an enclosing body creates.
///
/// A write directly in an anonymous object's `init` block, property
/// initializer or accessor runs in place and captures nothing: kotlinc
/// records no capture for those bodies
/// (`CapturedVariableSmartcastImpossible_anonymous_object_in_place_write.kt`).
///
/// kotlinc's `allAssignmentsPreserveType` keeps a smart cast whose
/// capturing writes all store a subtype of the narrowed type. The scan
/// records the write identities, and inference supplies their value types.
///
/// The members of a class declared in the body are bodies of their own,
/// which [`vlie_hir::inner_class_bodies`] lists. A name in one resolves as
/// Kotlin resolves it: to a local of the member body first, then to the
/// nearest local of the bodies around the class
/// ([`vlie_resolve::captured_local`]), before any member of an implicit
/// receiver. Only the scope trees are read, never a member body's
/// inference, which reads this body's own.
pub(crate) fn compute_captured_mutated_locals<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
) -> CapturedLocals<'db> {
    let closures = Closures::of(bwsm);
    let mut captured = CapturedLocals {
        owner: Some(func),
        delayed: delayed_arguments(bwsm),
        ..CapturedLocals::default()
    };
    for (id, expr) in bwsm.body.exprs.iter() {
        let Some(target) = written_target(expr) else {
            continue;
        };
        // Only a write inside a lambda can capture, so resolve no other.
        let scope = bwsm.scopes.scope_of(id);
        if !in_lambda(&bwsm.scopes, scope) {
            continue;
        }
        let target = unwrapped_target(&bwsm.body, target);
        let Some(binding) = resolve_local(target, &bwsm.body, &bwsm.scopes) else {
            continue;
        };
        if !bwsm.body.bindings[binding].is_mutable {
            continue;
        }
        if let Some(closure) = closures.capturing_closure(bwsm, binding, scope) {
            captured.record(
                binding,
                Capture {
                    closure,
                    site: (func, id),
                    available_at: bwsm.source_map.expr_range(id).end(),
                },
                Stored::Unknown,
            );
        }
    }
    let anonymous = (0..bwsm.body.anonymous_classes.len()).map(|i| InnerClass::Anonymous(i as u32));
    let local = (0..bwsm.body.local_classes.len()).map(|i| InnerClass::Local(i as u32));
    for class in anonymous.chain(local) {
        for member in vlie_hir::inner_class_bodies(db, func, class) {
            let member_body = vlie_hir::function_body(db, member);
            captured.delayed.extend(delayed_arguments(&member_body));
            if let Some(placement) = MemberPlacement::of(db, func, bwsm, member) {
                captured.members.insert(member, placement);
                record_member_writes(db, func, bwsm, &closures, member, &mut captured);
            }
        }
    }
    captured.delayed.sort_by_key(|argument| {
        (
            argument.range.start(),
            std::cmp::Reverse(argument.range.end()),
        )
    });
    captured.delayed.dedup();
    record_later_writes(db, func, bwsm, &closures, &mut captured);
    captured.declared_in = captured
        .captures
        .keys()
        .chain(captured.later.keys())
        .filter_map(|&binding| Some((binding, *closures.declared_in.get(&binding)?)))
        .collect();
    captured.lambdas = closures
        .lambdas
        .iter()
        .map(|(&scope, lambda)| (scope, lambda.expr))
        .collect();
    captured
}

// A closure can run after assignments on its continuation, even when those
// assignments are not themselves captured. The compiler's pre-resolution
// assignment analysis follows lexical continuations of jumps as well.
fn record_later_writes<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    closures: &Closures<'db>,
    captured: &mut CapturedLocals<'db>,
) {
    let writes: Vec<_> = bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| {
            let target = unwrapped_target(&bwsm.body, written_target(expr)?);
            let binding = resolve_local(target, &bwsm.body, &bwsm.scopes)?;
            bwsm.body.bindings[binding]
                .is_mutable
                .then_some((id, binding))
        })
        .collect();
    if writes.is_empty() || (closures.lambdas.is_empty() && captured.members.is_empty()) {
        return;
    }
    let graph = vlie_hir::flow::flow_skeleton(db, func);
    let mut forks: FxHashMap<_, _> = closures
        .lambdas
        .iter()
        .map(|(&scope, lambda)| (FlowPoint::Exit(HirNode::Expr(lambda.expr)), scope))
        .collect();
    for member in captured.members.values() {
        forks.insert(FlowPoint::Class(member.class), member.scope);
    }
    for (closure, scope) in forks {
        let reached = graph.reachable(closure, |kind| kind != FlowEdgeKind::Jump);
        for &(expr, binding) in &writes {
            if !closures.declared_in.get(&binding).is_some_and(|&declared| {
                bwsm.scopes.strictly_encloses(declared, scope)
                    || (matches!(closure, FlowPoint::Class(_))
                        && bwsm.scopes.encloses(declared, scope))
            }) || !reached.contains(&FlowPoint::Exit(HirNode::Expr(expr)))
            {
                continue;
            }
            captured.later.entry(binding).or_default().push(LaterWrite {
                closure,
                expr,
                available_at: bwsm.source_map.expr_range(expr).end(),
            });
            captured
                .stored
                .entry((func, expr))
                .or_insert(Stored::Unknown);
        }
    }
    // The map's equality is a Salsa dependency. Normalize the order of its
    // values independently of hash-map iteration.
    for writes in captured.later.values_mut() {
        writes.sort_by_key(|write| {
            (
                write.expr.into_raw().into_u32(),
                match write.closure {
                    FlowPoint::Exit(HirNode::Expr(lambda)) => (0, lambda.into_raw().into_u32()),
                    FlowPoint::Class(InnerClass::Local(index)) => (1, index),
                    FlowPoint::Class(InnerClass::Anonymous(index)) => (2, index),
                    _ => (3, 0),
                },
            )
        });
    }
}

/// A lambda of the body under scan.
struct Lambda<'db> {
    expr: ExprId<'db>,
    /// Its written start, translated into resolution order at a read.
    entered_at: TextSize,
}

/// The lambdas of the body under scan, by the scope each one's parameters
/// and top-level locals live in, and the declaring scope of each binding.
struct Closures<'db> {
    lambdas: FxHashMap<ScopeIdx<'db>, Lambda<'db>>,
    declared_in: FxHashMap<BindingId<'db>, ScopeIdx<'db>>,
}

impl<'db> Closures<'db> {
    fn of(bwsm: &BodyWithSourceMap<'db>) -> Self {
        let lambdas = bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(id, expr)| match expr {
                Expr::Lambda { body, .. } => {
                    let start = bwsm.source_map.expr_range(id).start();
                    let entered_at = start;
                    Some((
                        lambda_boundary_scope(*body, &bwsm.scopes)?,
                        Lambda {
                            expr: id,
                            entered_at,
                        },
                    ))
                }
                _ => None,
            })
            .collect();
        let declared_in = bwsm
            .scopes
            .iter()
            .flat_map(|(scope, data)| data.bindings.iter().map(move |&b| (b, scope)))
            .collect();
        Self {
            lambdas,
            declared_in,
        }
    }

    /// The lambdas around `scope` that the declaring scope of `binding`
    /// strictly encloses, the outermost first, each with where it is entered.
    fn enclosing_lambdas(
        &self,
        bwsm: &BodyWithSourceMap<'db>,
        binding: BindingId<'db>,
        scope: ScopeIdx<'db>,
    ) -> SmallVec<[(ExprId<'db>, TextSize); 2]> {
        let Some(&declared) = self.declared_in.get(&binding) else {
            return SmallVec::new();
        };
        let mut lambdas: SmallVec<[(ExprId<'db>, TextSize); 2]> =
            lambdas_within(&bwsm.scopes, declared, scope)
                .filter_map(|at| self.lambdas.get(&at))
                .map(|lambda| (lambda.expr, lambda.entered_at))
                .collect();
        lambdas.reverse();
        lambdas
    }

    /// The lambdas around `scope` that the declaring scope of `binding`
    /// strictly encloses, the outermost first, which a write at `scope`
    /// reassigns `binding` from. `None` when no such lambda exists.
    fn capturing_closure(
        &self,
        bwsm: &BodyWithSourceMap<'db>,
        binding: BindingId<'db>,
        scope: ScopeIdx<'db>,
    ) -> Option<CapturingClosure<'db>> {
        let lambdas = self.enclosing_lambdas(bwsm, binding, scope);
        (!lambdas.is_empty()).then_some(CapturingClosure::Lambdas(lambdas))
    }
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

/// A lambda argument whose body is resolved after the ordinary arguments.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct DelayedArgument {
    range: TextRange,
    after: TextSize,
}

fn delayed_arguments(bwsm: &BodyWithSourceMap<'_>) -> Vec<DelayedArgument> {
    arguments_end_by_lambda(bwsm)
        .into_iter()
        .map(|(lambda, after)| DelayedArgument {
            range: bwsm.source_map.expr_range(lambda),
            after,
        })
        .collect()
}

/// For each lambda passed as a call or constructor argument, where the
/// call's other arguments end: kotlinc enters a call's lambda arguments
/// after its other arguments.
fn arguments_end_by_lambda<'db>(bwsm: &BodyWithSourceMap<'db>) -> FxHashMap<ExprId<'db>, TextSize> {
    let body = &bwsm.body;
    let lambda_of = |mut arg: ExprId<'db>| {
        while let Expr::Annotated { expr, .. } = &body.exprs[arg] {
            arg = *expr;
        }
        matches!(body.exprs[arg], Expr::Lambda { .. }).then_some(arg)
    };
    let mut out = FxHashMap::default();
    for (_, expr) in body.exprs.iter() {
        let (Expr::Call { args, .. } | Expr::New { args, .. }) = expr else {
            continue;
        };
        let others_end = args
            .iter()
            .filter(|&&arg| lambda_of(arg).is_none())
            .map(|&arg| bwsm.source_map.expr_range(arg).end())
            .max();
        let Some(others_end) = others_end else {
            continue;
        };
        for lambda in args.iter().filter_map(|&arg| lambda_of(arg)) {
            out.insert(lambda, others_end);
        }
    }
    out
}

/// Record the locals of `func` that the writes of `member`, a body inside
/// a class `func`'s body declares, capture.
fn record_member_writes<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    closures: &Closures<'db>,
    member: FunctionLoc<'db>,
    captured: &mut CapturedLocals<'db>,
) {
    let member_body = vlie_hir::function_body(db, member);
    let Some(placement) = captured.members.get(&member).cloned() else {
        return;
    };
    let offset = placement.offset;
    for (id, expr) in member_body.body.exprs.iter() {
        let Some(target) = written_target(expr) else {
            continue;
        };
        // A `LocalRef` names a local of the member body itself, and a
        // qualified target such as `this.x` names no local at all.
        let target = unwrapped_target(&member_body.body, target);
        let Expr::Path(path) = &member_body.body.exprs[target] else {
            continue;
        };
        let [name] = &path.segments[..] else {
            continue;
        };
        if member_body.scopes.local_named(target, name).is_some() {
            continue;
        }
        let Some(local) = vlie_resolve::captured_local(db, member, name) else {
            continue;
        };
        if local.owner != func || !bwsm.body.bindings[local.binding].is_mutable {
            continue;
        }
        let in_closure = in_lambda(&member_body.scopes, member_body.scopes.scope_of(id));
        let lambdas = closures.enclosing_lambdas(bwsm, local.binding, placement.scope);
        if placement.deferred || in_closure {
            captured.record(
                local.binding,
                Capture {
                    closure: CapturingClosure::Member {
                        lambdas,
                        class_start: placement.class_start,
                    },
                    site: (member, id),
                    available_at: member_body.source_map.expr_range(id).end() + offset,
                },
                Stored::Deferred,
            );
        } else if !lambdas.is_empty() {
            // A direct anonymous-object `init` block or property initializer
            // runs in place when the object is constructed, so it captures
            // only if an enclosing lambda does not run in place.
            captured.record(
                local.binding,
                Capture {
                    closure: CapturingClosure::Lambdas(lambdas),
                    site: (member, id),
                    available_at: member_body.source_map.expr_range(id).end() + offset,
                },
                Stored::Deferred,
            );
        }
    }
}

/// Where a member body sits relative to the body under scan, which
/// declares the outermost class around it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct MemberPlacement<'db> {
    class: InnerClass,
    /// The scope of the body under scan where that class is declared.
    scope: ScopeIdx<'db>,
    /// Where that class's declaration or creation starts.
    class_start: TextSize,
    /// What a position in the member body adds to be one in the body under
    /// scan.
    offset: TextSize,
    /// Whether the member body runs later than that declaration: it is a
    /// method of an anonymous object, a member of a local class, or a body
    /// of a class that a closure of an intermediate body creates, or it
    /// lies inside such a body.
    deferred: bool,
}

impl<'db> MemberPlacement<'db> {
    fn of(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        bwsm: &BodyWithSourceMap<'db>,
        member: FunctionLoc<'db>,
    ) -> Option<Self> {
        let mut deferred = false;
        let mut inner = member;
        // The path from `member` up to `func` is as long as the classes
        // around `member` inside `func` are deep, so this loop ends.
        loop {
            let step = inner.inner_step(db)?;
            deferred |= matches!(step.class, InnerClass::Local(_))
                || matches!(step.member, InnerMember::Method(_));
            let site = vlie_resolve::capture_site(db, inner)?;
            if site.owner == func {
                let class_start = class_declaration_start(bwsm, site.class)?;
                return Some(Self {
                    class: site.class,
                    scope: site.scope,
                    class_start,
                    offset: vlie_hir::body_offset_in_ancestor(db, member, func)?,
                    deferred,
                });
            }
            deferred |= in_lambda(&site.body.scopes, site.scope);
            inner = site.owner;
        }
    }
}

/// Where `class`, a class `bwsm` declares, is created or declared.
fn class_declaration_start(bwsm: &BodyWithSourceMap<'_>, class: InnerClass) -> Option<TextSize> {
    let site = match class {
        InnerClass::Anonymous(i) => bwsm
            .body
            .anonymous_classes
            .get(i as usize)?
            .declaration_site
            .as_ref()?,
        InnerClass::Local(i) => &bwsm.body.local_classes.get(i as usize)?.declaration_site,
    };
    Some(site.start_in_body())
}

/// Whether `scope` is inside a lambda or local function of its body.
fn in_lambda<'db>(scopes: &BodyScopes<'db>, scope: ScopeIdx<'db>) -> bool {
    scopes.lambda_scopes(scope).next().is_some()
}

/// The `ScopeKind::Lambda` scope that owns `lambda_body`'s bindings (its
/// parameters and any top-level `val`/`var` in its body): the nearest lambda
/// scope at or around the body's own scope, which may be a nested `Block`
/// scope, read from the scope index.
fn lambda_boundary_scope<'db>(
    lambda_body: ExprId<'db>,
    scopes: &BodyScopes<'db>,
) -> Option<ScopeIdx<'db>> {
    let scope = *scopes.expr_scopes.get(&lambda_body)?;
    scopes.lambda_scopes(scope).next()
}

fn unwrapped_target<'db>(body: &vlie_hir::Body<'db>, mut target: ExprId<'db>) -> ExprId<'db> {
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
pub(crate) fn collect_assigned_targets<'db>(
    ctx: &InferenceContext<'db>,
    root: ExprId<'db>,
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
            && let Some(target) = written_target(&body.exprs[id])
            && let Some(key) = resolve_narrow_target(ctx, unwrapped_target(body, target))
        {
            assigned.insert(key);
        }
        each_child(body, node, |child| pending.push(child));
    }
    assigned
}
