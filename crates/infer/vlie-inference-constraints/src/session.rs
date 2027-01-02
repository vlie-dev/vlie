// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The state of one inference session: its variables, the bounds and
//! constraints still waiting, and the graph the bounds draw between the
//! variables.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_salsa::Db;
use vlie_type_model::{InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind};

use super::{Bound, BoundKind, BoundSource, Constraint, ForkPoint, VarBounds};

/// One inference variable owned by a session.
#[derive(Clone, Debug)]
pub struct InferVar<'db> {
    pub id: InferVarId,
    pub flavour: InferVarFlavour,
    /// Bounds accumulated so far.
    pub bounds: VarBounds<'db>,
    /// Set once the variable is fixed.
    pub instantiation: Option<Type<'db>>,
    /// The `throws α` bound of JLS 18.1.3: the variable stands for a type
    /// parameter the callee's `throws` clause names.
    pub throws: bool,
    /// Kotlin `reified`: the variable stands for a `reified` type parameter
    /// of an `inline` function, which K2's `VariableFixationFinder` prioritizes
    /// when choosing the next variable to fix.
    pub reified: bool,
    /// Kotlin `@kotlin.internal.OnlyInputTypes`: the inferred solution must
    /// match one of the proper input types rather than widening to an
    /// unrelated common supertype.
    pub only_input_types: bool,
    /// The capture bound `G<.., α, ..> = capture(G<.., A, ..>)` of JLS
    /// 18.1.3, when the variable stands for a wildcard argument `A`.
    pub capture: Option<CaptureOf<'db>>,
}

/// What a capture bound says about one of its variables: the wildcard it
/// captures, as the `index`-th argument of `owner`, and the declared bound of
/// that type parameter, `Object` where it declares none. `declared` is `None`
/// for a bound that cannot be read. A substituted bound may name a session
/// variable.
#[derive(Clone, Debug)]
pub struct CaptureOf<'db> {
    pub owner: vlie_salsa::TypeId<'db>,
    pub index: u16,
    pub wildcard: TypeArg<'db>,
    pub declared: Option<Type<'db>>,
    /// First variable allocated by this capture conversion, absent for an
    /// independently registered capture.
    pub group: Option<InferVarId>,
}

impl<'db> InferVar<'db> {
    fn new(id: InferVarId, flavour: InferVarFlavour) -> Self {
        Self {
            id,
            flavour,
            bounds: VarBounds::default(),
            instantiation: None,
            throws: false,
            reified: false,
            only_input_types: false,
            capture: None,
        }
    }
}

/// The constraints of one lambda or method reference whose reduction waits
/// for its input variables (JLS 18.5.2.2).
#[derive(Clone)]
pub(crate) struct Stuck<'db> {
    pub(crate) owner: u32,
    pub(crate) inputs: Vec<InferVarId>,
    pub(crate) outputs: Vec<InferVarId>,
    pub(crate) constraints: Vec<Constraint<'db>>,
}

/// A checkpoint of the append-only pending storage of a body session.
#[derive(Copy, Clone)]
pub struct PendingCheckpoint {
    variables: usize,
    bounds: usize,
}

