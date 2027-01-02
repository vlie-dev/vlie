// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The relation between the writes of a body's locals and the closures the
//! writes and the reads of a smart cast run in.

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use vlie_hir_queries::{
    BindingId, BodyScopes, BodyWithSourceMap, CompoundAssignOperator, Expr, ExprId, FunctionLoc,
    InferenceResult, InitializerFlow, InnerClass, NarrowTarget, ScopeIdx,
};
use vlie_inference_interface::body_inference_hooks::{
    completed_lexical_ancestor, first_stage_inference,
};
use vlie_salsa::Db;
use vlie_type_model::Type;

mod order;
mod scan;
mod stability;
pub use scan::compute_captured_mutated_locals;
pub use stability::LocalRead;

/// Grounded capture values at one validation state, keyed by the body and
/// expression that perform each write.
pub type CaptureValueSnapshot<'db> = Box<[(FunctionLoc<'db>, ExprId<'db>, Type<'db>)]>;

/// A lambda or local function, identified in the body that holds it.
type Lambda<'db> = (FunctionLoc<'db>, ExprId<'db>);

/// An anonymous object, identified in the body that creates it.
type AnonymousObject<'db> = (FunctionLoc<'db>, InnerClass);

/// K17005/K17006: the local `var`s of a Kotlin body that code outside the
/// plain flow of the body can write, and where a smart cast on each is
/// unstable.
///
/// kotlinc's `FirLocalVariableAssignmentAnalyzer` makes such a variable
/// unstable once its traversal enters the capturing closure, and inside
/// every closure that does not run in place and that a write can follow. A
/// read before the first capturing closure and outside such closures keeps
/// its smart cast
/// (`CapturedVariableSmartcastImpossible_read_before_closure.kt`,
/// `CapturedVariableSmartcastImpossible_read_in_earlier_closure.kt`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CapturedLocals<'db> {
    owner: Option<FunctionLoc<'db>>,
    locals: FxHashMap<BindingId<'db>, WrittenLocal<'db>>,
    /// The member bodies through which a read reaches the declaring body.
    members: FxHashMap<FunctionLoc<'db>, MemberPlacement<'db>>,
    /// Direct anonymous class initialization bodies with captured places.
    initializers: FxHashMap<InnerClass, InitializerPlacement<'db>>,
    /// Their attributed normal continuations.
    initializer_flows: FxHashMap<InnerClass, InitializerFlow<'db>>,
    /// Delayed argument bodies, ordered outermost first.
    delayed: Vec<DelayedArgument>,
    /// The range of the receiver and the arguments of the call each lambda is
    /// an argument of.
    operands: FxHashMap<Lambda<'db>, TextRange>,
    /// The lambdas known to run in place, of the finished declaring body and
    /// of the member bodies whose classification a write or a read needs.
    in_place: FxHashSet<Lambda<'db>>,
    /// The type stored by each candidate, identified in its own body.
    stored: FxHashMap<(FunctionLoc<'db>, ExprId<'db>), Stored<'db>>,
    /// Candidate expressions indexed by their performing body.
    writes_by_body: FxHashMap<FunctionLoc<'db>, Vec<ExprId<'db>>>,
    /// Each lambda of the declaring body and its member bodies, by the scope
    /// its parameters live in.
    lambdas: FxHashMap<(FunctionLoc<'db>, ScopeIdx<'db>), LambdaSite<'db>>,
    /// The objects with supertype arguments that each body creates.
    creations: FxHashMap<FunctionLoc<'db>, Vec<Creation<'db>>>,
}

/// The creation of an anonymous object whose supertype constructor takes
/// arguments. kotlinc reads them in a constructor of the object, a function
/// that can read any other part of the object and any later write, but records
/// no closure for what they write. Positions are in the declaring body.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Creation<'db> {
    class: InnerClass,
    /// The scope of the code around the object.
    scope: ScopeIdx<'db>,
    start: TextSize,
    args: TextRange,
}

/// A lambda or local function and where it starts, as a position in the
/// declaring body.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct LambdaSite<'db> {
    lambda: Lambda<'db>,
    start: TextSize,
}

/// The nearest function around a place: a lambda, or else a method, an
/// accessor or the constructor of an object, and where it starts in the
/// declaring body.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct EnclosingFunction<'db> {
    lambda: Option<Lambda<'db>>,
    start: TextSize,
}

