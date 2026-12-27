// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Constraint-based inference engine (JLS §18 / Kotlin K2), shared by both
//! languages.
//!
//! Specified by
//! `project/specs/SPC-0570-constraint-inference-engine.md`. The
//! structure follows the two reference implementations rather than the prose of
//! either language spec, because both compilers encode scheduling decisions
//! that the prose does not:
//!
//! - **javac** (`com/sun/tools/javac/comp/Infer.java`) drains a queue of typed
//!   `IncorporationAction`s driven by an `UndetVarListener`, memoizing repeated
//!   cross-checks, and chooses the next variable to solve with a Tarjan-SCC
//!   graph over `BOUND`/`STUCK` dependency edges under escalating step sets.
//! - **Kotlin K2** (`resolve/calls/inference/`) splits incorporation into a
//!   direct and a nested case, tracks `derivedFrom` provenance per constraint,
//!   and chooses the next variable by maximum `TypeVariableFixationReadiness`.
//!
//! This module owns what is genuinely common — variables, bounds with
//! provenance, the incorporation queue, and the solve loop — and delegates
//! reduction, scheduling, resolution and approximation to an
//! [`InferencePolicy`].
//!
//! Every generic call is solved here, through `crate::walk::solve`.

use rustc_hash::FxHashMap;
use vlie_salsa::Db;
use vlie_types::{InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind};

pub(crate) mod bounds;
pub(crate) mod constraints;
pub(crate) mod java;
pub(crate) mod kotlin;

pub(crate) use bounds::{Bound, BoundKind, BoundSource, VarBounds};

/// One inference variable owned by a session.
#[derive(Clone, Debug)]
pub(crate) struct InferVar<'db> {
    pub id: InferVarId,
    pub flavour: InferVarFlavour,
    /// Bounds accumulated so far.
    pub bounds: VarBounds<'db>,
    /// Set once the variable is fixed.
    pub instantiation: Option<Type<'db>>,
    /// The `throws α` bound of JLS 18.1.3: the variable stands for a type
    /// parameter the callee's `throws` clause names.
    pub throws: bool,
    /// The capture bound `G<.., α, ..> = capture(G<.., A, ..>)` of JLS
    /// 18.1.3, when the variable stands for a wildcard argument `A`.
    pub capture: Option<CaptureOf<'db>>,
}

/// What a capture bound says about one of its variables: the wildcard it
/// captures, as the `index`-th argument of `owner`, and the declared bound of
/// that type parameter when it names no other parameter of `owner`.
#[derive(Clone, Debug)]
pub(crate) struct CaptureOf<'db> {
    pub owner: vlie_salsa::TypeId<'db>,
    pub index: u16,
    pub wildcard: TypeArg<'db>,
    pub declared: Option<Type<'db>>,
}

impl<'db> InferVar<'db> {
    fn new(id: InferVarId, flavour: InferVarFlavour) -> Self {
        Self {
            id,
            flavour,
            bounds: VarBounds::default(),
            instantiation: None,
            throws: false,
            capture: None,
        }
    }
}

/// How a constraint relates its two sides, before reduction.
///
/// Mirrors javac's constraint formulas (§18.2) and K2's `ConstraintKind`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Rel {
    /// `S <: T`.
    Subtype,
    /// `S = T`.
    Equal,
    /// `S → T`: `S` is compatible with `T` in a loose invocation context
    /// (§18.2.2) — subtyping plus boxing and unboxing. The formula an argument
    /// forms with its parameter, and a return type with its target. Reduction
    /// rewrites it into `Subtype` or `Equal` before any bound is recorded, so
    /// it never appears on a bound.
    Compatible,
}

/// A not-yet-reduced constraint formula.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Constraint<'db> {
    pub lhs: Type<'db>,
    pub rhs: Type<'db>,
    pub rel: Rel,
    pub source: BoundSource,
}

/// Outcome of resolving one variable.
///
/// Resolution must be able to *fail*, not silently default: javac raises
/// `NoUniqueMinimalInstanceExists` / `NoUniqueMaximalInstanceExists` from its
/// `LOWER` / `UPPER` steps, and those states are exactly what `J10002`
/// reports.
#[derive(Clone, Debug)]
pub(crate) enum Resolution<'db> {
    Solved(Type<'db>),
    /// No bound of any kind applied at this step set — try a wider one.
    NoBound,
    /// The bounds are contradictory.
    Failed,
}

/// Which resolution steps may be applied in this round.
///
/// javac escalates `EQ` → `EQ_LOWER` → `EQ_LOWER_THROWS_UPPER_CAPTURED`
/// (`GraphInferenceSteps`), a compatibility ordering its own source attributes
/// to JLS SE 7 §15.12.2.7/8 rather than to JLS 8+.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum StepSet {
    Eq,
    EqLower,
    All,
}

impl StepSet {
    pub(crate) fn escalate(self) -> Option<Self> {
        match self {
            StepSet::Eq => Some(StepSet::EqLower),
            StepSet::EqLower => Some(StepSet::All),
            StepSet::All => None,
        }
    }
}

