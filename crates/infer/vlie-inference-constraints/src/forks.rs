// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fork-point representation and resolution (K2 `ForkPointData` /
//! `resolveForkPointsConstraints`).
//!
//! When a Kotlin constraint can hold in more than one way (for example, an
//! intersection type `A<T> & B <: A<F>` or a multi-bounded type parameter),
//! reduction records a [`ForkPoint`] instead of committing eagerly to the
//! first branch. Once non-fork constraints are incorporated, full-like
//! completion modes commit the first consistent branch by bounded
//! backtracking, while `Partial` mode probes satisfiability on a clone so
//! proved contradictions across all branches still reject inapplicable
//! candidates without pinning variables prematurely.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_salsa::Db;
use vlie_type_model::InferVarId;

use super::bounds::Bound;
use super::{Constraint, InferencePolicy, InferenceSession};

/// Maximum number of fork-branch trials per connected fork component. Caps
/// exponential blowup on deeply entangled fork intersections while covering
/// realistic multi-fork calls; independent fork points are partitioned into
/// separate components and each receives its own budget.
const MAX_FORK_ATTEMPTS: usize = 256;

/// One constraint that can hold in more than one way (K2 `ForkPointData`).
///
/// Each constraint in [`Self::branches`] is an alternative way for
/// [`Self::origin`] to hold. Resolution tries branches in order and commits
/// the first one consistent with the rest of the constraint system.
#[derive(Clone, Debug)]
pub struct ForkPoint<'db> {
    pub origin: Constraint<'db>,
    pub branches: Vec<Constraint<'db>>,
}

/// Derived bounds and fork points produced by reducing one constraint.
#[derive(Clone, Debug, Default)]
pub struct Reduced<'db> {
    pub bounds: Vec<(InferVarId, Bound<'db>)>,
    pub forks: Vec<ForkPoint<'db>>,
}

impl<'db> Reduced<'db> {
    pub fn push_bound(&mut self, id: InferVarId, bound: Bound<'db>) {
        self.bounds.push((id, bound));
    }

    pub fn push_fork(&mut self, fork: ForkPoint<'db>) {
        self.forks.push(fork);
    }

    pub fn extend(&mut self, other: Self) {
        self.bounds.extend(other.bounds);
        self.forks.extend(other.forks);
    }
}

/// Result of resolving one connected component of fork points.
#[derive(Debug)]
enum ForkOutcome<'db> {
    /// A consistent branch combination was found and committed to the session.
    Solved,
    /// Every branch combination in the component was explored and proved
    /// contradictory.
    Contradicted {
        all_declared: bool,
        failure: Option<Constraint<'db>>,
    },
    /// The component reached `MAX_FORK_ATTEMPTS` before disproving every
    /// branch combination; neither consistent nor proved inconsistent.
    BudgetExhausted,
}

/// Resolve every pending [`ForkPoint`] in `sess` by partitioning independent
/// fork points into connected components over all uninstantiated inference
/// variables (including `left_open`) and solving each component by bounded
/// backtracking, committing the first branch combination that incorporates
/// without contradiction. Only when every combination in a component is proved
/// contradictory does this mark `sess.inconsistent` and attribute
/// `sess.failure` to a declared bound iff every failing branch failed from a
/// declared bound. Components that exhaust `MAX_FORK_ATTEMPTS` without proving
/// unsatisfiability are left uncommitted so satisfiable systems do not receive
/// false contradictions (`REQ-8499`).
pub(super) fn resolve_fork_points<'db>(
    sess: &mut InferenceSession<'db>,
    db: &'db dyn Db,
    policy: &dyn InferencePolicy<'db>,
) {
    sess.incorporate(db, policy);
    if sess.inconsistent || sess.unsettled || sess.fork_points.is_empty() {
        return;
    }
    let pending = std::mem::take(&mut sess.fork_points);
    for component in partition_independent_forks(sess, db, pending) {
        if sess.inconsistent || sess.unsettled {
            break;
        }
        let mut budget = MAX_FORK_ATTEMPTS;
        match try_resolve_forks(sess, db, policy, &component, &mut budget) {
            ForkOutcome::Solved => {}
            ForkOutcome::Contradicted { failure, .. } => {
                if !sess.unsettled {
                    sess.inconsistent = true;
                    if let Some(c) = failure {
                        sess.failure.get_or_insert(c);
                    }
                }
                break;
            }
            ForkOutcome::BudgetExhausted => {
                // Search reached the per-component trial cap before disproving
                // every branch combination: fail closed without marking
                // `inconsistent` or fabricating attribution.
            }
        }
    }
}

