// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared constraint solving sessions, bounds, forks, substitution, and
//! constraint reduction.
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
use vlie_type_model::{InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind};

#[cfg(test)]
use vlie_test_support as _;

/// Bounds.
pub mod bounds;
/// Constraints.
pub mod constraints;
/// Fork points.
pub mod forks;

mod substitution;

pub use bounds::{Bound, BoundKind, BoundSource, VarBounds};
pub use forks::{ForkPoint, Reduced};

/// Whether `ty` is or contains [`TypeKind::Error`] or an unresolved user class
/// (`DeclOrigin::Error`), excluding synthetic Kotlin builtins such as
/// `kotlin.Any` and `kotlin.Nothing` that carry no `.class` file of their own.
pub fn contains_unresolved_type<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    if !ty.has_error(db) {
        return false;
    }
    let mut visited = rustc_hash::FxHashSet::default();
    let mut work = vec![ty];
    while let Some(current) = work.pop() {
        db.unwind_if_revision_cancelled();
        if !current.has_error(db) || !visited.insert(current) {
            continue;
        }
        match current.kind(db) {
            TypeKind::Error => return true,
            TypeKind::Applied { base, args, outer } => {
                let fqn = base.fqn(db);
                let is_kotlin_builtin = fqn.package.as_str() == "kotlin"
                    && fqn.class_path.len() == 1
                    && vlie_declaration_index::kotlin_builtin_type_id(db, fqn.class_path[0].as_str())
                        == Some(*base);
                if matches!(base.origin(db), vlie_salsa::DeclOrigin::Error)
                    && !base.is(db, vlie_salsa::WellKnownType::KotlinAny)
                    && !base.is(db, vlie_salsa::WellKnownType::KotlinNothing)
                    && !base.is(db, vlie_salsa::WellKnownType::JavaLangObject)
                    && !is_kotlin_builtin
                {
                    return true;
                }
                for arg in args.iter() {
                    if let Some(inner) = arg.inner() {
                        work.push(inner);
                    }
                }
                if let Some(outer) = outer {
                    work.push(*outer);
                }
            }
            TypeKind::Array(elem) => work.push(*elem),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                if let Some(receiver) = receiver {
                    work.push(*receiver);
                }
                work.extend(params.iter().copied());
                work.push(*ret);
            }
            TypeKind::Intersection(parts) => work.extend(parts.iter().copied()),
            TypeKind::Flexible { lower, upper } => {
                work.push(*lower);
                work.push(*upper);
            }
            captured @ TypeKind::Captured { .. } => {
                work.extend(captured.capture_bounds());
            }
            _ => {}
        }
    }
    false
}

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
/// that type parameter when it names no other parameter of `owner`.
#[derive(Clone, Debug)]
pub struct CaptureOf<'db> {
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
            reified: false,
            only_input_types: false,
            capture: None,
        }
    }
}

/// How a constraint relates its two sides, before reduction.
///
/// Mirrors javac's constraint formulas (§18.2) and K2's `ConstraintKind`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Rel {
    /// `S <: T` (JLS §18.2.3 strict subtyping, no unchecked conversion).
    Subtype,
    /// `S <: T` permitting unchecked conversion (javac's `IS_SUBTYPE` /
    /// `isSubtypeUnchecked` during incorporation). Treated identically to
    /// `Subtype` by Kotlin.
    SubtypeUnchecked,
    /// `S = T` (JLS §18.2.4 type equality, no unchecked conversion).
    Equal,
    /// `S → T`: `S` is compatible with `T` in a loose invocation context
    /// (§18.2.2) — subtyping, boxing, unboxing, and raw-type unchecked
    /// conversion. The formula an argument forms with its parameter, and a
    /// return type with its target. Reduction rewrites it into `Subtype` or
    /// `Equal` before any bound is recorded, so it never appears on a bound.
    Compatible,
}

/// A not-yet-reduced constraint formula.
#[derive(Copy, Clone, Debug)]
pub struct Constraint<'db> {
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
pub enum Resolution<'db> {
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
pub enum StepSet {
    Eq,
    EqLower,
    All,
}