impl<'db> EnclosingFunction<'db> {
    /// The nearest of `lambdas`, which come nearest first, and the
    /// constructors of `creations`.
    fn nearest<'a>(
        lambdas: &[LambdaSite<'db>],
        creations: impl IntoIterator<Item = &'a Creation<'db>>,
    ) -> Option<Self>
    where
        'db: 'a,
    {
        let lambda = lambdas.first().map(|site| Self {
            lambda: Some(site.lambda),
            start: site.start,
        });
        creations
            .into_iter()
            .map(|creation| Self {
                lambda: None,
                start: creation.start,
            })
            .chain(lambda)
            .max_by_key(|function| function.start)
    }
}

/// A local with at least one candidate write.
#[derive(Clone, Debug, PartialEq, Eq)]
struct WrittenLocal<'db> {
    declared_in: ScopeIdx<'db>,
    writes: Vec<CandidateWrite<'db>>,
}

/// A write that can break a smart cast on its local out of evaluation order.
#[derive(Clone, Debug, PartialEq, Eq)]
struct CandidateWrite<'db> {
    /// The body and expression that perform the write.
    site: (FunctionLoc<'db>, ExprId<'db>),
    /// Where inference has finished resolving this write's value.
    available_at: TextSize,
    /// What the write runs in.
    closure: WriteClosure<'db>,
    /// The anonymous objects around the write, the innermost first.
    objects: SmallVec<[AnonymousObject<'db>; 1]>,
    /// The closures whose creation the write can follow.
    follows: Vec<Fork<'db>>,
}

/// Where a closure of the declaring body is created.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Fork<'db> {
    Lambda(ExprId<'db>),
    Class(InnerClass),
}