/// Probe whether `sess`'s pending fork points have at least one consistent
/// branch combination without committing any branch to `sess` (K2 `PARTIAL`
/// mode's `ConsiderForkPointsWhenCheckingContradictions`).
pub fn check_fork_satisfiability<'db>(
    sess: &mut InferenceSession<'db>,
    db: &'db dyn Db,
    policy: &dyn InferencePolicy<'db>,
) {
    if sess.inconsistent || sess.unsettled || sess.fork_points.is_empty() {
        return;
    }
    let mut probe = sess.clone();
    let pending = std::mem::take(&mut probe.fork_points);
    for component in partition_independent_forks(&probe, db, pending) {
        let mut budget = MAX_FORK_ATTEMPTS;
        match try_resolve_forks(&mut probe, db, policy, &component, &mut budget) {
            ForkOutcome::Solved => {}
            ForkOutcome::Contradicted { failure, .. } => {
                if probe.unsettled {
                    sess.unsettled = true;
                } else {
                    sess.inconsistent = true;
                    if let Some(c) = failure {
                        sess.failure.get_or_insert(c);
                    }
                }
                break;
            }
            ForkOutcome::BudgetExhausted => {
                if probe.unsettled {
                    sess.unsettled = true;
                    break;
                }
                // Exhausted search did not prove unsatisfiability: do not
                // reject the candidate prematurely (`REQ-8499`).
            }
        }
    }
}

/// Partition `pending` fork points into disjoint connected components by
/// shared uninstantiated variables (including `left_open` variables in
/// `Partial` mode and indirect connectivity through `sess`'s current bound
/// graph), preserving deterministic original order within and across
/// components.
fn partition_independent_forks<'db>(
    sess: &InferenceSession<'db>,
    db: &'db dyn Db,
    pending: Vec<ForkPoint<'db>>,
) -> Vec<Vec<ForkPoint<'db>>> {
    if pending.len() <= 1 {
        return vec![pending];
    }

    // Build undirected adjacency over every uninstantiated variable (including
    // `left_open`, because `Partial` mode probes forks that share return-type
    // variables across multiple fixation iterations).
    let mut adj: FxHashMap<InferVarId, Vec<InferVarId>> = FxHashMap::default();
    for var in sess.vars.iter().filter(|v| v.instantiation.is_none()) {
        for bound in var.bounds.all() {
            for other in sess.vars_in(db, bound.ty) {
                if other != var.id && sess.var(other).is_some_and(|v| v.instantiation.is_none()) {
                    adj.entry(var.id).or_default().push(other);
                    adj.entry(other).or_default().push(var.id);
                }
            }
        }
    }

    // Assign each uninstantiated variable a component root via BFS over `adj`.
    let mut var_group: FxHashMap<InferVarId, usize> = FxHashMap::default();
    let mut next_group = 0usize;
    for var in sess.vars.iter().filter(|v| v.instantiation.is_none()) {
        if var_group.contains_key(&var.id) {
            continue;
        }
        let group = next_group;
        next_group += 1;
        let mut work = vec![var.id];
        while let Some(cur) = work.pop() {
            if var_group.insert(cur, group).is_some() {
                continue;
            }
            if let Some(neighbors) = adj.get(&cur) {
                work.extend(neighbors.iter().copied());
            }
        }
    }

    // Union-find over the fork points themselves, linking any two fork points
    // that touch the same variable group.
    let n = pending.len();
    let mut parent: Vec<usize> = (0..n).collect();
    let find = |parent: &mut [usize], mut x: usize| {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    };
    let mut group_owner: FxHashMap<usize, usize> = FxHashMap::default();
    for (idx, fp) in pending.iter().enumerate() {
        let mut touched_groups = FxHashSet::default();
        for branch in std::iter::once(&fp.origin).chain(&fp.branches) {
            let lhs = sess.substitute(db, branch.lhs);
            let rhs = sess.substitute(db, branch.rhs);
            for v in sess
                .vars_in(db, lhs)
                .into_iter()
                .chain(sess.vars_in(db, rhs))
            {
                if let Some(&g) = var_group.get(&v) {
                    touched_groups.insert(g);
                }
            }
        }
        for g in touched_groups {
            if let Some(&first_idx) = group_owner.get(&g) {
                let ra = find(&mut parent, first_idx);
                let rb = find(&mut parent, idx);
                if ra != rb {
                    parent[rb] = ra;
                }
            } else {
                group_owner.insert(g, idx);
            }
        }
    }

    let mut buckets: Vec<(usize, Vec<ForkPoint<'db>>)> = Vec::new();
    for (idx, fp) in pending.into_iter().enumerate() {
        let root = find(&mut parent, idx);
        if let Some((_, bucket)) = buckets.iter_mut().find(|(r, _)| *r == root) {
            bucket.push(fp);
        } else {
            buckets.push((root, vec![fp]));
        }
    }
    buckets.into_iter().map(|(_, bucket)| bucket).collect()
}

