// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Incorporation: what the bounds of a session imply together.

use rustc_hash::FxHashSet;
use vlie_salsa::Db;
use vlie_type_model::{InferVarId, Type, TypeKind};

use super::bounds::{self, CaptureImplied};
use super::session::bound_source_class;
use super::{
    Bound, BoundKind, BoundSource, Constraint, InferencePolicy, InferenceSession, Reduced, Rel,
};

impl<'db> InferenceSession<'db> {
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
            && self.is_open(a)
            && self.is_open(b)
        {
            let (ka, kb) = match c.rel {
                Rel::Equal => (BoundKind::Equal, BoundKind::Equal),
                Rel::Subtype | Rel::SubtypeUnchecked | Rel::Compatible => {
                    (BoundKind::Upper, BoundKind::Lower)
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
            self.contradict(c);
            return false;
        }
        if unchecked && self.track_unchecked {
            self.unchecked_owners.insert(self.current_owner);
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
        /// building new, larger types, as an F-bounded variable substituted
        /// into its own bound can, which never settles; the limit stops that
        /// loop. It is a guard, not a tuning, and the corpus has not been
        /// surveyed for the largest count a settling session reaches.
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
            let Some(var) = self.var_mut(id) else {
                continue;
            };
            existing.clear();
            existing.extend(var.bounds.all().copied());
            var.bounds.push(bound);
            let captured = var.capture.as_ref().is_some_and(|capture| {
                !matches!(capture.wildcard, vlie_type_model::TypeArg::Invariant(_))
            });
            if self.keeps_upper_bounds_compatible(db, policy, id, bound, &existing)
                && self.incorporate_capture(db, policy, id, bound)
                && self.incorporate_pairs(db, policy, id, bound, &existing)
            {
                self.keep_on_both_sides(db, id, bound);
                self.substitute_equalities(db, policy, id, bound);
            }
            // A capture-owned contradiction means the return capture cannot
            // meet its target, including a failure of upper-bound consistency.
            self.capture_failed |= captured && self.inconsistent;
        }
    }

    /// Whether the proper upper bounds of `id` still have a greatest lower
    /// bound with `bound` among them (javac's `CheckUpperBounds`). The session
    /// is inconsistent when they don't.
    fn keeps_upper_bounds_compatible(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        id: InferVarId,
        bound: Bound<'db>,
        existing: &[Bound<'db>],
    ) -> bool {
        if bound.kind != BoundKind::Upper || !self.is_ground(db, bound.ty) {
            return true;
        }
        let existing_uppers: Vec<Type<'db>> = existing
            .iter()
            .filter(|b| b.kind == BoundKind::Upper && self.is_ground(db, b.ty))
            .map(|b| b.ty)
            .collect();
        if existing_uppers.is_empty()
            || policy.upper_bounds_compatible(db, self.view, &existing_uppers, bound.ty)
        {
            return true;
        }
        if bound.source.is_from_declared_bound() {
            self.record_declared_bound_violation(id);
        }
        self.contradict(Constraint {
            lhs: self.var_type(db, id),
            rhs: bound.ty,
            rel: Rel::Subtype,
            source: bound.source,
        });
        false
    }

    /// What JLS 18.3.2 says of a proper bound on `id` when `id` is a variable
    /// of a capture bound. Whether the session stays consistent.
    fn incorporate_capture(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        id: InferVarId,
        bound: Bound<'db>,
    ) -> bool {
        if !self.is_ground(db, bound.ty) {
            return true;
        }
        let Some(capture) = self.var(id).and_then(|v| v.capture.as_ref()) else {
            return true;
        };
        let holds = match bounds::capture_implied(db, self, capture, &bound) {
            CaptureImplied::False => {
                self.contradict(Constraint {
                    lhs: self.var_type(db, id),
                    rhs: bound.ty,
                    rel: Rel::Equal,
                    source: bound.source,
                });
                false
            }
            CaptureImplied::Subtype(lhs, rhs) => {
                let implied = Constraint {
                    lhs,
                    rhs,
                    rel: Rel::SubtypeUnchecked,
                    source: bound.source,
                };
                self.add_constraint(db, policy, implied)
            }
            CaptureImplied::Nothing => true,
        };
        self.capture_failed |= !holds;
        holds
    }

    /// A fixation may change the capture metadata even when an existing
    /// bound does not mention the fixed variable. Revisit the JLS 18.3.2
    /// implications of those bounds without inserting duplicate bounds or
    /// repeating their pairwise incorporation. Rewritten bounds already
    /// enter the ordinary queue.
    pub(crate) fn reincorporate_capture_bounds(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        captures: &[InferVarId],
    ) {
        for &id in captures {
            let bounds: Vec<_> = self
                .var(id)
                .into_iter()
                .flat_map(|var| var.bounds.all())
                .copied()
                .collect();
            for bound in bounds {
                salsa::Database::unwind_if_revision_cancelled(db);
                if self.inconsistent || self.unsettled {
                    return;
                }
                if !self.incorporate_capture(db, policy, id, bound) {
                    return;
                }
            }
        }
    }

    /// Crosses `bound`, just added to `id`, with each bound `id` already
    /// carries: the complementary pairs of K2's `directWithVariable` and
    /// javac's `CheckBounds`, and the equalities two upper bounds imply.
    /// Whether the session stays consistent.
    fn incorporate_pairs(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        id: InferVarId,
        bound: Bound<'db>,
        existing: &[Bound<'db>],
    ) -> bool {
        for other in existing {
            let source = self.pair_source(db, &bound, other);
            if bound.kind == BoundKind::Upper && other.kind == BoundKind::Upper {
                for (lhs, rhs) in policy.upper_bounds_imply(db, self.view, bound.ty, other.ty) {
                    let c = Constraint {
                        lhs,
                        rhs,
                        rel: Rel::Equal,
                        source,
                    };
                    if !self.add_implied(db, policy, id, c) {
                        return false;
                    }
                }
            } else if let Some(mut c) = bounds::implied_constraint(&bound, other, source) {
                if c.rel == Rel::Subtype {
                    c.rel = Rel::SubtypeUnchecked;
                }
                if !self.add_implied(db, policy, id, c) {
                    return false;
                }
            }
        }
        true
    }

    /// Reduces `c`, which two bounds of `id` imply. A contradiction a declared
    /// bound takes part in is a violation of it by `id`.
    fn add_implied(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        id: InferVarId,
        c: Constraint<'db>,
    ) -> bool {
        let reduced = self.add_constraint(db, policy, c);
        if !reduced && c.source.is_from_declared_bound() {
            self.record_declared_bound_violation(id);
        }
        reduced
    }

    /// Marks the session inconsistent for `c`, unless an earlier constraint
    /// is what it fails for.
    pub(crate) fn contradict(&mut self, c: Constraint<'db>) {
        self.inconsistent = true;
        self.failure.get_or_insert(c);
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
        // A declared upper bound describes the capture's own type. It does
        // not supply a lower argument bound for the substituted parameter.
        if bound.kind == BoundKind::Upper
            && bound.source == BoundSource::DeclaredBound
            && self
                .var(id)
                .and_then(|v| v.capture.as_ref())
                .is_some_and(|capture| {
                    !matches!(capture.wildcard, vlie_type_model::TypeArg::Invariant(_))
                })
        {
            return;
        }
        if !self.is_open(other) || self.var(other).is_some_and(|v| v.capture.is_some()) {
            return;
        }
        let kind = match bound.kind {
            BoundKind::Lower => BoundKind::Upper,
            BoundKind::Upper => BoundKind::Lower,
            BoundKind::Equal => BoundKind::Equal,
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
        if bound.kind == BoundKind::Equal && self.is_ground(db, bound.ty) {
            self.has_ground_equality = true;
            let mut work: Vec<Constraint<'db>> = Vec::new();
            let mut queued: FxHashSet<(Type<'db>, Type<'db>, Rel, BoundSource)> =
                FxHashSet::default();
            for v in self.vars.iter().filter(|v| v.instantiation.is_none()) {
                for b in v.bounds.all().filter(|b| self.mentions(db, b.ty, id)) {
                    if let Some(c) = self.substituted(db, v.id, *b, Some((id, bound)))
                        && queued.insert((c.lhs, c.rhs, c.rel, c.source))
                    {
                        work.push(c);
                    }
                }
            }
            for c in work {
                if !self.add_constraint(db, policy, c) {
                    return;
                }
            }
        } else if self.has_ground_equality
            && let Some(c) = self.substituted(db, id, bound, None)
        {
            self.add_constraint(db, policy, c);
        }
    }

    /// The constraint the bound `b` of `var` becomes with every variable it
    /// mentions that has a proper equality replaced by it, or `None` when none
    /// has. `newest` is the equality to take for its variable, whatever others
    /// that one holds. All are replaced at once, so a compound bound
    /// mentioning K variables (`Named22<α1, …, α22, β>`) rewrites in O(K)
    /// steps instead of generating all 2^K partial-substitution subsets.
    fn substituted(
        &self,
        db: &'db dyn Db,
        var: InferVarId,
        b: Bound<'db>,
        newest: Option<(InferVarId, Bound<'db>)>,
    ) -> Option<Constraint<'db>> {
        let mut ty = b.ty;
        let mut this = self.var_type(db, var);
        let mut source = b.source;
        let mut changed = false;
        for mentioned in self.vars_in(db, b.ty) {
            let equality = match newest {
                Some((id, equality)) if mentioned == id => Some(equality),
                _ => self.proper_equality(db, mentioned),
            };
            let Some(equality) = equality else {
                continue;
            };
            ty = self.replace_var(db, ty, mentioned, equality.ty);
            if var == mentioned {
                this = equality.ty;
            }
            source = self.pair_source(db, &Bound { source, ..b }, &equality);
            changed = true;
        }
        let (lhs, rhs, rel) = match b.kind {
            BoundKind::Upper => (this, ty, Rel::SubtypeUnchecked),
            BoundKind::Lower => (ty, this, Rel::SubtypeUnchecked),
            BoundKind::Equal => (this, ty, Rel::Equal),
        };
        changed.then_some(Constraint {
            lhs,
            rhs,
            rel,
            source,
        })
    }

    /// The first proper equality the open variable `id` holds.
    fn proper_equality(&self, db: &'db dyn Db, id: InferVarId) -> Option<Bound<'db>> {
        self.var(id)
            .filter(|v| v.instantiation.is_none())?
            .bounds
            .equal
            .iter()
            .find(|b| self.is_ground(db, b.ty))
            .copied()
    }
}