/// The language-specific half of inference.
///
/// Six hooks, not three: reading the two compilers showed that scheduling and
/// approximation are as language-specific as reduction, and carry more
/// accumulated bug-compatibility than the rules do.
pub(crate) trait InferencePolicy<'db> {
    /// §18.1.3 initial bound set / K2 initial constraints from declared bounds.
    fn initial_bounds(
        &self,
        db: &'db dyn Db,
        var: &InferVar<'db>,
        declared: &[Type<'db>],
    ) -> Vec<Bound<'db>>;

    /// §18.2 reduction / K2 `ConstraintInjector`: decompose one constraint into
    /// bounds. Returns `false` when the constraint is unsatisfiable.
    fn reduce(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        c: Constraint<'db>,
        out: &mut Vec<(InferVarId, Bound<'db>)>,
    ) -> bool;

    /// Which variable to fix next, and under which step set.
    ///
    /// javac: SCC over `BOUND`/`STUCK` edges plus step escalation.
    /// Kotlin: maximum `TypeVariableFixationReadiness`.
    /// Copied from each source, never re-derived.
    fn next_to_fix(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
    ) -> Option<(InferVarId, StepSet)>;

    /// §18.4 `InferenceStep::solve` / K2 `ResultTypeResolver::findResultType`.
    /// `sess` says which of `var`'s bounds are proper.
    fn resolve(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        var: &InferVar<'db>,
        steps: StepSet,
    ) -> Resolution<'db>;

    /// K2 approximates integer literal types always and captured types unless
    /// that yields a contradiction; Java approximates via capture / lub / glb.
    fn approximate(&self, db: &'db dyn Db, t: Type<'db>) -> Type<'db>;

    /// Whether a variable's proper upper bounds can all hold at once, checked
    /// each time one joins them. javac's incorporation fails a variable whose
    /// upper bounds have no greatest lower bound (`incompatible.upper.bounds`,
    /// its `CheckUpperBounds`); K2 reports no such case, so the default
    /// accepts every set.
    fn upper_bounds_compatible(
        &self,
        _db: &'db dyn Db,
        _view: vlie_def::ClassViewKey<'db>,
        _uppers: &[Type<'db>],
    ) -> bool {
        true
    }

    /// The equalities two upper bounds of one variable imply, `α <: S` and
    /// `α <: T` (JLS 18.3.1): for each generic class their common supertypes
    /// name, `Si = Ti` for each pair of type arguments of `G<S1..Sn>` and
    /// `G<T1..Tn>` that are both types. K2 has no such rule, so the default
    /// implies nothing.
    fn upper_bounds_imply(
        &self,
        _db: &'db dyn Db,
        _view: vlie_def::ClassViewKey<'db>,
        _a: Type<'db>,
        _b: Type<'db>,
    ) -> Vec<(Type<'db>, Type<'db>)> {
        Vec::new()
    }

    /// Invariant 1: `Error` for both languages. Java's §18.1.3 implicit
    /// `Object` is deliberately not adopted — a missing fact must not become a
    /// wrong fact.
    fn on_unresolved(&self, db: &'db dyn Db) -> Type<'db> {
        Type::new_error(db)
    }

    /// How much of JLS 18.3 incorporation applies beyond what every policy
    /// runs, the complementary pairs of one variable's bounds and the
    /// capture-bound rules. K2 keeps a bound on the variable its reduction
    /// gave it, so the default is [`Incorporation::PerVariable`].
    fn incorporation(&self) -> Incorporation {
        Incorporation::PerVariable
    }

    /// JLS 18.4's second method for `var`, tried when the instantiation its
    /// proper bounds give contradicts the bound set: the type `var` takes as
    /// a fresh type variable, or `None` when the policy has no such retry.
    /// K2 has none, so the default offers nothing.
    fn fresh_type_variable(
        &self,
        _db: &'db dyn Db,
        _sess: &InferenceSession<'db>,
        _var: &InferVar<'db>,
    ) -> Option<Type<'db>> {
        None
    }
}

/// Which incorporation rules a policy runs (JLS 18.3).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Incorporation {
    /// The complementary pairs of one variable's bounds (JLS 18.3.1) and the
    /// capture-bound rules (JLS 18.3.2), with a bound kept on the variable
    /// its reduction gave it: K2's incorporation.
    PerVariable,
    /// JLS 18.3 whole, as javac's `doIncorporation` runs it. Beyond
    /// [`Self::PerVariable`]: a bound `α <: β` between two variables is kept
    /// on both, as `β :> α` too (javac's `PropagateBounds`); an equality
    /// `α = U` with `U` proper is substituted into every bound that mentions
    /// `α` as soon as either arrives (JLS 18.3.1's last two rows); a bound
    /// equal to its own variable is dropped; a conflict found through a
    /// bound between two variables is the call's, not a declaration's, since
    /// such a bound relates two variables rather than bounding one (javac's
    /// `incompatible.bounds`, REQ-5849); and a queue that doesn't settle
    /// leaves the session unsettled rather than answering.
    Complete,
}

/// How much of the system a solve must complete.
///
/// Mirrors K2's `ConstraintSystemCompletionMode`, whose own source warns that
/// `PARTIAL` "can't be treated as a plain optimization, because it affects the
/// overload resolution in some cases". Java uses the `Applicability` and `Full`
/// shapes: §18.5.1 applicability and §18.5.2 invocation typing are precisely a
/// partial and a full completion of the same system.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum CompletionMode {
    /// Analyze every postponed atom; fix leftovers to the unresolved type.
    Full,
    /// Enough to decide applicability; do not pin variables related to the
    /// return type.
    Applicability,
}