/// The closures a write runs in, inside the scope that declares its local.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct WriteClosure<'db> {
    /// The lambdas and local functions around the write, the outermost
    /// first, each with where its body is entered: its own start, or the
    /// start of the class for one of a member body. Which of them runs in
    /// place is known only once the walk selects the call it is an argument
    /// of.
    lambdas: SmallVec<[(Lambda<'db>, TextSize); 2]>,
    /// The start of the class a deferred member body around the write
    /// belongs to.
    deferred: Option<TextSize>,
}

impl<'db> WriteClosure<'db> {
    /// Whether the write is in some closure at all.
    fn captures(&self) -> bool {
        self.deferred.is_some() || !self.lambdas.is_empty()
    }

    /// Where the closure that can run the write after the code around it is
    /// entered: the outermost lambda around the write that doesn't run in
    /// place, since kotlinc's `FirLocalVariableAssignmentAnalyzer` makes a
    /// local unstable only on entering such a closure, or else the class of a
    /// deferred member body. `None` when everything around the write runs in
    /// place, so the write is an ordinary one of the code around it
    /// (`CapturedVariableSmartcastImpossible_written_in_in_place_closure.kt`).
    fn entered(&self, runs_in_place: &impl Fn(Lambda<'db>) -> bool) -> Option<TextSize> {
        self.lambdas
            .iter()
            .find(|(lambda, _)| !runs_in_place(*lambda))
            .map(|&(_, entered_at)| entered_at)
            .or(self.deferred)
    }
}

/// A lambda argument whose body is resolved after the ordinary arguments.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct DelayedArgument {
    range: TextRange,
    after: TextSize,
}

/// Where a member body sits relative to the declaring body, which declares
/// the outermost class around it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct MemberPlacement<'db> {
    class: InnerClass,
    /// The scope of the declaring body where that class is declared.
    scope: ScopeIdx<'db>,
    /// Where that class is declared or created.
    class_range: TextRange,
    /// What a position in the member body adds to be one in the declaring
    /// body.
    offset: TextSize,
    /// Whether the member body runs later than that declaration: it is a
    /// method of an anonymous object, a member of a local class, or inside
    /// such a body.
    deferred: bool,
    /// Whether the member body is in a function of an anonymous object that
    /// kotlinc reads as a closure of its own, but for whose writes it records
    /// none: an accessor, or the constructor its supertype arguments run in.
    unrecorded: bool,
    /// The lambdas of the bodies between the declaring and the member body
    /// that create the classes around the member, the outermost first.
    lambdas: SmallVec<[Lambda<'db>; 1]>,
    /// The anonymous objects around the member, the innermost first.
    objects: SmallVec<[AnonymousObject<'db>; 1]>,
    /// The nearest function around the code of the member itself, unless only
    /// the declaring body has one.
    function: Option<EnclosingFunction<'db>>,
}

/// The body of a directly executed anonymous initializer and local writes
/// that must also end the caller's implications or value identities.
#[derive(Clone, Debug, PartialEq, Eq)]
struct InitializerPlacement<'db> {
    member: FunctionLoc<'db>,
    writes: Vec<InitializerWrite<'db>>,
}

/// A write of a captured place in an anonymous initializer.
#[derive(Clone, Debug, PartialEq, Eq)]
struct InitializerWrite<'db> {
    expr: ExprId<'db>,
    target: NarrowTarget<'db>,
    /// The lambdas of the initializer around the write.
    lambdas: SmallVec<[ExprId<'db>; 1]>,
}

impl<'db> InitializerPlacement<'db> {
    fn flow(&self, result: &InferenceResult<'db>) -> InitializerFlow<'db> {
        let mut flow = result.initializer_flow().cloned().unwrap_or_default();
        let mut cleared = flow.cleared.into_vec();
        for write in &self.writes {
            if write
                .lambdas
                .iter()
                .all(|&lambda| result.lambda_invocation(lambda).is_some())
                && result.compound_assign_operator(write.expr)
                    != Some(CompoundAssignOperator::Assign)
                && !cleared.contains(&write.target)
            {
                cleared.push(write.target.clone());
            }
        }
        flow.cleared = cleared.into_boxed_slice();
        flow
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
    fn of_result(result: &InferenceResult<'db>, expr: ExprId<'db>) -> Self {
        result
            .assignment_value_type(expr)
            .map_or(Self::Unknown, Self::Value)
    }

    fn value(self) -> Option<Type<'db>> {
        match self {
            Self::Value(ty) => Some(ty),
            Self::Deferred | Self::Unknown => None,
        }
    }
}

/// A source position in body-resolution order.
type Position = SmallVec<[(TextSize, Option<TextSize>); 2]>;

impl<'db> CapturedLocals<'db> {
    /// Whether the body has no closure writes or initializer transfers.
    pub fn is_empty(&self) -> bool {
        self.locals.is_empty() && self.initializers.is_empty()
    }

    /// Whether `binding` has any candidate write in the body (before
    /// filtering by `runs_in_place`).
    pub(crate) fn has_captures(&self, binding: BindingId<'db>) -> bool {
        self.locals.contains_key(&binding)
    }

    /// Whether some closure of the body that doesn't run in place, as
    /// `runs_in_place` judges each lambda of the declaring body, reassigns
    /// `binding`.
    pub fn reassigns(
        &self,
        binding: BindingId<'db>,
        runs_in_place: impl Fn(ExprId<'db>) -> bool,
    ) -> bool {
        let in_place = |lambda: Lambda<'db>| {
            if Some(lambda.0) == self.owner {
                runs_in_place(lambda.1)
            } else {
                self.in_place.contains(&lambda)
            }
        };
        self.locals.get(&binding).is_some_and(|local| {
            local
                .writes
                .iter()
                .any(|write| write.closure.entered(&in_place).is_some())
        })
    }

    /// The lambdas of `body` that own `scopes`.
    fn lambdas_in(
        &self,
        body: FunctionLoc<'db>,
        scopes: impl Iterator<Item = ScopeIdx<'db>>,
    ) -> SmallVec<[LambdaSite<'db>; 2]> {
        scopes
            .filter_map(|scope| self.lambdas.get(&(body, scope)).copied())
            .collect()
    }

    /// The objects of `body` with supertype arguments that hold `at`.
    fn creations_around(
        &self,
        body: FunctionLoc<'db>,
        at: TextSize,
    ) -> impl Iterator<Item = &Creation<'db>> {
        (self.creations.get(&body).into_iter().flatten())
            .filter(move |creation| creation.args.contains_inclusive(at))
    }

    /// The source position in body-resolution order. Delayed arguments of
    /// one call share an anchor and are ordered by their written starts.
    fn position(&self, at: TextSize) -> Position {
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
        use salsa::plumbing::AsId;

        let mut members = FxHashSet::default();
        for member in self.writes_by_body.keys().copied().chain(
            self.initializers
                .values()
                .map(|initializer| initializer.member),
        ) {
            members.extend(
                std::iter::successors(Some(member), |&member| {
                    vlie_name_resolution::capture_site(db, member).map(|site| site.owner)
                })
                .take_while(|&member| self.owner != Some(member)),
            );
        }
        let mut members: Vec<_> = members.into_iter().collect();
        members.sort_by_cached_key(|&member| {
            let body = vlie_hir_queries::function_body(db, member);
            let start = body.body.body_expr.map_or_else(TextSize::default, |expr| {
                body.source_map.expr_range_in_body(expr).start()
            });
            let offset = self
                .members
                .get(&member)
                .map_or_else(TextSize::default, |placement| placement.offset);
            (self.position(start + offset), member.as_id())
        });
        members
    }

    /// Replace the types of the writes performed by a member after its
    /// lexical capture facts have been checked.
    pub fn update_member_types(
        &mut self,
        owner: FunctionLoc<'db>,
        result: &InferenceResult<'db>,
    ) -> bool {
        let mut changed = self.classify_lambdas(owner, result);
        for &expr in self.writes_by_body.get(&owner).into_iter().flatten() {
            let next = Stored::of_result(result, expr);
            changed |= self.stored.insert((owner, expr), next) != Some(next);
        }
        for (&class, initializer) in &self.initializers {
            if initializer.member == owner {
                self.initializer_flows
                    .insert(class, initializer.flow(result));
            }
        }
        changed
    }

    /// Flow projected from an anonymous object's initializer at creation.
    pub fn initializer_flow(&self, class: InnerClass) -> Option<InitializerFlow<'db>> {
        let initializer = self.initializers.get(&class)?;
        Some(
            self.initializer_flows
                .get(&class)
                .cloned()
                .unwrap_or_else(|| initializer.flow(&InferenceResult::empty())),
        )
    }

    /// Grounded capture values to publish with the declaring body's result.
    pub fn value_types(&self) -> CaptureValueSnapshot<'db> {
        use salsa::plumbing::AsId;
        let mut values: Vec<_> = self
            .stored
            .iter()
            .filter_map(|(&(owner, expr), &stored)| Some((owner, expr, stored.value()?)))
            .collect();
        values
            .sort_unstable_by_key(|&(owner, expr, _)| (owner.as_id(), expr.into_raw().into_u32()));
        values.into_boxed_slice()
    }

    /// Grounded captured mutable locals and their closure/member writes in
    /// deterministic binding and site order, for `crate::BodyLoweringFacts`.
    pub(crate) fn entries_for_lowering(&self) -> Box<[crate::state::CapturedMutableLocal<'db>]> {
        use crate::state::{CapturedMutableLocal, CapturedWrite};
        use salsa::plumbing::AsId;

        let mut entries: Vec<_> = self
            .locals
            .iter()
            .filter_map(|(&binding, local)| {
                let mut writes: Vec<_> = local
                    .writes
                    .iter()
                    .filter(|write| write.closure.captures())
                    .map(|write| CapturedWrite {
                        body: write.site.0,
                        expr: write.site.1,
                        value_type: self
                            .stored
                            .get(&write.site)
                            .and_then(|&stored| stored.value()),
                    })
                    .collect();
                writes.sort_unstable_by_key(|w| (w.body.as_id(), w.expr.into_raw().into_u32()));
                (!writes.is_empty()).then(|| CapturedMutableLocal {
                    binding,
                    writes: writes.into_boxed_slice(),
                })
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
            let value = stored.value();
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
    pub fn load_snapshot(&mut self, db: &'db dyn Db, result: &InferenceResult<'db>) {
        self.stored
            .values_mut()
            .for_each(|stored| *stored = Stored::Unknown);
        for &(owner, expr, ty) in result.capture_value_types() {
            self.record_type(owner, expr, Some(ty));
        }
        for body in self.classified_bodies() {
            if Some(body) == self.owner {
                self.classify_lambdas(body, result);
            } else {
                self.classify_lambdas(body, &first_stage_inference(db, body));
            }
        }
    }

    /// Fill the capture sites from first-stage inference, `types` for the
    /// declaring body. Since first-stage member inference reads only
    /// first-stage enclosing inference, no query in that graph can reach the
    /// completing pass.
    pub fn load_types(&mut self, db: &'db dyn Db, types: &InferenceResult<'db>) {
        let mut bodies = self.classified_bodies();
        bodies.extend(self.writes_by_body.keys().copied());
        bodies.extend(
            self.initializers
                .values()
                .map(|initializer| initializer.member),
        );
        for body in bodies {
            if Some(body) == self.owner {
                self.update_member_types(body, types);
            } else {
                self.update_member_types(body, &first_stage_inference(db, body));
            }
        }
    }

    /// The declaring body, and the member bodies with a lambda that decides
    /// whether a write or a class is deferred.
    fn classified_bodies(&self) -> FxHashSet<FunctionLoc<'db>> {
        let writes = self
            .locals
            .values()
            .flat_map(|local| &local.writes)
            .filter(|write| write.closure.deferred.is_none())
            .flat_map(|write| write.closure.lambdas.iter().map(|&((body, _), _)| body));
        let classes = self
            .members
            .values()
            .filter(|member| !member.deferred)
            .flat_map(|member| member.lambdas.iter().map(|&(body, _)| body));
        writes.chain(classes).chain(self.owner).collect()
    }

    /// Record which lambdas of `body` run in place. Whether that changes the
    /// relation.
    fn classify_lambdas(&mut self, body: FunctionLoc<'db>, result: &InferenceResult<'db>) -> bool {
        let mut changed = false;
        for &LambdaSite { lambda, .. } in self.lambdas.values() {
            if lambda.0 == body {
                changed |= if result.lambda_invocation(lambda.1).is_some() {
                    self.in_place.insert(lambda)
                } else {
                    self.in_place.remove(&lambda)
                };
            }
        }
        changed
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

    fn record(
        &mut self,
        binding: BindingId<'db>,
        declared_in: ScopeIdx<'db>,
        write: CandidateWrite<'db>,
    ) {
        let (body, expr) = write.site;
        self.writes_by_body.entry(body).or_default().push(expr);
        let stored = if Some(body) == self.owner {
            Stored::Unknown
        } else {
            Stored::Deferred
        };
        self.stored.insert(write.site, stored);
        self.locals
            .entry(binding)
            .or_insert_with(|| WrittenLocal {
                declared_in,
                writes: Vec::new(),
            })
            .writes
            .push(write);
    }
}

/// Completed capture relation, shared by all members of a declaring body.
// SAFETY: `ExprId`, `BindingId`, and `ScopeIdx` contain foreign
// `la_arena::Idx<T>` indices, each a u32 with a phantom marker and no
// borrow. The remaining fields contain owned collections and interned
// handles (`FunctionLoc` and `Type`).
#[salsa::tracked(
    cycle_initial = capture_relation_initial,
    returns(clone),
    unsafe(non_salsa_values)
)]
pub fn completed_capture_relation<'db>(
    db: &'db dyn Db,
    owner: FunctionLoc<'db>,
) -> Arc<CapturedLocals<'db>> {
    let result = completed_lexical_ancestor(db, owner);
    let mut captures =
        compute_captured_mutated_locals(db, owner, &vlie_hir_queries::function_body(db, owner));
    captures.load_snapshot(db, &result);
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

