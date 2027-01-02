// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The language-specific half of inference, and what it answers the shared
//! half with.

use vlie_salsa::Db;
use vlie_type_model::{InferVarId, Type};

use super::{Bound, Constraint, InferVar, InferenceSession, Reduced};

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
    /// The next wider step set.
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
/// Reading the two compilers showed that scheduling and approximation are as
/// language-specific as reduction, and carry more accumulated
/// bug-compatibility than the rules do.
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