/// The constraints of one lambda or method reference whose reduction waits
/// for its input variables (JLS 18.5.2.2).
#[derive(Clone)]
struct Stuck<'db> {
    inputs: Vec<InferVarId>,
    outputs: Vec<InferVarId>,
    constraints: Vec<Constraint<'db>>,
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
pub(crate) struct InferenceSession<'db> {
    vars: Vec<InferVar<'db>>,
    index_of: FxHashMap<InferVarId, usize>,
    /// Pending incorporation work — javac's `IncorporationAction` queue.
    queue: Vec<(InferVarId, Bound<'db>)>,
    /// Memo of cross-checked bound pairs, as javac's `IncorporationBinaryOp`
    /// does, so incorporation cannot redo the same work.
    seen: rustc_hash::FxHashSet<(InferVarId, BoundKind, Type<'db>)>,
    /// A `false` bound was derived — no consistent instantiation exists.
    pub inconsistent: bool,
    /// The first constraint that reduced to `false`, when one did — what an
    /// inconsistency is attributed to: a declared bound (J10003 / K10005) or
    /// the call's own arguments and target (J10002 / K10004). `None` for an
    /// inconsistency found by resolution instead.
    pub failure: Option<Constraint<'db>>,
    /// Variables an `Applicability` solve gave up on: no step set resolved
    /// them, and they are left for the enclosing call. The scheduler must not
    /// offer them again, or the solve loop never ends.
    left_open: rustc_hash::FxHashSet<InferVarId>,
    /// The constraints of lambdas and method references waiting for their
    /// input variables (javac's `STUCK` edges).
    stuck: Vec<Stuck<'db>>,
    /// The source of the stuck atom whose reduction made a consistent system
    /// inconsistent, when one did: that argument fails its parameter.
    pub stuck_failure: Option<BoundSource>,
    /// A capture variable took a bound its wildcard rules out (JLS 18.3.2):
    /// the capture can't stand for the type the bound names.
    pub capture_failed: bool,
    next_raw_id: u32,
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
    pub view: vlie_def::ClassViewKey<'db>,
    /// Complete incorporation (`Incorporation::Complete`) didn't reach a
    /// fixpoint within its step limit. A fixpoint over a finite set of
    /// bounds that never settles is a defect of the engine, so the session
    /// gives no answer and the call reports an internal error.
    pub unsettled: bool,
}

impl<'db> InferenceSession<'db> {
    pub(crate) fn new(view: vlie_def::ClassViewKey<'db>) -> Self {
        Self {
            view,
            vars: Vec::new(),
            index_of: FxHashMap::default(),
            queue: Vec::new(),
            seen: rustc_hash::FxHashSet::default(),
            inconsistent: false,
            failure: None,
            left_open: rustc_hash::FxHashSet::default(),
            stuck: Vec::new(),
            stuck_failure: None,
            capture_failed: false,
            next_raw_id: 0,
            capture_star_arguments: false,
            nullable_occurrences: false,
            uncaptured_wildcards: false,
            unsettled: false,
        }
    }

    /// Mint a fresh inference variable.
    pub(crate) fn new_var(&mut self, flavour: InferVarFlavour) -> InferVarId {
        let id = InferVarId::new(self.next_raw_id);
        self.next_raw_id += 1;
        self.index_of.insert(id, self.vars.len());
        self.vars.push(InferVar::new(id, flavour));
        id
    }

    pub(crate) fn var(&self, id: InferVarId) -> Option<&InferVar<'db>> {
        self.index_of.get(&id).map(|i| &self.vars[*i])
    }

    fn var_mut(&mut self, id: InferVarId) -> Option<&mut InferVar<'db>> {
        let i = *self.index_of.get(&id)?;
        Some(&mut self.vars[i])
    }

    /// Records the `throws α` bound on `id` (JLS 18.1.3).
    pub(crate) fn mark_throws(&mut self, id: InferVarId) {
        if let Some(var) = self.var_mut(id) {
            var.throws = true;
        }
    }

    /// Records the capture bound on `id` (JLS 18.1.3).
    pub(crate) fn mark_captured(&mut self, id: InferVarId, capture: CaptureOf<'db>) {
        if let Some(var) = self.var_mut(id) {
            var.capture = Some(capture);
        }
    }

    /// The variables still to be fixed: neither instantiated nor left open by
    /// an `Applicability` solve. What a scheduler chooses from.
    pub(crate) fn open_vars(&self) -> impl Iterator<Item = &InferVar<'db>> {
        self.vars
            .iter()
            .filter(|v| v.instantiation.is_none() && !self.left_open.contains(&v.id))
    }

    /// The variable `t` denotes, if it is one of this session's.
    pub(crate) fn var_of(&self, db: &'db dyn Db, t: Type<'db>) -> Option<InferVarId> {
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

    /// Whether `t` mentions `id` anywhere in its structure — javac's occurs
    /// check, and the test that makes a bound "non-ground".
    pub(crate) fn mentions(&self, db: &'db dyn Db, t: Type<'db>, id: InferVarId) -> bool {
        if !t.has_infer_var(db) {
            return false;
        }
        match t.kind(db) {
            TypeKind::InferVar { id: other, .. } => *other == id,
            TypeKind::Applied { args, .. } => args.iter().any(|a| match a {
                TypeArg::Invariant(x) | TypeArg::Covariant(x) | TypeArg::Contravariant(x) => {
                    self.mentions(db, *x, id)
                }
                TypeArg::Star => false,
            }),
            TypeKind::Array(elem) => self.mentions(db, *elem, id),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                receiver.is_some_and(|r| self.mentions(db, r, id))
                    || params.iter().any(|p| self.mentions(db, *p, id))
                    || self.mentions(db, *ret, id)
            }
            TypeKind::Intersection(parts) => parts.iter().any(|p| self.mentions(db, *p, id)),
            TypeKind::Captured { upper, lower, .. } => {
                self.mentions(db, *upper, id) || lower.is_some_and(|l| self.mentions(db, l, id))
            }
            _ => false,
        }
    }

    /// Whether `t` is *ground* — mentions no unfixed variable of this session.
    /// javac's `BoundFilter`; only ground bounds may be used to resolve.
    pub(crate) fn is_ground(&self, db: &'db dyn Db, t: Type<'db>) -> bool {
        !self
            .vars
            .iter()
            .any(|v| v.instantiation.is_none() && self.mentions(db, t, v.id))
    }

    /// Queue a bound for incorporation.
    pub(crate) fn push_bound(&mut self, id: InferVarId, bound: Bound<'db>) {
        let key = (id, bound.kind, bound.ty);
        if !self.seen.insert(key) {
            return; // javac's IncorporationBinaryOp memo — never redo a pair
        }
        self.queue.push((id, bound));
    }

    /// Reduce one constraint (§18.2) and queue the bounds it yields.
    ///
    /// The entry point for constraints that come from outside the bound set —
    /// an argument against its parameter, a return type against its target.
    /// `incorporate` only ever derives constraints from pairs of existing
    /// bounds, so without this a session could not be told anything in the
    /// first place.
    ///
    /// Returns `false`, and marks the session inconsistent, when the constraint
    /// is unsatisfiable.
    pub(crate) fn add_constraint(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        c: Constraint<'db>,
    ) -> bool {
        let mut derived = Vec::new();
        if !policy.reduce(db, self, c, &mut derived) {
            self.inconsistent = true;
            self.failure.get_or_insert(c);
            return false;
        }
        for (id, b) in derived {
            self.push_bound(id, b);
        }
        true
    }

    /// Drain the incorporation queue to a fixpoint.
    ///
    /// Deterministic in queue order rather than hash order (invariant 4): the
    /// corpus is already nondeterministic for unrelated reasons (#508) and
    /// inference must not add to it.
    ///
    /// The queue holds one kind of action, a bound just derived for a
    /// variable, and processing it runs every rule that bound triggers, in
    /// this order: the variable's proper upper bounds must still have a glb
    /// (javac's `CheckUpperBounds`); a capture variable's proper bound
    /// implies what JLS 18.3.2 says; the bound crossed with each bound the
    /// variable already carries implies JLS 18.3.1's complementary-pair
    /// constraint; and under [`Incorporation::Complete`] the bound is kept on
    /// the other variable it names and substitution runs (JLS 18.3.1). Each
    /// rule says what constraint holds, and the policy reduces it back into
    /// further bounds, queued in turn; that round trip through reduction —
    /// rather than recording a derived bound directly — is what keeps the
    /// language-specific subtyping rules in one place. The memo of queued
    /// bounds makes the closure the same whatever order the initial bounds
    /// arrived in.
    ///
    /// The queue is bounded. Under [`Incorporation::Complete`] a queue that
    /// hasn't settled within the bound marks the session unsettled, which the
    /// call reports as an internal error; K2's incorporation stops there and
    /// keeps what it has.
    pub(crate) fn incorporate(&mut self, db: &'db dyn Db, policy: &dyn InferencePolicy<'db>) {
        /// The most bounds one drain processes. Each step takes one queued
        /// bound, and `push_bound` queues each `(variable, kind, type)`
        /// triple once, so the step count is the number of distinct bounds
        /// the session derives: at most three kinds for each pair of a
        /// variable and a type the closure builds. Over the finite set of
        /// types a call's constraints name that is finite: ten variables
        /// over three hundred types allow at most 9,000 bounds. The count
        /// grows past any bound only when reduction or substitution keeps
        /// building new, larger types, as
        /// an F-bounded variable substituted into its own bound can, which
        /// never settles; the limit stops that loop. It is a guard, not a
        /// tuning, and the corpus has not been surveyed for the largest
        /// count a settling session reaches.
        const MAX_STEPS: usize = 100_000;
        let complete = policy.incorporation() == Incorporation::Complete;
        let mut steps = 0;
        // The variable's bounds before each step's bound, refilled every
        // step; one buffer serves the whole drain.
        let mut existing: Vec<Bound<'db>> = Vec::new();
        while let Some((id, bound)) = self.queue.pop() {
            steps += 1;
            if self.inconsistent || self.unsettled {
                break;
            }
            if steps > MAX_STEPS {
                if complete {
                    self.unsettled = true;
                    self.queue.clear();
                }
                break;
            }
            // javac's `UndetVar.addBound` drops a bound that is the variable
            // itself, which fixing a variable to another one's type can
            // leave behind (`β = α` rewritten after `α := β`).
            if complete && self.var_of(db, bound.ty) == Some(id) {
                continue;
            }
            existing.clear();
            match self.var(id) {
                Some(v) => existing.extend(v.bounds.all().copied()),
                None => continue,
            }
            if let Some(v) = self.var_mut(id) {
                v.bounds.push(bound);
            }
            if bound.kind == bounds::BoundKind::Upper && self.is_ground(db, bound.ty) {
                let uppers: Vec<Type<'db>> = self
                    .var(id)
                    .map(|v| {
                        v.bounds
                            .upper
                            .iter()
                            .filter(|b| self.is_ground(db, b.ty))
                            .map(|b| b.ty)
                            .collect()
                    })
                    .unwrap_or_default();
                if uppers.len() > 1 && !policy.upper_bounds_compatible(db, self.view, &uppers) {
                    self.inconsistent = true;
                    self.failure.get_or_insert(Constraint {
                        lhs: self.var_type(db, id),
                        rhs: bound.ty,
                        rel: Rel::Subtype,
                        source: bound.source,
                    });
                    break;
                }
            }
            // JLS 18.3.2: a proper bound on a variable of a capture bound.
            if let Some(capture) = self.var(id).and_then(|v| v.capture.clone())
                && self.is_ground(db, bound.ty)
            {
                let at = Constraint {
                    lhs: self.var_type(db, id),
                    rhs: bound.ty,
                    rel: Rel::Equal,
                    source: bound.source,
                };
                match bounds::capture_implied(db, &capture, &bound) {
                    bounds::CaptureImplied::False => {
                        self.inconsistent = true;
                        self.capture_failed = true;
                        self.failure.get_or_insert(at);
                        break;
                    }
                    bounds::CaptureImplied::Subtype(lhs, rhs) => {
                        let c = Constraint {
                            lhs,
                            rhs,
                            rel: Rel::Subtype,
                            source: bound.source,
                        };
                        if !self.add_constraint(db, policy, c) {
                            break;
                        }
                    }
                    bounds::CaptureImplied::Nothing => {}
                }
            }
            // Complementary pairs — K2 `directWithVariable`, javac
            // `CheckBounds`.
            for &other in &existing {
                let source = self.pair_source(db, complete, &bound, &other);
                if bound.kind == bounds::BoundKind::Upper && other.kind == bounds::BoundKind::Upper
                {
                    for (lhs, rhs) in policy.upper_bounds_imply(db, self.view, bound.ty, other.ty) {
                        let c = Constraint {
                            lhs,
                            rhs,
                            rel: Rel::Equal,
                            source,
                        };
                        if !self.add_constraint(db, policy, c) {
                            break;
                        }
                    }
                    if self.inconsistent {
                        break;
                    }
                }
                let Some(c) = bounds::implied_constraint(&bound, &other, source) else {
                    continue;
                };
                if !self.add_constraint(db, policy, c) {
                    break;
                }
            }
            if complete && !self.inconsistent {
                self.keep_on_both_sides(db, id, bound);
                self.substitute_equalities(db, policy, id, bound);
            }
        }
    }

    /// The source a constraint implied by the bounds `a` and `b` carries: a
    /// declared bound's when either is one, so a contradiction it leads to
    /// is the declaration's (J10003 / K10005), and an incorporated one's
    /// otherwise. Under complete incorporation a declared bound that is
    /// another variable, `U extends T`, relates two variables rather than
    /// bounding one, so a conflict through it is the call's (J10002, javac's
    /// `incompatible.bounds`, REQ-5849).
    fn pair_source(
        &self,
        db: &'db dyn Db,
        complete: bool,
        a: &Bound<'db>,
        b: &Bound<'db>,
    ) -> BoundSource {
        let declares = |x: &Bound<'db>| {
            x.source == BoundSource::DeclaredBound && !(complete && self.var_of(db, x.ty).is_some())
        };
        if declares(a) || declares(b) {
            BoundSource::DeclaredBound
        } else {
            BoundSource::Incorporated
        }
    }

    /// Records the bound `bound` of `id` on the other variable it is, when
    /// it is one: `α <: β` is also `β :> α`, and `α = β` also `β = α` (JLS
    /// 18.1.3, javac's `PropagateBounds`). With both sides held, the
    /// complementary pairs of each variable give the transitive bounds
    /// through it, and the dependency graph has the edge both ways. A
    /// capture variable takes no bound this way, as javac's captured
    /// variable takes none outside substitution, and JLS 18.3.2 relates it
    /// to types, not to variables.
    fn keep_on_both_sides(&mut self, db: &'db dyn Db, id: InferVarId, bound: Bound<'db>) {
        let Some(other) = self.var_of(db, bound.ty) else {
            return;
        };
        if other == id
            || self
                .var(other)
                .is_none_or(|v| v.instantiation.is_some() || v.capture.is_some())
        {
            return;
        }
        let kind = match bound.kind {
            bounds::BoundKind::Lower => bounds::BoundKind::Upper,
            bounds::BoundKind::Upper => bounds::BoundKind::Lower,
            bounds::BoundKind::Equal => bounds::BoundKind::Equal,
        };
        let ty = self.var_type(db, id);
        self.push_bound(
            other,
            Bound {
                kind,
                ty,
                source: bound.source,
            },
        );
    }

    /// JLS 18.3.1's substitution rows, `α = U` with `U` proper and a bound
    /// `S REL T` implying `S[α:=U] REL T[α:=U]`, run for `bound`, just added
    /// to `id`, from whichever side arrived last: when `bound` is such an
    /// equality, every open variable's bound that mentions `id` is rewritten;
    /// and each variable `bound` mentions that already has a proper equality
    /// is substituted into `bound`. The rewritten bound joins the original
    /// rather than replacing it, since `α` is not fixed yet.
    fn substitute_equalities(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        id: InferVarId,
        bound: Bound<'db>,
    ) {
        let proper_equality = |sess: &Self, v: InferVarId| -> Option<Bound<'db>> {
            sess.var(v)
                .filter(|v| v.instantiation.is_none())?
                .bounds
                .equal
                .iter()
                .find(|b| sess.is_ground(db, b.ty))
                .copied()
        };
        let mut work: Vec<(InferVarId, Bound<'db>, InferVarId, Bound<'db>)> = Vec::new();
        if bound.kind == bounds::BoundKind::Equal && self.is_ground(db, bound.ty) {
            for v in self.vars.iter().filter(|v| v.instantiation.is_none()) {
                for b in v.bounds.all().filter(|b| self.mentions(db, b.ty, id)) {
                    work.push((v.id, *b, id, bound));
                }
            }
        }
        for mentioned in self.vars_in(db, bound.ty) {
            if let Some(equality) = proper_equality(self, mentioned) {
                work.push((id, bound, mentioned, equality));
            }
        }
        for (var, b, replaced, equality) in work {
            let source = self.pair_source(db, true, &b, &equality);
            let ty = self.replace_var(db, b.ty, replaced, equality.ty);
            let this = if var == replaced {
                equality.ty
            } else {
                self.var_type(db, var)
            };
            let (lhs, rhs, rel) = match b.kind {
                bounds::BoundKind::Upper => (this, ty, Rel::Subtype),
                bounds::BoundKind::Lower => (ty, this, Rel::Subtype),
                bounds::BoundKind::Equal => (this, ty, Rel::Equal),
            };
            if !self.add_constraint(
                db,
                policy,
                Constraint {
                    lhs,
                    rhs,
                    rel,
                    source,
                },
            ) {
                return;
            }
        }
    }

    /// `t` with the variable `id` replaced by `with` wherever it occurs.
    fn replace_var(
        &self,
        db: &'db dyn Db,
        t: Type<'db>,
        id: InferVarId,
        with: Type<'db>,
    ) -> Type<'db> {
        if !self.mentions(db, t, id) {
            return t;
        }
        let replace = |x: Type<'db>| self.replace_var(db, x, id, with);
        let kind = match t.kind(db) {
            TypeKind::InferVar { .. } => return Self::occurrence(db, t, with),
            TypeKind::Applied { base, args, outer } => TypeKind::Applied {
                base: *base,
                args: args
                    .iter()
                    .map(|a| match a {
                        TypeArg::Invariant(x) => TypeArg::Invariant(replace(*x)),
                        TypeArg::Covariant(x) => TypeArg::Covariant(replace(*x)),
                        TypeArg::Contravariant(x) => TypeArg::Contravariant(replace(*x)),
                        TypeArg::Star => TypeArg::Star,
                    })
                    .collect(),
                outer: outer.map(replace),
            },
            TypeKind::Array(elem) => TypeKind::Array(replace(*elem)),
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            } => TypeKind::Function {
                receiver: receiver.map(replace),
                params: params.iter().map(|p| replace(*p)).collect(),
                ret: replace(*ret),
                suspend: *suspend,
            },
            TypeKind::Intersection(parts) => {
                TypeKind::Intersection(parts.iter().map(|p| replace(*p)).collect())
            }
            _ => return t,
        };
        Type::new(db, kind, t.nullability(db))
    }

    /// What `with` gives at the variable's occurrence `var`: `α?` makes it
    /// nullable, a platform `α!` makes it platform, and `α` keeps the
    /// nullability of `with`. The null type stays nullable.
    fn occurrence(db: &'db dyn Db, var: Type<'db>, with: Type<'db>) -> Type<'db> {
        match var.nullability(db) {
            Nullability::NotNull => with,
            Nullability::Nullable => with.or_null(db),
            Nullability::Unknown if matches!(with.kind(db), TypeKind::Never) => with,
            Nullability::Unknown => with.with_top_nullability(db, Nullability::Unknown),
        }
    }

    /// The variable `id` when `t` is `id?`, in a system that tells it from
    /// `id`.
    pub(crate) fn nullable_var_of(&self, db: &'db dyn Db, t: Type<'db>) -> Option<InferVarId> {
        match t.kind(db) {
            TypeKind::InferVar { id, .. }
                if self.nullable_occurrences && t.nullability(db) == Nullability::Nullable =>
            {
                self.index_of.contains_key(id).then_some(*id)
            }
            _ => None,
        }
    }

    /// Substitute every fixed variable into `t`.
    pub(crate) fn substitute(&self, db: &'db dyn Db, t: Type<'db>) -> Type<'db> {
        if !t.has_infer_var(db) {
            return t;
        }
        match t.kind(db) {
            TypeKind::InferVar { id, .. } => match self.var(*id).and_then(|v| v.instantiation) {
                Some(instantiation) => Self::occurrence(db, t, instantiation),
                None => t,
            },
            TypeKind::Applied { base, args, outer } => {
                let new_args: Box<[TypeArg<'db>]> = args
                    .iter()
                    .map(|a| match a {
                        TypeArg::Invariant(x) => TypeArg::Invariant(self.substitute(db, *x)),
                        TypeArg::Covariant(x) => TypeArg::Covariant(self.substitute(db, *x)),
                        TypeArg::Contravariant(x) => {
                            TypeArg::Contravariant(self.substitute(db, *x))
                        }
                        TypeArg::Star => TypeArg::Star,
                    })
                    .collect();
                Type::new(
                    db,
                    TypeKind::Applied {
                        base: *base,
                        args: new_args,
                        outer: outer.map(|o| self.substitute(db, o)),
                    },
                    t.nullability(db),
                )
            }
            TypeKind::Array(elem) => {
                let e = self.substitute(db, *elem);
                Type::new(db, TypeKind::Array(e), t.nullability(db))
            }
            _ => t,
        }
    }

    /// Fix `id` to `ty` and re-incorporate the consequences.
    pub(crate) fn fix(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        id: InferVarId,
        ty: Type<'db>,
    ) {
        if let Some(v) = self.var_mut(id) {
            v.instantiation = Some(ty);
        }
        // javac's `SubstBounds`: fixing a variable rewrites every bound that
        // mentioned it, which can expose new ground bounds elsewhere. The
        // rewritten bound replaces the old one (`UndetVar.substBounds`): the
        // old one mentions a fixed variable, so it reads as proper, and a
        // variable resolved from its lower bounds would take its lub with
        // the variable standing in for the instantiation, which every type
        // argument contains (`Set<S>` beside `PSet<Annot>` and `Set<Value>`).
        let pending: Vec<(InferVarId, Bound<'db>)> = self
            .vars
            .iter()
            .flat_map(|v| {
                let vid = v.id;
                v.bounds
                    .all()
                    .filter(|b| self.mentions(db, b.ty, id))
                    .map(move |b| {
                        (
                            vid,
                            Bound {
                                kind: b.kind,
                                ty: b.ty,
                                source: b.source,
                            },
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        for v in &mut self.vars {
            let stale = |b: &Bound<'db>| {
                pending
                    .iter()
                    .any(|(vid, p)| *vid == v.id && p.kind == b.kind && p.ty == b.ty)
            };
            v.bounds.lower.retain(|b| !stale(b));
            v.bounds.upper.retain(|b| !stale(b));
            v.bounds.equal.retain(|b| !stale(b));
        }
        for (vid, b) in pending {
            let substituted = Bound {
                kind: b.kind,
                ty: self.substitute(db, b.ty),
                source: b.source,
            };
            // The memo of incorporated pairs may hold the rewritten bound
            // already, from before another rewrite removed it as stale; the
            // variable must hold it again all the same, or `T :> Tuple2<α, β>`
            // rewritten twice leaves `T` with no lower bound at all.
            let held = self.var(vid).is_some_and(|v| {
                v.bounds
                    .all()
                    .any(|x| x.kind == substituted.kind && x.ty == substituted.ty)
            });
            if held {
                continue;
            }
            self.seen.insert((vid, substituted.kind, substituted.ty));
            self.queue.push((vid, substituted));
        }
        self.incorporate(db, policy);
    }

    /// Records the constraints of a lambda or method reference that is stuck
    /// on `inputs`, the variables its function type takes as parameters
    /// (javac's `STUCK` edges, JLS 18.5.2.2): they are reduced once every
    /// input is instantiated, and until then each of `outputs` depends on
    /// the inputs, so the scheduler resolves the inputs first. With no open
    /// input they are reduced at once.
    pub(crate) fn add_stuck(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        inputs: Vec<InferVarId>,
        outputs: Vec<InferVarId>,
        constraints: Vec<Constraint<'db>>,
    ) {
        let open: Vec<InferVarId> = inputs
            .into_iter()
            .filter(|i| self.var(*i).is_some_and(|v| v.instantiation.is_none()))
            .collect();
        if open.is_empty() {
            for c in constraints {
                self.add_constraint(db, policy, c);
            }
            return;
        }
        self.stuck.push(Stuck {
            inputs: open,
            outputs,
            constraints,
        });
    }

    /// Drops each variable from the `first`-th on that none of `roots`
    /// reaches through the bounds, with every bound, queued bound and stuck
    /// atom that names it, as javac's `InferenceContext.min` minimizes a
    /// nested invocation's context before it joins the enclosing one: a
    /// variable nothing the enclosing invocation sees reaches can't decide
    /// it. A bound reaches each variable its type names, an instantiation
    /// each one it names. When one of those variables is a capture
    /// variable, all are kept, as javac keeps a context holding one whole.
    pub(crate) fn minimize(&mut self, db: &'db dyn Db, first: usize, roots: &[InferVarId]) {
        let Some(candidates) = self.vars.get(first..) else {
            return;
        };
        if candidates.iter().any(|v| v.capture.is_some()) {
            return;
        }
        let mut reached: rustc_hash::FxHashSet<InferVarId> = rustc_hash::FxHashSet::default();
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
        let dropped: Vec<InferVarId> = candidates
            .iter()
            .map(|v| v.id)
            .filter(|id| !reached.contains(id))
            .collect();
        if dropped.is_empty() {
            return;
        }
        let names_dropped =
            |sess: &Self, t: Type<'db>| dropped.iter().any(|id| sess.mentions(db, t, *id));
        let kept_bounds: Vec<VarBounds<'db>> = self
            .vars
            .iter()
            .map(|v| VarBounds {
                lower: v
                    .bounds
                    .lower
                    .iter()
                    .filter(|b| !names_dropped(self, b.ty))
                    .copied()
                    .collect(),
                upper: v
                    .bounds
                    .upper
                    .iter()
                    .filter(|b| !names_dropped(self, b.ty))
                    .copied()
                    .collect(),
                equal: v
                    .bounds
                    .equal
                    .iter()
                    .filter(|b| !names_dropped(self, b.ty))
                    .copied()
                    .collect(),
            })
            .collect();
        for (v, bounds) in self.vars.iter_mut().zip(kept_bounds) {
            v.bounds = bounds;
        }
        let queue = std::mem::take(&mut self.queue);
        self.queue = queue
            .into_iter()
            .filter(|(id, b)| !dropped.contains(id) && !names_dropped(self, b.ty))
            .collect();
        let stuck = std::mem::take(&mut self.stuck);
        self.stuck = stuck
            .into_iter()
            .filter(|s| {
                !s.inputs
                    .iter()
                    .chain(&s.outputs)
                    .any(|id| dropped.contains(id))
                    && !s
                        .constraints
                        .iter()
                        .any(|c| names_dropped(self, c.lhs) || names_dropped(self, c.rhs))
            })
            .collect();
        self.vars.retain(|v| !dropped.contains(&v.id));
        self.index_of = self
            .vars
            .iter()
            .enumerate()
            .map(|(i, v)| (v.id, i))
            .collect();
        self.left_open.retain(|id| !dropped.contains(id));
    }

    /// How many variables the session holds, so a caller can tell the ones
    /// it adds next apart ([`Self::minimize`]).
    pub(crate) fn var_count(&self) -> usize {
        self.vars.len()
    }

    /// The variables each of `from` reaches through its bounds, itself
    /// included, by index into `from`: javac's inference-graph closure,
    /// which decides whether one deferred argument's output can influence
    /// another's input (JLS 18.5.2.2).
    pub(crate) fn reach(&self, db: &'db dyn Db, from: &[InferVarId]) -> Vec<Vec<usize>> {
        // If B = List<A>, a callback that produces B can determine A
        // through equality reduction. Include this reverse dependency when
        // ordering callbacks, before either variable defaults to Object.
        let mut dependents = rustc_hash::FxHashMap::<_, Vec<_>>::default();
        for var in self.open_vars() {
            for bound in &var.bounds.equal {
                for input in self.vars_in(db, bound.ty) {
                    dependents.entry(input).or_default().push(var.id);
                }
            }
        }
        from.iter()
            .map(|&start| {
                let mut reached: rustc_hash::FxHashSet<InferVarId> =
                    rustc_hash::FxHashSet::default();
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

    /// This session's variables `t` mentions.
    pub(crate) fn vars_in(&self, db: &'db dyn Db, t: Type<'db>) -> Vec<InferVarId> {
        self.vars
            .iter()
            .map(|v| v.id)
            .filter(|id| self.mentions(db, t, *id))
            .collect()
    }

    /// The inputs the stuck atoms not yet reduced hold `output` behind.
    pub(crate) fn stuck_inputs_of(&self, output: InferVarId) -> Vec<InferVarId> {
        self.stuck
            .iter()
            .filter(|s| s.outputs.contains(&output))
            .flat_map(|s| s.inputs.iter().copied())
            .filter(|i| *i != output)
            .collect()
    }

    /// Reduces each stuck atom whose inputs are all instantiated, or every
    /// one when `all`, and incorporates what they say. Whether any was.
    fn release_stuck(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        all: bool,
    ) -> bool {
        let (ready, waiting): (Vec<Stuck<'db>>, Vec<Stuck<'db>>) =
            std::mem::take(&mut self.stuck).into_iter().partition(|s| {
                all || s
                    .inputs
                    .iter()
                    .all(|i| self.var(*i).is_none_or(|v| v.instantiation.is_some()))
            });
        self.stuck = waiting;
        if ready.is_empty() {
            return false;
        }
        for atom in ready {
            let consistent = !self.inconsistent;
            let source = atom.constraints.first().map(|c| c.source);
            for c in atom.constraints {
                let c = Constraint {
                    lhs: self.substitute(db, c.lhs),
                    rhs: self.substitute(db, c.rhs),
                    ..c
                };
                self.add_constraint(db, policy, c);
            }
            self.incorporate(db, policy);
            // The argument whose own constraints a consistent system can't
            // meet doesn't fit its parameter: javac's argument mismatch.
            if consistent && self.inconsistent {
                self.stuck_failure = self.stuck_failure.or(source);
            }
        }
        true
    }

    pub(crate) fn solve(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        mode: CompletionMode,
    ) {
        self.incorporate(db, policy);
        loop {
            if self.unsettled {
                return;
            }
            self.release_stuck(db, policy, false);
            let Some((id, steps)) = policy.next_to_fix(db, self) else {
                // Nothing left to fix while an atom is still stuck: a cycle
                // of inputs, or inputs left open for the enclosing call. Its
                // constraints are reduced now, against what is known.
                if self.release_stuck(db, policy, true) {
                    continue;
                }
                break;
            };
            self.fix_next(db, policy, mode, id, steps);
            if self.vars.iter().all(|v| v.instantiation.is_some()) {
                self.release_stuck(db, policy, true);
                break;
            }
        }
    }

    /// Resolves the scheduled variable `id`, from the step set `steps` on.
    fn fix_next(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        mode: CompletionMode,
        id: InferVarId,
        mut steps: StepSet,
    ) {
        {
            loop {
                match policy.resolve(db, self, self.var(id).expect("scheduled var exists"), steps) {
                    Resolution::Solved(t) => {
                        let t = policy.approximate(db, t);
                        self.fix_or_retry_fresh(db, policy, id, t);
                        break;
                    }
                    Resolution::Failed => {
                        if !self.retry_fresh(db, policy, id) {
                            self.inconsistent = true;
                            let e = policy.on_unresolved(db);
                            self.fix(db, policy, id, e);
                        }
                        break;
                    }
                    // `Applicability` never takes the `UPPER` step: a variable
                    // bounded only from above is left to whoever completes the
                    // system — the enclosing call's target (§18.5.2).
                    Resolution::NoBound => match steps
                        .escalate()
                        .filter(|next| mode == CompletionMode::Full || *next < StepSet::All)
                    {
                        Some(next) => steps = next,
                        None => {
                            // No step set produced an answer. Under `Full` the
                            // variable becomes the unresolved type; under
                            // `Applicability` it is simply left open.
                            if mode == CompletionMode::Full {
                                let e = policy.on_unresolved(db);
                                self.fix(db, policy, id, e);
                            } else {
                                self.left_open.insert(id);
                            }
                            break;
                        }
                    },
                }
            }
        }
    }

    /// Fixes `id` to `t`, the instantiation its proper bounds give (JLS
    /// 18.4's first method). When that contradicts a consistent bound set,
    /// the variable is retried as a fresh type variable on a copy of the
    /// bound set taken before `t` was tried (the second method,
    /// [`Self::retry_fresh`]); when the retry fails too, the first attempt
    /// stands, so its contradiction is the one reported.
    fn fix_or_retry_fresh(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        id: InferVarId,
        t: Type<'db>,
    ) {
        let offers_fresh = self
            .var(id)
            .and_then(|v| policy.fresh_type_variable(db, self, v))
            .is_some_and(|fresh| fresh != t);
        if !offers_fresh || self.inconsistent {
            self.fix(db, policy, id, t);
            return;
        }
        let before = self.clone();
        self.fix(db, policy, id, t);
        if self.inconsistent {
            let mut retry = before;
            if retry.retry_fresh(db, policy, id) {
                *self = retry;
            }
        }
    }

    /// JLS 18.4's second method for `id`, as javac's
    /// `instantiateAsUninferredVars` applies it: `id` is fixed to the fresh
    /// type variable the policy gives, and the result kept when the bound
    /// set stays consistent. Whether it was; when it wasn't, the session is
    /// left as it was.
    fn retry_fresh(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        id: InferVarId,
    ) -> bool {
        let Some(fresh) = self
            .var(id)
            .and_then(|v| policy.fresh_type_variable(db, self, v))
        else {
            return false;
        };
        let mut retry = self.clone();
        retry.fix(db, policy, id, fresh);
        if retry.inconsistent || retry.unsettled {
            return false;
        }
        *self = retry;
        true
    }

    /// Build the type denoting variable `id`.
    pub(crate) fn var_type(&self, db: &'db dyn Db, id: InferVarId) -> Type<'db> {
        let flavour = self
            .var(id)
            .map(|v| v.flavour)
            .unwrap_or(InferVarFlavour::Invocation);
        Type::new(db, TypeKind::InferVar { id, flavour }, Nullability::NotNull)
    }
}

#[cfg(test)]
mod tests {
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};

    use super::*;

    fn string(db: &dyn Db, nullability: Nullability) -> Type<'_> {
        let base = TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments("p", &["String"]),
        );
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: Box::default(),
                outer: None,
            },
            nullability,
        )
    }

    /// What `replace_var` and `substitute` each make of `T[]`, `T` at the
    /// occurrence's nullability, once `T := solution`.
    fn substituted<'db>(
        db: &'db dyn Db,
        occurrence: Nullability,
        solution: Type<'db>,
    ) -> [Type<'db>; 2] {
        let mut sess = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let id = sess.new_var(InferVarFlavour::Invocation);
        let var = Type::new(db, sess.var_type(db, id).kind(db).clone(), occurrence);
        let array = Type::new(db, TypeKind::Array(var), Nullability::NotNull);
        let replaced = sess.replace_var(db, array, id, solution);
        sess.vars[0].instantiation = Some(solution);
        [replaced, sess.substitute(db, array)]
    }

    #[test]
    fn a_solution_with_one_nullability_keeps_it_at_any_occurrence() {
        use Nullability::{Nullable, Unknown};

        let db = TestDb::new();
        let db = db.db();
        let constant = vlie_types::IntegerConstant {
            value: Some(1),
            unsigned: false,
        };
        let literal = Type::new(db, TypeKind::IntegerLiteral(constant), Nullability::NotNull);
        let solutions = [
            Type::new_primitive(db, vlie_types::PrimitiveType::Int),
            Type::new_unit(db),
            Type::new_error(db),
            literal,
        ];
        for solution in solutions {
            for occurrence in [Nullable, Unknown] {
                let array = Type::new(db, TypeKind::Array(solution), Nullability::NotNull);
                assert_eq!(substituted(db, occurrence, solution), [array, array]);
            }
        }
        let null = Type::null_type(db);
        let array = Type::new(db, TypeKind::Array(null), Nullability::NotNull);
        assert_eq!(substituted(db, Unknown, null), [array, array]);
    }

    #[test]
    fn a_variable_solution_takes_the_occurrence_until_it_is_fixed() {
        use Nullability::{NotNull, Nullable, Unknown};

        let db = TestDb::new();
        let db = db.db();
        for (occurrence, fixed, expected) in [
            (Unknown, NotNull, Unknown),
            (Unknown, Nullable, Unknown),
            (Nullable, NotNull, Nullable),
        ] {
            let mut sess = InferenceSession::new(vlie_def::ClassViewKey::POOL);
            let a = sess.new_var(InferVarFlavour::Invocation);
            let b = sess.new_var(InferVarFlavour::Invocation);
            let var = Type::new(db, sess.var_type(db, a).kind(db).clone(), occurrence);
            let beta = sess.var_type(db, b);
            let replaced = sess.replace_var(db, var, a, beta);
            sess.vars[0].instantiation = Some(beta);
            assert_eq!(sess.substitute(db, var), replaced);
            assert_eq!(replaced.nullability(db), occurrence);

            sess.vars[1].instantiation = Some(string(db, fixed));
            assert_eq!(sess.substitute(db, replaced), string(db, expected));
        }
    }

    #[test]
    fn substitution_keeps_the_nullability_of_the_occurrence() {
        use Nullability::{NotNull, Nullable, Unknown};

        let db = TestDb::new();
        let db = db.db();
        for (occurrence, solution, expected) in [
            (Nullable, NotNull, Nullable),
            (Nullable, Unknown, Nullable),
            (Unknown, NotNull, Unknown),
            (Unknown, Nullable, Unknown),
            (NotNull, NotNull, NotNull),
            (NotNull, Nullable, Nullable),
            (NotNull, Unknown, Unknown),
        ] {
            let array = Type::new(db, TypeKind::Array(string(db, expected)), NotNull);
            assert_eq!(
                substituted(db, occurrence, string(db, solution)),
                [array, array],
                "{occurrence:?} occurrence of a {solution:?} solution",
            );
        }
    }
}