/// The expression of `bwsm` that creates its anonymous class `index`.
fn creation_of<'db>(bwsm: &BodyWithSourceMap<'db>, index: u32) -> Option<ExprId<'db>> {
    let class = bwsm.body.anonymous_classes.get(index as usize)?;
    let site = class.declaration_site.as_ref()?;
    bwsm.source_map.expr_for_source(site).copied()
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

/// `target` without the annotations around it.
pub(super) fn unwrapped_target<'db>(
    body: &vlie_hir_queries::Body<'db>,
    mut target: ExprId<'db>,
) -> ExprId<'db> {
    while let Expr::Annotated { expr, .. } = &body.exprs[target] {
        target = *expr;
    }
    target
}

/// The place an assignment or an update writes.
pub(super) fn written_target<'db>(expr: &Expr<'db>) -> Option<ExprId<'db>> {
    match expr {
        Expr::Assign { target, .. } | Expr::CompoundAssign { target, .. } => Some(*target),
        _ => stepped_target(expr),
    }
}

/// The place an increment or a decrement updates.
fn stepped_target<'db>(expr: &Expr<'db>) -> Option<ExprId<'db>> {
    match expr {
        Expr::PreIncrement { target }
        | Expr::PreDecrement { target }
        | Expr::PostIncrement { target }
        | Expr::PostDecrement { target } => Some(*target),
        _ => None,
    }
}