/// Backtracking DFS over `pending` fork points. Returns [`ForkOutcome::Solved`]
/// after committing the winning branch combination into `sess`,
/// [`ForkOutcome::Contradicted`] only when every branch combination was
/// explored and proved contradictory, or [`ForkOutcome::BudgetExhausted`] when
/// `*budget` reaches zero before refuting every combination.
fn try_resolve_forks<'db>(
    sess: &mut InferenceSession<'db>,
    db: &'db dyn Db,
    policy: &dyn InferencePolicy<'db>,
    pending: &[ForkPoint<'db>],
    budget: &mut usize,
) -> ForkOutcome<'db> {
    let Some((fp, rest)) = pending.split_first() else {
        if sess.fork_points.is_empty() {
            return ForkOutcome::Solved;
        }
        let nested = std::mem::take(&mut sess.fork_points);
        return try_resolve_forks(sess, db, policy, &nested, budget);
    };

    let mut all_declared = !fp.branches.is_empty() || fp.origin.source.is_from_declared_bound();
    let mut first_failure: Option<Constraint<'db>> = None;
    let mut first_non_declared: Option<Constraint<'db>> = None;

    for branch in &fp.branches {
        salsa::Database::unwind_if_revision_cancelled(db);
        if *budget == 0 {
            return ForkOutcome::BudgetExhausted;
        }
        *budget -= 1;

        let mut trial = sess.clone();
        let substituted = Constraint {
            lhs: trial.substitute(db, branch.lhs),
            rhs: trial.substitute(db, branch.rhs),
            ..*branch
        };
        let added = trial.add_constraint(db, policy, substituted);
        if added && !trial.inconsistent && !trial.unsettled {
            trial.incorporate(db, policy);
        }

        if !trial.inconsistent && !trial.unsettled {
            match try_resolve_forks(&mut trial, db, policy, rest, budget) {
                ForkOutcome::Solved => {
                    *sess = trial;
                    return ForkOutcome::Solved;
                }
                ForkOutcome::BudgetExhausted => {
                    if trial.unsettled {
                        sess.unsettled = true;
                    }
                    return ForkOutcome::BudgetExhausted;
                }
                ForkOutcome::Contradicted {
                    all_declared: nested_declared,
                    failure: nested_failure,
                } => {
                    if trial.unsettled {
                        sess.unsettled = true;
                        return ForkOutcome::BudgetExhausted;
                    }
                    let failure = nested_failure.unwrap_or(fp.origin);
                    if !nested_declared {
                        all_declared = false;
                        first_non_declared.get_or_insert(failure);
                    }
                    first_failure.get_or_insert(failure);
                }
            }
        } else {
            if trial.unsettled {
                sess.unsettled = true;
                return ForkOutcome::BudgetExhausted;
            }
            let failure = trial.failure.unwrap_or(fp.origin);
            if !failure.source.is_from_declared_bound() {
                all_declared = false;
                first_non_declared.get_or_insert(failure);
            }
            first_failure.get_or_insert(failure);
        }
    }

    let failure = if all_declared {
        first_failure.or(Some(fp.origin))
    } else {
        first_non_declared.or(Some(fp.origin))
    };
    ForkOutcome::Contradicted {
        all_declared,
        failure,
    }
}

/// Exercises the private fork search and partitioner with a language policy.
#[cfg(feature = "test-utils")]
pub mod test_utils {
    use super::*;

    /// The trial budget used by each connected fork component.
    pub const MAX_FORK_ATTEMPTS: usize = super::MAX_FORK_ATTEMPTS;

    /// Assert the pending component genuinely exhausts the search budget.
    ///
    /// # Panics
    ///
    /// Panics if there is not exactly one component, or if the search
    /// finishes without exhausting its budget.
    pub fn assert_budget_exhaustion<'db>(
        sess: &mut InferenceSession<'db>,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        message: &str,
    ) {
        sess.incorporate(db, policy);
        let pending = std::mem::take(&mut sess.fork_points);
        let components = partition_independent_forks(sess, db, pending);
        assert_eq!(components.len(), 1);
        let mut budget = MAX_FORK_ATTEMPTS;
        let outcome = try_resolve_forks(sess, db, policy, &components[0], &mut budget);
        assert!(
            matches!(outcome, ForkOutcome::BudgetExhausted),
            "{message}, got {outcome:?}"
        );
        assert_eq!(budget, 0);
    }

    /// Assert pending forks are grouped into a single connected component.
    ///
    /// # Panics
    ///
    /// Panics if the pending fork count differs from `expected_pending`
    /// or if the partition has anything other than one component.
    pub fn assert_single_component<'db>(
        sess: &mut InferenceSession<'db>,
        db: &'db dyn Db,
        expected_pending: usize,
        message: &str,
    ) {
        let pending = std::mem::take(&mut sess.fork_points);
        assert_eq!(pending.len(), expected_pending);
        let components = partition_independent_forks(sess, db, pending);
        assert_eq!(components.len(), 1, "{message}");
    }
}