impl StepSet {
    pub fn escalate(self) -> Option<Self> {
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
pub trait InferencePolicy<'db> {
    /// §18.1.3 initial bound set / K2 initial constraints from declared bounds.
    fn initial_bounds(
        &self,
        db: &'db dyn Db,
        var: &InferVar<'db>,
        declared: &[Type<'db>],
    ) -> Vec<Bound<'db>>;

    /// §18.2 reduction / K2 `ConstraintInjector`: decompose one constraint into
    /// bounds and fork points. Returns `false` when the constraint is
    /// unsatisfiable.
    fn reduce(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        c: Constraint<'db>,
        out: &mut Reduced<'db>,
    ) -> bool;

    /// [`Self::reduce`], additionally setting `*unchecked = true` whenever
    /// satisfying the constraint required a Java unchecked conversion whose
    /// target type is non-reifiable (JLS §18.2.2 bullets 4–5 or incorporation
    /// `isSubtypeUnchecked`).
    fn reduce_with(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        c: Constraint<'db>,
        out: &mut Reduced<'db>,
        unchecked: &mut bool,
    ) -> bool {
        let _ = unchecked;
        self.reduce(db, sess, c, out)
    }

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
    fn approximate(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        var: &InferVar<'db>,
        t: Type<'db>,
    ) -> Type<'db>;

    /// Whether a newly added proper upper bound `added` is compatible with
    /// the variable's already-accepted proper upper bounds `existing_uppers`.
    /// javac's incorporation fails a variable whose upper bounds have no
    /// greatest lower bound (`incompatible.upper.bounds`, its
    /// `CheckUpperBounds`); K2 reports no such case, so the default accepts
    /// every set.
    fn upper_bounds_compatible(
        &self,
        _db: &'db dyn Db,
        _view: vlie_declaration_index::ClassViewKey<'db>,
        _existing_uppers: &[Type<'db>],
        _added: Type<'db>,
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
        _view: vlie_declaration_index::ClassViewKey<'db>,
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

    /// Post-solve verification of solved variable instantiations against their
    /// declared bounds once full completion finishes. Java checks declared
    /// bounds during incorporation and JLS §18.4 retry; Kotlin checks each
    /// solved variable's approximated instantiation against its concrete
    /// resolved declared bounds (`REQ-6055`).
    fn check_solved_bounds(&self, _db: &'db dyn Db, _sess: &mut InferenceSession<'db>) {}

    /// Incorporate a variable's selected instantiation before recording it.
    /// K2 treats the fixation as an equality, which can constrain the
    /// remaining variables inside that variable's own bounds.
    fn incorporate_fixation(
        &self,
        _db: &'db dyn Db,
        _sess: &mut InferenceSession<'db>,
        _id: InferVarId,
        _bound: Bound<'db>,
    ) {
    }

    /// Simultaneous JLS 18.4 fresh-variable projections for an upper-bound-only
    /// mutually-dependent cycle (such as `<T extends Lite<T, U>, U extends
    /// Builder<T, U>>`), computed before any member's instantiation is
    /// substituted into the others' bounds.
    fn fresh_cycle_instantiations(
        &self,
        _db: &'db dyn Db,
        _sess: &InferenceSession<'db>,
        _var: &InferVar<'db>,
    ) -> Option<Vec<(InferVarId, Type<'db>)>> {
        None
    }
}

/// K2's `ConstraintSystemCompletionMode` for Kotlin constraint systems.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum KotlinCompletionMode {
    /// K2 `FULL`: resolve fork points, fix all ready variables, and pin
    /// remaining uninferred variables to `Error`.
    Full,
    /// K2 `PARTIAL`: probe fork-point satisfiability without committing,
    /// leave variables related to the call's return type open for the
    /// enclosing call, fix unrelated variables only when they carry proper
    /// non-declared constraints, and leave remaining variables open.
    Partial,
    /// K2 `UNTIL_FIRST_LAMBDA`: resolve fork points so lambda input types are
    /// known, fix ready variables except postponed-output-only variables
    /// bounded only by a non-function upper bound, and leave uninferred
    /// variables open.
    UntilFirstLambda,
    /// K2 `PCLA_POSTPONED_CALL`: resolve fork points and fix ready variables
    /// with proper constraints inside a builder-inference (PCLA) lambda,
    /// leaving uninferred variables open instead of pinning them to `Error`.
    PclaPostponedCall,
}

/// How much of the system a solve must complete.
///
/// Java uses [`Self::Full`] (§18.5.2) and [`Self::Applicability`] (§18.5.1);
/// Kotlin uses K2's [`KotlinCompletionMode`] via [`Self::Kotlin`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CompletionMode {
    /// Java §18.5.2 full completion: analyze every postponed atom and fix
    /// leftovers to the unresolved type.
    Full,
    /// Java §18.5.1 applicability completion: stop before `StepSet::All`,
    /// leaving upper-bound-only variables open for the enclosing call.
    Applicability,
    /// Kotlin K2 completion mode (`ConstraintSystemCompletionMode`).
    Kotlin(KotlinCompletionMode),
}

impl CompletionMode {
    /// Whether this mode leaves return-type / applicability variables open for
    /// an enclosing call.
    pub fn is_partial(self) -> bool {
        matches!(
            self,
            Self::Applicability | Self::Kotlin(KotlinCompletionMode::Partial)
        )
    }

    /// Whether pending fork points should be resolved and committed rather
    /// than merely checked for satisfiability.
    pub fn should_resolve_fork_points(self) -> bool {
        !matches!(self, Self::Kotlin(KotlinCompletionMode::Partial))
    }

    /// Whether variables that cannot be resolved are fixed to `on_unresolved`
    /// (`Error`) instead of staying open.
    pub fn fix_uninferred_to_error(self) -> bool {
        matches!(self, Self::Full | Self::Kotlin(KotlinCompletionMode::Full))
    }
}

/// The constraints of one lambda or method reference whose reduction waits
/// for its input variables (JLS 18.5.2.2).
#[derive(Clone)]
struct Stuck<'db> {
    owner: u32,
    inputs: Vec<InferVarId>,
    outputs: Vec<InferVarId>,
    constraints: Vec<Constraint<'db>>,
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
    vars: Vec<InferVar<'db>>,
    index_of: FxHashMap<InferVarId, usize>,
    /// Stable postponed call variables and their identities in this trial.
    postponed_aliases: FxHashMap<InferVarId, InferVarId>,
    /// Pending incorporation work — javac's `IncorporationAction` queue.
    queue: Vec<(InferVarId, Bound<'db>)>,
    /// Memo of queued `(variable, kind, type, attribution_class)` bounds so
    /// incorporation cannot redo the same work while still keeping
    /// `DeclaredBound`, `IncorporatedFromDeclaredBound`, and call-site bounds
    /// distinct.
    seen: rustc_hash::FxHashSet<(InferVarId, BoundKind, Type<'db>, u8)>,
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
    left_open: rustc_hash::FxHashSet<InferVarId>,
    /// The constraints of lambdas and method references waiting for their
    /// input variables (javac's `STUCK` edges).
    stuck: Vec<Stuck<'db>>,
    /// The source of a released constraint that itself failed reduction in
    /// a consistent system: that argument fails its parameter.
    pub stuck_failure: Option<BoundSource>,
    /// A capture variable took a bound its wildcard rules out (JLS 18.3.2):
    /// the capture can't stand for the type the bound names.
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
    fork_points: Vec<ForkPoint<'db>>,
    /// The call's return type with placeholders substituted to this session's
    /// variables, read by K2's `Partial` completion mode to keep return-type
    /// variables open for an enclosing call.
    return_type: Option<Type<'db>>,
    /// Variables that occur only in postponed callback return positions (and
    /// not in any callback input position), held open in K2's
    /// `UntilFirstLambda` mode unless bounded from below, by equality, or by a
    /// function upper bound.
    postponed_outputs: rustc_hash::FxHashSet<InferVarId>,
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
    pub unchecked_owners: Vec<u32>,
    /// Whether unchecked conversions encountered during reduction/incorporation
    /// record [`Self::current_owner`] in [`Self::unchecked_owners`]. Cleared
    /// while incorporating a return target so target-only unchecked conversion
    /// (`List<String> a = id(raw)`) does not mark the invocation unchecked.
    pub track_unchecked: bool,
    /// Whether any ground equality bound has been incorporated in this session,
    /// allowing `substitute_equalities` to skip rewriting when none exist.
    has_ground_equality: bool,
}

/// Attribution class separating declared bounds, bounds incorporated from
/// declared bounds, and direct call-site bounds inside `InferenceSession::seen`
/// and `fix`.
fn bound_source_class(source: BoundSource) -> u8 {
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

#[cfg(any(test, feature = "test-utils"))]
thread_local! {
    static INFERENCE_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Returns the number of incorporation steps on this test thread and resets
/// the counter. This measures solver work independently of wall time.
#[cfg(any(test, feature = "test-utils"))]
pub fn take_inference_steps() -> usize {
    INFERENCE_STEPS.replace(0)
}

impl<'db> InferenceSession<'db> {
    pub fn new(view: vlie_declaration_index::ClassViewKey<'db>) -> Self {
        Self {
            view,
            vars: Vec::new(),
            index_of: FxHashMap::default(),
            postponed_aliases: FxHashMap::default(),
            queue: Vec::new(),
            seen: rustc_hash::FxHashSet::default(),
            inconsistent: false,
            failure: None,
            declared_bound_violations: Vec::new(),
            left_open: rustc_hash::FxHashSet::default(),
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
            postponed_outputs: rustc_hash::FxHashSet::default(),
            unsettled: false,
            current_owner: 0,
            unchecked_owners: Vec::new(),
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

    fn var_mut(&mut self, id: InferVarId) -> Option<&mut InferVar<'db>> {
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

    /// Sets the call's return type (with this session's variables) for K2's
    /// direction calculation and `Partial` completion mode.
    pub fn set_return_type(&mut self, ty: Type<'db>) {
        self.return_type = Some(ty);
    }

    /// The call's return type (with this session's variables), when provided.
    pub fn return_type(&self) -> Option<Type<'db>> {
        self.return_type
    }

    /// Marks `id` as a postponed callback output-only variable for K2's
    /// `UntilFirstLambda` completion mode.
    pub fn mark_postponed_output(&mut self, id: InferVarId) {
        self.postponed_outputs.insert(id);
    }

    /// Whether the session still holds unresolved fork points.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn has_pending_forks(&self) -> bool {
        !self.fork_points.is_empty()
    }

    #[cfg(any(test, feature = "test-utils"))]
    pub fn push_fork_for_test(&mut self, fork: ForkPoint<'db>) {
        self.fork_points.push(fork);
    }

    /// Pending incorporation queue, exposed for solver tests only.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn queue_for_test(&self) -> &[(InferVarId, Bound<'db>)] {
        &self.queue
    }

    /// Transactional cycle-group fixing entry point, exposed for solver tests only.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn try_fix_cycle_group_for_test(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        pairs: &[(InferVarId, Type<'db>)],
    ) -> bool {
        self.try_fix_cycle_group(db, policy, pairs)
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

    /// Records the capture bound on `id` (JLS 18.1.3).
    pub fn mark_captured(&mut self, id: InferVarId, capture: CaptureOf<'db>) {
        if let Some(var) = self.var_mut(id) {
            var.capture = Some(capture);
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

    /// Queue a bound for incorporation.
    pub fn push_bound(&mut self, id: InferVarId, bound: Bound<'db>) {
        let key = (id, bound.kind, bound.ty, bound_source_class(bound.source));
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
    pub fn add_constraint(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        c: Constraint<'db>,
    ) -> bool {
        if c.lhs == c.rhs {
            return true;
        }
        // Fast path for already-recorded open-variable pairs (`α <: β` or
        // `α = β`): avoids repeating `policy.reduce` during transitive
        // incorporation over deep chains of nested generic calls.
        if let (Some(a), Some(b)) = (self.var_of(db, c.lhs), self.var_of(db, c.rhs))
            && self.var(a).is_some_and(|v| v.instantiation.is_none())
            && self.var(b).is_some_and(|v| v.instantiation.is_none())
        {
            let (ka, kb) = match c.rel {
                Rel::Equal => (bounds::BoundKind::Equal, bounds::BoundKind::Equal),
                Rel::Subtype | Rel::SubtypeUnchecked | Rel::Compatible => {
                    (bounds::BoundKind::Upper, bounds::BoundKind::Lower)
                }
            };
            let cls = bound_source_class(c.source);
            if self.seen.contains(&(a, ka, c.rhs, cls)) && self.seen.contains(&(b, kb, c.lhs, cls))
            {
                return true;
            }
        }
        let mut derived = Reduced::default();
        let mut unchecked = false;
        if !policy.reduce_with(db, self, c, &mut derived, &mut unchecked) {
            self.inconsistent = true;
            self.failure.get_or_insert(c);
            return false;
        }
        if unchecked && self.track_unchecked && !self.unchecked_owners.contains(&self.current_owner)
        {
            self.unchecked_owners.push(self.current_owner);
        }
        for (id, b) in derived.bounds {
            self.push_bound(id, b);
        }
        self.fork_points.extend(derived.forks);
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
    /// this order: a self-bound (`α REL α`) is dropped; the variable's proper
    /// upper bounds must still have a glb (javac's `CheckUpperBounds`); a
    /// capture variable's proper bound implies what JLS 18.3.2 says; the bound
    /// crossed with each bound the variable already carries implies JLS
    /// 18.3.1's / K2 `directWithVariable`'s complementary-pair constraint;
    /// inter-variable bounds (`α <: β`, `α = β`) are kept on both variables;
    /// and proper equalities (`α = U`) are substituted into every bound that
    /// mentions `α`. Each rule says what constraint holds, and the policy
    /// reduces it back into further bounds, queued in turn; that round trip
    /// through reduction — rather than recording a derived bound directly — is
    /// what keeps the language-specific subtyping rules in one place. The memo
    /// of queued bounds makes the closure the same whatever order the initial
    /// bounds arrived in.
    ///
    /// The queue is bounded: a queue that hasn't settled within the bound
    /// marks the session unsettled rather than answering.
    pub fn incorporate(&mut self, db: &'db dyn Db, policy: &dyn InferencePolicy<'db>) {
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
        let mut steps = 0;
        // The variable's bounds before each step's bound, refilled every
        // step; one buffer serves the whole drain.
        let mut existing: Vec<Bound<'db>> = Vec::new();
        while !self.inconsistent
            && !self.unsettled
            && let Some((id, bound)) = self.queue.pop()
        {
            salsa::Database::unwind_if_revision_cancelled(db);
            steps += 1;
            #[cfg(any(test, feature = "test-utils"))]
            INFERENCE_STEPS.set(INFERENCE_STEPS.get() + 1);
            if steps > MAX_STEPS {
                self.unsettled = true;
                self.queue.clear();
                break;
            }
            // Drop bare error bounds so an unresolvable variable pinned to
            // `Error` stops cascades instead of poisoning capture or subtype
            // checks (SPC-0570 invariant 1).
            if matches!(bound.ty.kind(db), TypeKind::Error) {
                continue;
            }
            // Drop a bound that is the variable itself (`α REL α`), which
            // fixing a variable to another one's type can leave behind
            // (`β = α` rewritten after `α := β`).
            if self.var_of(db, bound.ty) == Some(id) {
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
                let existing_uppers: Vec<Type<'db>> = existing
                    .iter()
                    .filter(|b| b.kind == bounds::BoundKind::Upper && self.is_ground(db, b.ty))
                    .map(|b| b.ty)
                    .collect();
                if !existing_uppers.is_empty()
                    && !policy.upper_bounds_compatible(db, self.view, &existing_uppers, bound.ty)
                {
                    self.inconsistent = true;
                    if bound.source.is_from_declared_bound() {
                        self.record_declared_bound_violation(id);
                    }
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
                            rel: Rel::SubtypeUnchecked,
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
                let source = self.pair_source(db, &bound, &other);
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
                            if source.is_from_declared_bound() {
                                self.record_declared_bound_violation(id);
                            }
                            break;
                        }
                    }
                    if self.inconsistent {
                        break;
                    }
                }
                let Some(mut c) = bounds::implied_constraint(&bound, &other, source) else {
                    continue;
                };
                if c.rel == Rel::Subtype {
                    c.rel = Rel::SubtypeUnchecked;
                }
                if !self.add_constraint(db, policy, c) {
                    if source.is_from_declared_bound() {
                        self.record_declared_bound_violation(id);
                    }
                    break;
                }
            }
            if !self.inconsistent {
                self.keep_on_both_sides(db, id, bound);
                self.substitute_equalities(db, policy, id, bound);
            }
        }
    }

    /// The source a constraint implied by the bounds `a` and `b` carries:
    /// - Two pure `DeclaredBound`s (such as `U <: T` and `T <: Animal`) yield
    ///   `DeclaredBound` so pure declared-bound transitivity never fabricates
    ///   call-site information.
    /// - A non-variable declared bound (or one already incorporated from a
    ///   declared bound) crossed with call-site information yields
    ///   `IncorporatedFromDeclaredBound`, preserving declared-bound attribution
    ///   for `J10003` / `K10005` while counting as information from the call
    ///   and remaining distinguishable from direct argument bounds in K2's
    ///   fixation readiness.
    /// - A declared bound that is another variable (`U extends T`, `U : T`, or
    ///   nullable `U : T?`) crossed with call-site information relates two
    ///   variables rather than bounding one by a concrete type, so a conflict
    ///   through it is the call's (`J10002` / `K10004`, REQ-5849):
    ///   `Incorporated`.
    fn pair_source(&self, db: &'db dyn Db, a: &Bound<'db>, b: &Bound<'db>) -> BoundSource {
        if a.source == BoundSource::DeclaredBound && b.source == BoundSource::DeclaredBound {
            return BoundSource::DeclaredBound;
        }
        let from_declared = |x: &Bound<'db>| {
            x.source == BoundSource::IncorporatedFromDeclaredBound
                || (x.source == BoundSource::DeclaredBound && self.any_var_of(db, x.ty).is_none())
        };
        if from_declared(a) || from_declared(b) {
            BoundSource::IncorporatedFromDeclaredBound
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
        // Substitute all currently known proper equalities mentioned by a
        // bound simultaneously so a compound bound mentioning K variables
        // (`Named22<α1, …, α22, β>`) rewrites in O(K) steps instead of
        // generating all 2^K partial-substitution subsets.
        let rewrite = |sess: &Self,
                       var: InferVarId,
                       b: Bound<'db>,
                       forced: Option<(InferVarId, Bound<'db>)>|
         -> Option<Constraint<'db>> {
            let mut ty = b.ty;
            let mut this = sess.var_type(db, var);
            let mut source = b.source;
            let mut changed = false;
            for mentioned in sess.vars_in(db, b.ty) {
                let equality = match forced {
                    Some((fid, fb)) if mentioned == fid => Some(fb),
                    _ => proper_equality(sess, mentioned),
                };
                let Some(equality) = equality else {
                    continue;
                };
                ty = sess.replace_var(db, ty, mentioned, equality.ty);
                if var == mentioned {
                    this = equality.ty;
                }
                source = sess.pair_source(db, &Bound { source, ..b }, &equality);
                changed = true;
            }
            if !changed {
                return None;
            }
            let (lhs, rhs, rel) = match b.kind {
                bounds::BoundKind::Upper => (this, ty, Rel::SubtypeUnchecked),
                bounds::BoundKind::Lower => (ty, this, Rel::SubtypeUnchecked),
                bounds::BoundKind::Equal => (this, ty, Rel::Equal),
            };
            Some(Constraint {
                lhs,
                rhs,
                rel,
                source,
            })
        };
        let is_ground_eq = bound.kind == bounds::BoundKind::Equal && self.is_ground(db, bound.ty);
        if is_ground_eq {
            self.has_ground_equality = true;
        } else if !self.has_ground_equality || !bound.ty.has_infer_var(db) {
            return;
        }
        let mut work: Vec<Constraint<'db>> = Vec::new();
        let mut queued: rustc_hash::FxHashSet<(Type<'db>, Type<'db>, Rel, BoundSource)> =
            rustc_hash::FxHashSet::default();
        let mut enqueue = |c: Constraint<'db>| {
            if queued.insert((c.lhs, c.rhs, c.rel, c.source)) {
                work.push(c);
            }
        };
        if is_ground_eq {
            for v in self.vars.iter().filter(|v| v.instantiation.is_none()) {
                for b in v.bounds.all().filter(|b| self.mentions(db, b.ty, id)) {
                    if let Some(c) = rewrite(self, v.id, *b, Some((id, bound))) {
                        enqueue(c);
                    }
                }
            }
        }
        if bound.ty.has_infer_var(db)
            && let Some(c) = rewrite(self, id, bound, None)
        {
            enqueue(c);
        }
        for c in work {
            if !self.add_constraint(db, policy, c) {
                return;
            }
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
    /// Fix `id` to `ty` and re-incorporate the consequences.
    pub fn fix(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        id: InferVarId,
        ty: Type<'db>,
    ) {
        // Whether `id` was constrained by call-site information rather than
        // pure declared bounds alone. Substituting an informed variable's
        // instantiation into another variable's `DeclaredBound` (`U : T` or
        // `U : List<T>`) carries that call-site information forward with the
        // same attribution `pair_source` would assign (`Incorporated` for a
        // variable-to-variable bound, `IncorporatedFromDeclaredBound` for a
        // compound bound); substituting an uninformed variable keeps
        // `DeclaredBound`.
        let fixed_informed = !matches!(ty.kind(db), TypeKind::Error)
            && self.var(id).is_some_and(|v| {
                v.bounds.all().any(|b| {
                    matches!(
                        b.source,
                        BoundSource::Argument(_)
                            | BoundSource::ExpectedType
                            | BoundSource::Receiver
                            | BoundSource::BuilderBody(_)
                            | BoundSource::Explicit
                            | BoundSource::Incorporated
                            | BoundSource::IncorporatedFromDeclaredBound
                    )
                })
            });
        let fresh_recursive = !matches!(ty.kind(db), TypeKind::Error)
            && self.var(id).is_some_and(|v| {
                v.capture.is_none()
                    && v.bounds.equal.is_empty()
                    && v.bounds.lower.is_empty()
                    && policy.fresh_type_variable(db, self, v) == Some(ty)
            });
        let nullable_var_uppers: Vec<Bound<'db>> = self
            .var(id)
            .map(|v| {
                v.bounds
                    .upper
                    .iter()
                    .copied()
                    .filter(|b| self.nullable_var_of(db, b.ty).is_some())
                    .collect()
            })
            .unwrap_or_default();
        let nullable_var_lowers: Vec<Bound<'db>> = self
            .var(id)
            .map(|v| {
                v.bounds
                    .lower
                    .iter()
                    .copied()
                    .filter(|b| self.nullable_var_of(db, b.ty).is_some())
                    .collect()
            })
            .unwrap_or_default();
        let fixation_source = if fixed_informed {
            BoundSource::Incorporated
        } else {
            BoundSource::DeclaredBound
        };
        policy.incorporate_fixation(db, self, id, Bound::equal(ty, fixation_source));
        if let Some(v) = self.var_mut(id) {
            v.instantiation = Some(ty);
        }
        if !matches!(ty.kind(db), TypeKind::Error) {
            for b in nullable_var_uppers {
                let rhs = self.substitute(db, b.ty);
                let source = if b.source == BoundSource::DeclaredBound && fixed_informed {
                    BoundSource::Incorporated
                } else {
                    b.source
                };
                self.add_constraint(
                    db,
                    policy,
                    Constraint {
                        lhs: ty,
                        rhs,
                        rel: Rel::SubtypeUnchecked,
                        source,
                    },
                );
            }
            for b in nullable_var_lowers {
                let lhs = self.substitute(db, b.ty);
                let source = if b.source == BoundSource::DeclaredBound && fixed_informed {
                    BoundSource::Incorporated
                } else {
                    b.source
                };
                self.add_constraint(
                    db,
                    policy,
                    Constraint {
                        lhs,
                        rhs: ty,
                        rel: Rel::SubtypeUnchecked,
                        source,
                    },
                );
            }
        }
        // javac's `SubstBounds`: fixing a variable rewrites every bound that
        // mentioned it, which can expose new ground bounds elsewhere. The
        // rewritten bound replaces the old one (`UndetVar.substBounds`): the
        // old one mentions a fixed variable, so it reads as proper, and a
        // variable resolved from its lower bounds would take its lub with
        // the variable standing in for the instantiation, which every type
        // argument contains (`Set<S>` beside `PSet<Annot>` and `Set<Value>`).
        let mut pending: Vec<(InferVarId, Bound<'db>)> = Vec::new();
        for v in &self.vars {
            let vid = v.id;
            for b in v.bounds.all() {
                if fresh_recursive
                    && vid == id
                    && b.kind == bounds::BoundKind::Upper
                    && self.mentions(db, b.ty, id)
                {
                    continue;
                }
                if self.mentions(db, b.ty, id) {
                    pending.push((vid, *b));
                }
            }
        }
        if !pending.is_empty() {
            let mut touched: Vec<InferVarId> = pending.iter().map(|(vid, _)| *vid).collect();
            touched.sort_unstable();
            touched.dedup();
            for vid in touched {
                if let Some(v) = self.var_mut(vid) {
                    let stale = |b: &Bound<'db>| {
                        pending
                            .iter()
                            .any(|(pvid, p)| *pvid == vid && p.kind == b.kind && p.ty == b.ty)
                    };
                    v.bounds.lower.retain(|b| !stale(b));
                    v.bounds.upper.retain(|b| !stale(b));
                    v.bounds.equal.retain(|b| !stale(b));
                }
            }
        }
        for (vid, b) in pending {
            let source = if b.source == BoundSource::DeclaredBound && fixed_informed {
                if self.any_var_of(db, b.ty).is_some() {
                    BoundSource::Incorporated
                } else {
                    BoundSource::IncorporatedFromDeclaredBound
                }
            } else {
                b.source
            };
            let substituted = Bound {
                kind: b.kind,
                ty: self.substitute(db, b.ty),
                source,
            };
            if matches!(substituted.ty.kind(db), TypeKind::Error) {
                continue;
            }
            // The memo of incorporated pairs may hold the rewritten bound
            // already, from before another rewrite removed it as stale; the
            // variable must hold it again all the same, or `T :> Tuple2<α, β>`
            // rewritten twice leaves `T` with no lower bound at all. Keep
            // distinct attribution classes (`DeclaredBound`,
            // `IncorporatedFromDeclaredBound`, and call-site bounds) separate
            // so a direct `Incorporated` rewrite is never discarded by an
            // existing `IncorporatedFromDeclaredBound` (or `DeclaredBound`)
            // with the same kind and type.
            let new_class = bound_source_class(substituted.source);
            let held = self.var(vid).is_some_and(|v| {
                v.bounds.all().any(|x| {
                    x.kind == substituted.kind
                        && x.ty == substituted.ty
                        && bound_source_class(x.source) == new_class
                })
            });
            if held {
                continue;
            }
            self.seen
                .insert((vid, substituted.kind, substituted.ty, new_class));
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
    pub fn add_stuck(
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
            owner: self.current_owner,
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
    pub fn minimize(&mut self, db: &'db dyn Db, first: usize, roots: &[InferVarId]) {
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
        let dropped: rustc_hash::FxHashSet<InferVarId> = candidates
            .iter()
            .map(|v| v.id)
            .filter(|id| !reached.contains(id))
            .collect();
        if dropped.is_empty() {
            return;
        }
        let names_dropped = |sess: &Self, t: Type<'db>| {
            t.has_infer_var(db)
                && sess
                    .vars_in(db, t)
                    .into_iter()
                    .any(|id| dropped.contains(&id))
        };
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
        let fork_points = std::mem::take(&mut self.fork_points);
        self.fork_points = fork_points
            .into_iter()
            .filter(|fp| {
                !names_dropped(self, fp.origin.lhs)
                    && !names_dropped(self, fp.origin.rhs)
                    && !fp
                        .branches
                        .iter()
                        .any(|b| names_dropped(self, b.lhs) || names_dropped(self, b.rhs))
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

    /// The inputs the stuck atoms not yet reduced hold `output` behind.
    pub fn stuck_inputs_of(&self, output: InferVarId) -> Vec<InferVarId> {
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
        let prev_track = self.track_unchecked;
        let prev_owner = self.current_owner;
        self.track_unchecked = true;
        for atom in ready {
            self.current_owner = atom.owner;
            for c in atom.constraints {
                let c = Constraint {
                    lhs: self.substitute(db, c.lhs),
                    rhs: self.substitute(db, c.rhs),
                    ..c
                };
                let consistent = !self.inconsistent;
                let reduced = self.add_constraint(db, policy, c);
                // A constraint that reduces to false is an argument
                // mismatch. Bounds produced by successful reductions can
                // still conflict during incorporation (JLS 18.3), which is
                // an inference failure rather than an argument mismatch.
                if consistent && !reduced {
                    self.stuck_failure = Some(c.source);
                }
            }
            self.current_owner = prev_owner;
            self.incorporate(db, policy);
        }
        self.current_owner = prev_owner;
        self.track_unchecked = prev_track;
        true
    }

    /// All open variables reachable from [`Self::return_type`] through
    /// undirected bound edges (including direct mentions in `return_type`),
    /// which K2's `Partial` completion mode leaves open for an enclosing call.
    pub fn return_type_related_vars(&self, db: &'db dyn Db) -> rustc_hash::FxHashSet<InferVarId> {
        let Some(ret) = self.return_type else {
            return rustc_hash::FxHashSet::default();
        };
        let ret = self.substitute(db, ret);
        let mut related: rustc_hash::FxHashSet<InferVarId> = rustc_hash::FxHashSet::default();
        let mut work: Vec<InferVarId> = self.vars_in(db, ret);
        let mut neighbors: FxHashMap<InferVarId, Vec<InferVarId>> = FxHashMap::default();
        for var in &self.vars {
            if var.instantiation.is_some() {
                continue;
            }
            for bound in var.bounds.all() {
                for other in self.vars_in(db, bound.ty) {
                    if other != var.id && self.var(other).is_some_and(|v| v.instantiation.is_none())
                    {
                        neighbors.entry(var.id).or_default().push(other);
                        neighbors.entry(other).or_default().push(var.id);
                    }
                }
            }
        }
        while let Some(id) = work.pop() {
            if !related.insert(id) {
                continue;
            }
            if let Some(adj) = neighbors.get(&id) {
                work.extend(adj.iter().copied());
            }
        }
        related
    }

    /// Whether `id` currently holds at least one proper (ground) non-declared
    /// bound (from call arguments, target, receiver, explicit argument, or
    /// incorporation with call-site information).
    fn has_proper_call_bound(&self, db: &'db dyn Db, id: InferVarId) -> bool {
        self.var(id).is_some_and(|v| {
            v.bounds.all().any(|b| {
                b.source != BoundSource::DeclaredBound
                    && !matches!(b.ty.kind(db), TypeKind::Error)
                    && self.is_ground(db, b.ty)
            })
        })
    }

    pub fn solve(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        mode: CompletionMode,
    ) {
        if matches!(
            mode,
            CompletionMode::Full | CompletionMode::Kotlin(KotlinCompletionMode::Full)
        ) {
            self.left_open.clear();
        }
        self.incorporate(db, policy);
        let is_kotlin_partial = mode == CompletionMode::Kotlin(KotlinCompletionMode::Partial);
        let mut partial_dirty = is_kotlin_partial;
        loop {
            salsa::Database::unwind_if_revision_cancelled(db);
            if self.unsettled {
                return;
            }
            if mode.should_resolve_fork_points() {
                forks::resolve_fork_points(self, db, policy);
            } else if partial_dirty {
                forks::check_fork_satisfiability(self, db, policy);
            }
            if self.unsettled {
                return;
            }
            if partial_dirty {
                for id in self.return_type_related_vars(db) {
                    self.left_open.insert(id);
                }
                partial_dirty = false;
            }
            let released = self.release_stuck(db, policy, false);
            if self.unsettled {
                return;
            }
            if released && is_kotlin_partial {
                partial_dirty = true;
                continue;
            }
            let Some((id, steps)) = policy.next_to_fix(db, self) else {
                // Nothing left to fix while an atom is still stuck: a cycle
                // of inputs, or inputs left open for the enclosing call. Its
                // constraints are reduced now, against what is known.
                if self.release_stuck(db, policy, true) {
                    partial_dirty = is_kotlin_partial;
                    continue;
                }
                break;
            };
            let fixed = self.fix_next(db, policy, mode, id, steps);
            if fixed && is_kotlin_partial {
                partial_dirty = true;
            }
            if self.vars.iter().all(|v| v.instantiation.is_some()) {
                self.release_stuck(db, policy, true);
                break;
            }
        }
        if mode.fix_uninferred_to_error() && !self.unsettled {
            policy.check_solved_bounds(db, self);
        }
    }

    /// Resolves the scheduled variable `id`, from the step set `steps` on.
    /// Returns `true` when at least one variable was instantiated, or `false`
    /// when `id` was only deferred into `left_open`.
    fn fix_next(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        mode: CompletionMode,
        id: InferVarId,
        mut steps: StepSet,
    ) -> bool {
        // Non-full K2 completion modes leave variables with no proper
        // call-site constraint open instead of resolving from declared bounds
        // alone or pinning to `Error`.
        if matches!(
            mode,
            CompletionMode::Kotlin(
                KotlinCompletionMode::Partial
                    | KotlinCompletionMode::UntilFirstLambda
                    | KotlinCompletionMode::PclaPostponedCall
            )
        ) && !self.has_proper_call_bound(db, id)
        {
            self.left_open.insert(id);
            return false;
        }
        let postponed_output = mode
            == CompletionMode::Kotlin(KotlinCompletionMode::UntilFirstLambda)
            && self.postponed_outputs.contains(&id);
        let upper_only = self
            .var(id)
            .is_some_and(|v| v.bounds.equal.is_empty() && v.bounds.lower.is_empty());
        loop {
            if steps >= StepSet::All && !self.inconsistent {
                let pairs = self
                    .var(id)
                    .and_then(|var| policy.fresh_cycle_instantiations(db, self, var));
                if let Some(pairs) = pairs
                    && self.try_fix_cycle_group(db, policy, &pairs)
                {
                    return true;
                }
            }
            let var = self.var(id).expect("scheduled var exists");
            match policy.resolve(db, self, var, steps) {
                Resolution::Solved(t) => {
                    // In `UntilFirstLambda`, a postponed callback output-only
                    // variable resolved only from upper bounds stays open so
                    // the callback body can still narrow it, unless that upper
                    // bound is a function type (needed for a nested lambda
                    // returned by the callback).
                    if postponed_output
                        && (steps == StepSet::All || upper_only)
                        && !matches!(t.kind(db), TypeKind::Function { .. })
                    {
                        self.left_open.insert(id);
                        return false;
                    }
                    let t = policy.approximate(db, self, var, t);
                    self.fix_or_retry_fresh(db, policy, id, t);
                    return true;
                }
                Resolution::Failed => {
                    if self.retry_fresh(db, policy, id) {
                        return true;
                    }
                    self.inconsistent = true;
                    if mode.fix_uninferred_to_error() {
                        let e = policy.on_unresolved(db);
                        self.fix(db, policy, id, e);
                        return true;
                    }
                    self.left_open.insert(id);
                    return false;
                }
                // Java `Applicability` never takes `StepSet::All` (`UPPER`);
                // K2 modes escalate through `All` (with `UntilFirstLambda`
                // filtering postponed-output upper bounds above).
                Resolution::NoBound => match steps
                    .escalate()
                    .filter(|next| mode != CompletionMode::Applicability || *next < StepSet::All)
                {
                    Some(next) => steps = next,
                    None => {
                        if mode.fix_uninferred_to_error() {
                            let e = policy.on_unresolved(db);
                            self.fix(db, policy, id, e);
                            return true;
                        }
                        self.left_open.insert(id);
                        return false;
                    }
                },
            }
        }
    }

    /// Transactionally fixes every `(id, ty)` of a mutually-dependent
    /// upper-bound-only cycle simultaneously, validates every member's
    /// substituted bounds (internal and external) and propagates into
    /// remaining open variables, rolling back if incorporation becomes
    /// inconsistent or unsettled.
    fn try_fix_cycle_group(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        pairs: &[(InferVarId, Type<'db>)],
    ) -> bool {
        let mut trial = self.clone();
        let ids: Vec<InferVarId> = pairs.iter().map(|(id, _)| *id).collect();
        let group_informed = pairs.iter().any(|&(id, ty)| {
            !matches!(ty.kind(db), TypeKind::Error)
                && trial.var(id).is_some_and(|v| {
                    v.bounds.all().any(|b| {
                        matches!(
                            b.source,
                            BoundSource::Argument(_)
                                | BoundSource::ExpectedType
                                | BoundSource::Receiver
                                | BoundSource::BuilderBody(_)
                                | BoundSource::Explicit
                                | BoundSource::Incorporated
                                | BoundSource::IncorporatedFromDeclaredBound
                        )
                    })
                })
        });
        let group_bounds: Vec<(InferVarId, Type<'db>, Vec<Bound<'db>>)> = pairs
            .iter()
            .filter_map(|&(id, ty)| {
                let bounds: Vec<Bound<'db>> = trial.var(id)?.bounds.all().copied().collect();
                Some((id, ty, bounds))
            })
            .collect();
        for &(id, ty) in pairs {
            if let Some(v) = trial.var_mut(id) {
                v.instantiation = Some(ty);
            }
        }
        // Validate every non-cyclic bound of every group member against its
        // fresh instantiation (`α <: U` when `U` does not mention the cycle
        // group). Cyclic F-bounds (`α <: Lite<α, β>`) are satisfied by the
        // upward projection produced by `fresh_type_variable`; checking them
        // against invariant `Lite<Tα, Tβ>` would spuriously reject wildcards.
        for &(_, ty, ref bounds) in &group_bounds {
            for b in bounds {
                if ids.iter().any(|&id| trial.mentions(db, b.ty, id)) {
                    continue;
                }
                let rhs = trial.substitute(db, b.ty);
                let constraint = match b.kind {
                    BoundKind::Lower => Constraint {
                        lhs: rhs,
                        rel: Rel::Subtype,
                        rhs: ty,
                        source: b.source,
                    },
                    BoundKind::Upper => Constraint {
                        lhs: ty,
                        rel: Rel::Subtype,
                        rhs,
                        source: b.source,
                    },
                    BoundKind::Equal => Constraint {
                        lhs: ty,
                        rel: Rel::Equal,
                        rhs,
                        source: b.source,
                    },
                };
                trial.add_constraint(db, policy, constraint);
            }
        }
        let mut pending: Vec<(InferVarId, Bound<'db>)> = Vec::new();
        for v in &trial.vars {
            let vid = v.id;
            if ids.contains(&vid) {
                continue;
            }
            for b in v.bounds.all() {
                if ids.iter().any(|&id| trial.mentions(db, b.ty, id)) {
                    pending.push((vid, *b));
                }
            }
        }
        if !pending.is_empty() {
            let mut touched: Vec<InferVarId> = pending.iter().map(|(vid, _)| *vid).collect();
            touched.sort_unstable();
            touched.dedup();
            for vid in touched {
                if let Some(v) = trial.var_mut(vid) {
                    let stale = |b: &Bound<'db>| {
                        pending
                            .iter()
                            .any(|(pvid, p)| *pvid == vid && p.kind == b.kind && p.ty == b.ty)
                    };
                    v.bounds.lower.retain(|b| !stale(b));
                    v.bounds.upper.retain(|b| !stale(b));
                    v.bounds.equal.retain(|b| !stale(b));
                }
            }
        }
        for (vid, b) in pending {
            let source = if b.source == BoundSource::DeclaredBound && group_informed {
                if trial.any_var_of(db, b.ty).is_some() {
                    BoundSource::Incorporated
                } else {
                    BoundSource::IncorporatedFromDeclaredBound
                }
            } else {
                b.source
            };
            let substituted = Bound {
                kind: b.kind,
                ty: trial.substitute(db, b.ty),
                source,
            };
            let new_class = bound_source_class(substituted.source);
            let held = trial.var(vid).is_some_and(|v| {
                v.bounds.all().any(|x| {
                    x.kind == substituted.kind
                        && x.ty == substituted.ty
                        && bound_source_class(x.source) == new_class
                })
            });
            if held {
                continue;
            }
            trial
                .seen
                .insert((vid, substituted.kind, substituted.ty, new_class));
            trial.queue.push((vid, substituted));
        }
        trial.incorporate(db, policy);
        if trial.inconsistent || trial.unsettled {
            return false;
        }
        *self = trial;
        true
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
    pub fn var_type(&self, db: &'db dyn Db, id: InferVarId) -> Type<'db> {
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
        let mut sess = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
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
        let constant = vlie_type_model::IntegerConstant {
            value: Some(1),
            unsigned: false,
        };
        let literal = Type::new(db, TypeKind::IntegerLiteral(constant), Nullability::NotNull);
        let solutions = [
            Type::new_primitive(db, vlie_type_model::PrimitiveType::Int),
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
            let mut sess = InferenceSession::new(vlie_declaration_index::ClassViewKey::POOL);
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
    fn platform_occurrence_preserves_warning_projection() {
        use Nullability::{NotNull, Nullable, Unknown};
        use vlie_type_model::WarningEnhancementOrigin;

        let db = TestDb::new();
        let db = db.db();
        let owner = TypeId::new(db, DeclOrigin::Bytecode, FqName::empty());
        let parameter = Type::new(db, TypeKind::TypeParam { owner, index: 0 }, Unknown);
        for origin in [
            WarningEnhancementOrigin::JavaAnnotation,
            WarningEnhancementOrigin::ExplicitTypeArgument,
        ] {
            let nullable = string(db, Nullable);
            let expected = string(db, Unknown).with_warning_enhancement(db, nullable, origin);
            let array = Type::new(db, TypeKind::Array(expected), NotNull);
            for nullability in [NotNull, Unknown] {
                let solution =
                    string(db, nullability).with_warning_enhancement(db, nullable, origin);
                assert_eq!(substituted(db, Unknown, solution), [array, array]);
                assert_eq!(
                    vlie_type_views::owner_subst::substitute_owner_type_params(
                        db,
                        owner,
                        parameter,
                        &[solution],
                        None
                    ),
                    expected
                );
            }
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