/// The variables, bounds and postponed atoms of one invocation.
///
/// A nested invocation in argument position joins its **parent** session rather
/// than opening its own — that is what §18.5.2 requires, and the absence of it
/// is why the structural matcher needed hand-written guards to decide when a
/// nested call may resolve on its own.
///
/// A session is cloned only to try a resolution on a copy of the bound set
/// (JLS 18.4's second method, 18.5.2.1's eager resolution); it never leaves
/// the query that made it.
#[derive(Clone)]
pub struct InferenceSession<'db> {
    pub(crate) vars: Vec<InferVar<'db>>,
    pub(crate) index_of: FxHashMap<InferVarId, usize>,
    /// Stable postponed call variables and their identities in this trial.
    postponed_aliases: FxHashMap<InferVarId, InferVarId>,
    /// Pending incorporation work — javac's `IncorporationAction` queue.
    pub(crate) queue: Vec<(InferVarId, Bound<'db>)>,
    /// Memo of queued `(variable, kind, type, attribution_class)` bounds so
    /// incorporation cannot redo the same work while still keeping
    /// `DeclaredBound`, `IncorporatedFromDeclaredBound`, and call-site bounds
    /// distinct.
    pub(crate) seen: FxHashSet<(InferVarId, BoundKind, Type<'db>, u8)>,
    /// A `false` bound was derived — no consistent instantiation exists.
    pub inconsistent: bool,
    /// The first constraint that reduced to `false`, when one did — what an
    /// inconsistency is attributed to: a declared bound (J10003 / K10005) or
    /// the call's own arguments and target (J10002 / K10004). `None` for an
    /// inconsistency found by resolution instead.
    pub failure: Option<Constraint<'db>>,
    /// Distinct inference variables proven to violate at least one of their
    /// concrete resolved declared upper bounds (at most once per variable,
    /// `REQ-6055`).
    pub declared_bound_violations: Vec<InferVarId>,
    /// Variables an `Applicability` solve gave up on: no step set resolved
    /// them, and they are left for the enclosing call. The scheduler must not
    /// offer them again, or the solve loop never ends.
    pub(crate) left_open: FxHashSet<InferVarId>,
    /// The constraints of lambdas and method references waiting for their
    /// input variables (javac's `STUCK` edges).
    pub(crate) stuck: Vec<Stuck<'db>>,
    /// The source of a released constraint that itself failed reduction in
    /// a consistent system: that argument fails its parameter.
    pub stuck_failure: Option<BoundSource>,
    /// A capture variable took a bound that its wildcard or its declared
    /// bound rules out (JLS 18.3.2): the capture can't stand for the type the
    /// bound names.
    pub capture_failed: bool,
    next_raw_id: u32,
    next_capture_slot: u32,
    /// Whether a `?` argument reduces as its capture against a `? extends T`
    /// parameter. Set only when the session decides applicability.
    pub capture_star_arguments: bool,
    /// Whether `α?` differs from `α` in a bound, as in Kotlin. Java's
    /// nullness marks take no part in solving; substitution keeps them.
    pub nullable_occurrences: bool,
    /// Whether the session compares two methods' declared parameter types
    /// (JLS 18.5.4), whose wildcards no capture replaced, so a wildcard
    /// argument on the left is contained by no type on the right
    /// (JLS 18.2.3).
    pub uncaptured_wildcards: bool,
    /// The class view the inferred code reads its library classes through,
    /// which every subtype check of a reduction takes (ADR-0620).
    pub view: vlie_declaration_index::ClassViewKey<'db>,
    /// Pending fork points recorded by constraint reduction (K2
    /// `ForkPointData`). Resolved before fixation in `Full`,
    /// `UntilFirstLambda`, and `PclaPostponedCall`; probed for satisfiability
    /// without committing in `Partial`.
    pub(crate) fork_points: Vec<ForkPoint<'db>>,
    /// The call's return type with placeholders substituted to this session's
    /// variables, read by K2's `Partial` completion mode to keep return-type
    /// variables open for an enclosing call.
    return_type: Option<Type<'db>>,
    /// Variables that occur only in postponed callback return positions (and
    /// not in any callback input position), held open in K2's
    /// `UntilFirstLambda` mode unless bounded from below, by equality, or by a
    /// function upper bound.
    pub(crate) postponed_outputs: FxHashSet<InferVarId>,
    /// Incorporation didn't reach a fixpoint within its step limit. A fixpoint
    /// over a finite set of bounds that never settles is a defect of the
    /// engine, so the session gives no answer and the call reports an internal
    /// error.
    pub unsettled: bool,
    /// Opaque invocation owner ID (`0` for the outer invocation, `1..` for
    /// joined nested invocations) attributed to any unchecked conversion
    /// encountered while reducing or incorporating constraints.
    pub current_owner: u32,
    /// Invocation owner IDs whose constraints required a Java unchecked
    /// conversion to a non-reifiable target while [`Self::track_unchecked`]
    /// was active (JLS §18.2.2, §18.5.2.1).
    pub(crate) unchecked_owners: FxHashSet<u32>,
    /// Whether unchecked conversions encountered during reduction/incorporation
    /// record [`Self::current_owner`] in `unchecked_owners`. Cleared
    /// while incorporating a return target so target-only unchecked conversion
    /// (`List<String> a = id(raw)`) does not mark the invocation unchecked.
    pub track_unchecked: bool,
    /// Whether any ground equality bound has been incorporated in this session,
    /// allowing `substitute_equalities` to skip rewriting when none exist.
    pub(crate) has_ground_equality: bool,
}

/// Attribution class separating declared bounds, bounds incorporated from
/// declared bounds, and direct call-site bounds inside `InferenceSession::seen`.
pub(crate) fn bound_source_class(source: BoundSource) -> u8 {
    match source {
        BoundSource::DeclaredBound => 0,
        BoundSource::IncorporatedFromDeclaredBound => 1,
        BoundSource::Argument(_)
        | BoundSource::ExpectedType
        | BoundSource::Receiver
        | BoundSource::BuilderBody(_)
        | BoundSource::Explicit
        | BoundSource::Incorporated => 2,
    }
}

impl<'db> InferenceSession<'db> {
    pub fn new(view: vlie_declaration_index::ClassViewKey<'db>) -> Self {
        Self {
            view,
            vars: Vec::new(),
            index_of: FxHashMap::default(),
            postponed_aliases: FxHashMap::default(),
            queue: Vec::new(),
            seen: FxHashSet::default(),
            inconsistent: false,
            failure: None,
            declared_bound_violations: Vec::new(),
            left_open: FxHashSet::default(),
            stuck: Vec::new(),
            stuck_failure: None,
            capture_failed: false,
            next_raw_id: 0,
            next_capture_slot: 0,
            capture_star_arguments: false,
            nullable_occurrences: false,
            uncaptured_wildcards: false,
            fork_points: Vec::new(),
            return_type: None,
            postponed_outputs: FxHashSet::default(),
            unsettled: false,
            current_owner: 0,
            unchecked_owners: FxHashSet::default(),
            track_unchecked: true,
            has_ground_equality: false,
        }
    }

    /// Whether invocation owner `owner` (`0` for the outer invocation) required
    /// a Java unchecked conversion during reduction or incorporation.
    pub fn is_unchecked(&self, owner: u32) -> bool {
        self.unchecked_owners.contains(&owner)
    }

    /// Whether the outer invocation (`owner == 0`) required a Java unchecked
    /// conversion during reduction or incorporation.
    pub fn unchecked_conversion(&self) -> bool {
        self.is_unchecked(0)
    }

    /// Mint a fresh inference variable.
    pub fn new_var(&mut self, flavour: InferVarFlavour) -> InferVarId {
        while self
            .index_of
            .contains_key(&InferVarId::new(self.next_raw_id))
        {
            self.next_raw_id += 1;
        }
        let id = InferVarId::new(self.next_raw_id);
        self.next_raw_id += 1;
        self.register_var(id, flavour);
        id
    }

    /// Register a variable whose identity outlives this inference session.
    /// Its stable identity lets a postponed body join a candidate's system.
    pub fn register_var(&mut self, id: InferVarId, flavour: InferVarFlavour) {
        if self.index_of.contains_key(&id) {
            return;
        }
        self.index_of.insert(id, self.vars.len());
        self.vars.push(InferVar::new(id, flavour));
    }

    /// Allocate or recover the candidate's variable for an open body variable.
    pub fn postponed_alias(&mut self, external: InferVarId) -> InferVarId {
        if let Some(&id) = self.postponed_aliases.get(&external) {
            return id;
        }
        let local = self.new_var(InferVarFlavour::Invocation);
        self.postponed_aliases.insert(external, local);
        local
    }

    /// Look up the candidate's variable without allocating a new one.
    pub fn known_postponed_alias(&self, external: InferVarId) -> Option<InferVarId> {
        self.postponed_aliases.get(&external).copied()
    }

    /// Stable identities of the body variables participating in this trial.
    pub fn postponed_aliases(&self) -> impl Iterator<Item = (InferVarId, InferVarId)> + '_ {
        self.postponed_aliases
            .iter()
            .map(|(&external, &local)| (external, local))
    }

    pub fn var(&self, id: InferVarId) -> Option<&InferVar<'db>> {
        self.index_of.get(&id).map(|i| &self.vars[*i])
    }

    /// Whether `id` is one of this session's variables and not fixed yet.
    pub(crate) fn is_open(&self, id: InferVarId) -> bool {
        self.var(id).is_some_and(|v| v.instantiation.is_none())
    }

    pub(crate) fn var_mut(&mut self, id: InferVarId) -> Option<&mut InferVar<'db>> {
        let i = *self.index_of.get(&id)?;
        Some(&mut self.vars[i])
    }

    /// Records the `throws α` bound on `id` (JLS 18.1.3).
    pub fn mark_throws(&mut self, id: InferVarId) {
        if let Some(var) = self.var_mut(id) {
            var.throws = true;
        }
    }

    /// Marks `id` as standing for a Kotlin `reified` type parameter.
    pub fn mark_reified(&mut self, id: InferVarId) {
        if let Some(var) = self.var_mut(id) {
            var.reified = true;
        }
    }

    /// Marks `id` as carrying `@kotlin.internal.OnlyInputTypes`.
    pub fn mark_only_input_types(&mut self, id: InferVarId) {
        if let Some(var) = self.var_mut(id) {
            var.only_input_types = true;
        }
    }

    /// Records the capture bound on `id` (JLS 18.1.3).
    pub fn mark_captured(&mut self, id: InferVarId, capture: CaptureOf<'db>) {
        if let Some(var) = self.var_mut(id) {
            var.capture = Some(capture);
        }
    }

    /// Sets the call's return type (with this session's variables) for K2's
    /// `Partial` completion mode.
    pub fn set_return_type(&mut self, ty: Type<'db>) {
        self.return_type = Some(ty);
    }

    /// Marks `id` as a postponed callback output-only variable for K2's
    /// `UntilFirstLambda` completion mode.
    pub fn mark_postponed_output(&mut self, id: InferVarId) {
        self.postponed_outputs.insert(id);
    }

    /// Whether the session still holds unconsumed incorporation bounds, stuck
    /// deferred constraints, or pending fork points.
    pub fn has_pending_work(&self) -> bool {
        !self.queue.is_empty() || !self.stuck.is_empty() || !self.fork_points.is_empty()
    }

    /// Allocates a deterministic, session-unique [`vlie_type_model::CaptureSite`]
    /// for a joined nested invocation's argument capture.
    pub fn next_joined_capture_site(&mut self) -> vlie_type_model::CaptureSite {
        let slot = self.next_capture_slot;
        self.next_capture_slot = self.next_capture_slot.saturating_add(1);
        vlie_type_model::CaptureSite::JoinedArgument(slot)
    }

    /// Records that `id` violated a concrete resolved declared upper bound,
    /// preserving deduplicated insertion order (`REQ-6055`).
    pub fn record_declared_bound_violation(&mut self, id: InferVarId) {
        if !self.declared_bound_violations.contains(&id) {
            self.declared_bound_violations.push(id);
        }
    }

    /// Any still-queued bounds targeting `id` that incorporation has not yet
    /// drained.
    pub fn queued_bounds_for(&self, id: InferVarId) -> impl Iterator<Item = Bound<'db>> + '_ {
        self.queue
            .iter()
            .filter(move |(var_id, _)| *var_id == id)
            .map(|(_, bound)| *bound)
    }

    /// Pending constraints of a session, in insertion order. A body can
    /// contribute these constraints to a candidate before incorporation.
    pub fn pending_bounds(&self) -> impl Iterator<Item = (InferVarId, Bound<'db>)> + '_ {
        self.queue.iter().copied()
    }

    /// Snapshot a body session before appending variables and pending bounds.
    pub fn pending_checkpoint(&self) -> PendingCheckpoint {
        PendingCheckpoint {
            variables: self.vars.len(),
            bounds: self.queue.len(),
        }
    }

    /// Undo appends to a pending body session. Its constraints are only
    /// incorporated in candidate copies, so existing variables are untouched.
    pub fn restore_pending(&mut self, checkpoint: PendingCheckpoint) {
        let bounds_start = checkpoint.bounds.min(self.queue.len());
        for (id, bound) in self.queue.drain(bounds_start..) {
            self.seen
                .remove(&(id, bound.kind, bound.ty, bound_source_class(bound.source)));
        }
        let vars_start = checkpoint.variables.min(self.vars.len());
        for var in self.vars.drain(vars_start..) {
            self.index_of.remove(&var.id);
        }
    }

    /// All inference variables belonging to this session in creation order.
    pub fn vars(&self) -> &[InferVar<'db>] {
        &self.vars
    }

    /// The variables still to be fixed: neither instantiated nor left open by
    /// an `Applicability` solve. What a scheduler chooses from.
    pub fn open_vars(&self) -> impl Iterator<Item = &InferVar<'db>> {
        self.vars
            .iter()
            .filter(|v| v.instantiation.is_none() && !self.left_open.contains(&v.id))
    }

    /// Build the type denoting variable `id`.
    pub fn var_type(&self, db: &'db dyn Db, id: InferVarId) -> Type<'db> {
        let flavour = self
            .var(id)
            .map(|v| v.flavour)
            .unwrap_or(InferVarFlavour::Invocation);
        Type::new(db, TypeKind::InferVar { id, flavour }, Nullability::NotNull)
    }

    /// The variable `t` denotes, if it is one of this session's.
    pub fn var_of(&self, db: &'db dyn Db, t: Type<'db>) -> Option<InferVarId> {
        match t.kind(db) {
            TypeKind::InferVar { id, .. }
                if self.index_of.contains_key(id)
                    && !(self.nullable_occurrences
                        && t.nullability(db) == Nullability::Nullable) =>
            {
                Some(*id)
            }
            _ => None,
        }
    }

    /// The variable `id` when `t` is `id?`, in a system that tells it from
    /// `id`.
    pub fn nullable_var_of(&self, db: &'db dyn Db, t: Type<'db>) -> Option<InferVarId> {
        match t.kind(db) {
            TypeKind::InferVar { id, .. }
                if self.nullable_occurrences && t.nullability(db) == Nullability::Nullable =>
            {
                self.index_of.contains_key(id).then_some(*id)
            }
            _ => None,
        }
    }

    /// The variable `t` denotes, if it is one of this session's, regardless of
    /// nullability (`α` or `α?`).
    pub fn any_var_of(&self, db: &'db dyn Db, t: Type<'db>) -> Option<InferVarId> {
        self.var_of(db, t).or_else(|| self.nullable_var_of(db, t))
    }

    /// Queue a bound for incorporation.
    pub fn push_bound(&mut self, id: InferVarId, bound: Bound<'db>) {
        let key = (id, bound.kind, bound.ty, bound_source_class(bound.source));
        if !self.seen.insert(key) {
            return; // javac's IncorporationBinaryOp memo — never redo a pair
        }
        self.queue.push((id, bound));
    }

    /// Drops each bound `keep` rejects from the variable that holds it.
    pub(crate) fn retain_bounds(
        &mut self,
        mut keep: impl FnMut(&Self, InferVarId, &Bound<'db>) -> bool,
    ) {
        for i in 0..self.vars.len() {
            let id = self.vars[i].id;
            let mut bounds = std::mem::take(&mut self.vars[i].bounds);
            for side in [&mut bounds.lower, &mut bounds.upper, &mut bounds.equal] {
                side.retain(|b| keep(self, id, b));
            }
            self.vars[i].bounds = bounds;
        }
    }

    /// Drops each variable from the `first`-th on that none of `roots`
    /// reaches through the bounds, with every bound, queued bound and stuck
    /// atom that names it, as javac's `InferenceContext.min` minimizes a
    /// nested invocation's context before it joins the enclosing one: a
    /// variable nothing the enclosing invocation sees reaches can't decide
    /// it. A bound reaches each variable its type names, an instantiation
    /// each one it names. When one of those variables is a capture
    /// variable, all are kept, as javac keeps a context holding one whole.
    pub fn minimize(&mut self, db: &'db dyn Db, first: usize, roots: &[InferVarId]) {
        let Some(candidates) = self.vars.get(first..) else {
            return;
        };
        if candidates.iter().any(|v| v.capture.is_some()) {
            return;
        }
        let mut reached: FxHashSet<InferVarId> = FxHashSet::default();
        let mut work: Vec<InferVarId> = roots.to_vec();
        while let Some(id) = work.pop() {
            if !reached.insert(id) {
                continue;
            }
            let Some(var) = self.var(id) else {
                continue;
            };
            for t in var.bounds.all().map(|b| b.ty).chain(var.instantiation) {
                work.extend(self.vars_in(db, t));
            }
        }
        let dropped: FxHashSet<InferVarId> = candidates
            .iter()
            .map(|v| v.id)
            .filter(|id| !reached.contains(id))
            .collect();
        if dropped.is_empty() {
            return;
        }
        let names_dropped = |sess: &Self, t: Type<'db>| {
            sess.vars_in(db, t)
                .into_iter()
                .any(|id| dropped.contains(&id))
        };
        self.retain_bounds(|sess, _, b| !names_dropped(sess, b.ty));
        let mut queue = std::mem::take(&mut self.queue);
        queue.retain(|(id, b)| !dropped.contains(id) && !names_dropped(self, b.ty));
        self.queue = queue;
        let constrains_dropped = |sess: &Self, c: &Constraint<'db>| {
            names_dropped(sess, c.lhs) || names_dropped(sess, c.rhs)
        };
        let mut stuck = std::mem::take(&mut self.stuck);
        stuck.retain(|s| {
            let mut vars = s.inputs.iter().chain(&s.outputs);
            !vars.any(|id| dropped.contains(id))
                && !s.constraints.iter().any(|c| constrains_dropped(self, c))
        });
        self.stuck = stuck;
        let mut fork_points = std::mem::take(&mut self.fork_points);
        fork_points.retain(|fork| {
            let mut constraints = std::iter::once(&fork.origin).chain(&fork.branches);
            !constraints.any(|c| constrains_dropped(self, c))
        });
        self.fork_points = fork_points;
        self.vars.retain(|v| !dropped.contains(&v.id));
        self.index_of = self
            .vars
            .iter()
            .enumerate()
            .map(|(i, v)| (v.id, i))
            .collect();
        self.left_open.retain(|id| !dropped.contains(id));
        self.postponed_outputs.retain(|id| !dropped.contains(id));
    }

    /// How many variables the session holds, so a caller can tell the ones
    /// it adds next apart ([`Self::minimize`]).
    pub fn var_count(&self) -> usize {
        self.vars.len()
    }

    /// Whether the slice of variables from `first` onward contains any
    /// variable not listed in `roots`.
    pub fn has_var_outside(&self, first: usize, roots: &[InferVarId]) -> bool {
        self.vars
            .get(first..)
            .is_some_and(|slice| slice.iter().any(|v| !roots.contains(&v.id)))
    }

    /// The variables each of `from` reaches through its bounds, itself
    /// included, by index into `from`: javac's inference-graph closure,
    /// which decides whether one deferred argument's output can influence
    /// another's input (JLS 18.5.2.2).
    pub fn reach(&self, db: &'db dyn Db, from: &[InferVarId]) -> Vec<Vec<usize>> {
        // If B = List<A>, a callback that produces B can determine A
        // through equality reduction. Include this reverse dependency when
        // ordering callbacks, before either variable defaults to Object.
        let mut dependents = FxHashMap::<_, Vec<_>>::default();
        for var in self.open_vars() {
            for bound in &var.bounds.equal {
                for input in self.vars_in(db, bound.ty) {
                    dependents.entry(input).or_default().push(var.id);
                }
            }
        }
        from.iter()
            .map(|&start| {
                let mut reached: FxHashSet<InferVarId> = FxHashSet::default();
                let mut work = vec![start];
                while let Some(id) = work.pop() {
                    if !reached.insert(id) {
                        continue;
                    }
                    if let Some(var) = self.var(id) {
                        if let Some(outputs) = dependents.get(&id) {
                            work.extend(outputs);
                        }
                        for b in var.bounds.all() {
                            work.extend(self.vars_in(db, b.ty));
                        }
                    }
                }
                from.iter()
                    .enumerate()
                    .filter(|(_, id)| reached.contains(id))
                    .map(|(i, _)| i)
                    .collect()
            })
            .collect()
    }

    /// The inputs the stuck atoms not yet reduced hold `output` behind.
    pub fn stuck_inputs_of(&self, output: InferVarId) -> Vec<InferVarId> {
        self.stuck
            .iter()
            .filter(|s| s.outputs.contains(&output))
            .flat_map(|s| s.inputs.iter().copied())
            .filter(|i| *i != output)
            .collect()
    }

    /// The edges between two open variables, in both directions, that the
    /// bounds of one naming the other draw.
    pub(crate) fn open_edges(&self, db: &'db dyn Db) -> FxHashMap<InferVarId, Vec<InferVarId>> {
        let mut edges: FxHashMap<InferVarId, Vec<InferVarId>> = FxHashMap::default();
        for var in self.vars.iter().filter(|v| v.instantiation.is_none()) {
            for bound in var.bounds.all() {
                for other in self.vars_in(db, bound.ty) {
                    if other != var.id && self.is_open(other) {
                        edges.entry(var.id).or_default().push(other);
                        edges.entry(other).or_default().push(var.id);
                    }
                }
            }
        }
        edges
    }

    /// The variables the call's return type names, and every open one they
    /// reach over [`Self::open_edges`], which K2's `Partial` completion mode
    /// leaves open for an enclosing call.
    pub(crate) fn return_type_related_vars(&self, db: &'db dyn Db) -> FxHashSet<InferVarId> {
        let Some(ret) = self.return_type else {
            return FxHashSet::default();
        };
        let edges = self.open_edges(db);
        let mut related = FxHashSet::default();
        let mut work = self.vars_in(db, self.substitute(db, ret));
        while let Some(id) = work.pop() {
            if related.insert(id)
                && let Some(next) = edges.get(&id)
            {
                work.extend(next);
            }
        }
        related
    }
}
