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

use rustc_hash::FxHashMap;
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
enum ForkOutcome<'db> {
    /// A consistent branch combination was found and committed to the session.
    Solved,
    /// Every branch combination in the component was explored and proved
    /// contradictory: the first failure of the call's own constraints, or of a
    /// declared bound when every branch failed for one.
    Contradicted(Constraint<'db>),
    /// The search stopped before disproving every branch combination, at
    /// `MAX_FORK_ATTEMPTS` or at a branch that left the session unsettled;
    /// neither consistent nor proved inconsistent.
    Undecided,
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
        let mut budget = MAX_FORK_ATTEMPTS;
        match try_resolve_forks(sess, db, policy, &component, &mut budget) {
            ForkOutcome::Contradicted(failure) => {
                sess.contradict(failure);
                return;
            }
            ForkOutcome::Undecided if sess.unsettled => return,
            // Search reached the per-component trial cap before disproving
            // every branch combination: fail closed without marking
            // `inconsistent` or fabricating attribution.
            ForkOutcome::Solved | ForkOutcome::Undecided => {}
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
            ForkOutcome::Contradicted(failure) => {
                sess.contradict(failure);
                return;
            }
            ForkOutcome::Undecided if probe.unsettled => {
                sess.unsettled = true;
                return;
            }
            // Exhausted search did not prove unsatisfiability: do not
            // reject the candidate prematurely (`REQ-8499`).
            ForkOutcome::Solved | ForkOutcome::Undecided => {}
        }
    }
}

/// The variables a branch of a pending fork point constrains. Fixing one
/// from the bounds it holds would decide the fork, which `Partial` mode leaves
/// to the enclosing call, so K2's `VariableFixationFinder` forbids it
/// (`hasUnprocessedConstraintsInForks`).
pub(super) fn pending_fork_vars<'db>(
    sess: &InferenceSession<'db>,
    db: &'db dyn Db,
) -> Vec<InferVarId> {
    let branches = sess.fork_points.iter().flat_map(|fork| &fork.branches);
    branches
        .flat_map(|branch| [branch.lhs, branch.rhs])
        .flat_map(|side| sess.vars_in(db, sess.substitute(db, side)))
        .collect()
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

    // Assign each uninstantiated variable (including `left_open`, because
    // `Partial` mode probes forks that share return-type variables across
    // multiple fixation iterations) the group of variables it reaches.
    let edges = sess.open_edges(db);
    let mut group_of: FxHashMap<InferVarId, usize> = FxHashMap::default();
    for (group, var) in sess.vars.iter().enumerate() {
        if var.instantiation.is_some() || group_of.contains_key(&var.id) {
            continue;
        }
        let mut work = vec![var.id];
        while let Some(id) = work.pop() {
            salsa::Database::unwind_if_revision_cancelled(db);
            if group_of.insert(id, group).is_none()
                && let Some(next) = edges.get(&id)
            {
                work.extend(next);
            }
        }
    }

    // Two fork points that touch one group of variables belong together, and
    // so does every one either was put together with before.
    let mut component: Vec<usize> = (0..pending.len()).collect();
    let mut size = vec![1; pending.len()];
    let mut owner_of: FxHashMap<usize, usize> = FxHashMap::default();
    for (idx, fork) in pending.iter().enumerate() {
        salsa::Database::unwind_if_revision_cancelled(db);
        for constraint in std::iter::once(&fork.origin).chain(&fork.branches) {
            for side in [constraint.lhs, constraint.rhs] {
                for var in sess.vars_in(db, sess.substitute(db, side)) {
                    let Some(&group) = group_of.get(&var) else {
                        continue;
                    };
                    let first = *owner_of.entry(group).or_insert(idx);
                    let mut joined = component_root(&mut component, first);
                    let mut own = component_root(&mut component, idx);
                    if joined == own {
                        continue;
                    }
                    if size[joined] < size[own] {
                        std::mem::swap(&mut joined, &mut own);
                    }
                    component[own] = joined;
                    size[joined] += size[own];
                }
            }
        }
    }

    let mut components: Vec<Vec<ForkPoint<'db>>> = Vec::new();
    let mut slots = vec![None; component.len()];
    for (index, fork) in pending.into_iter().enumerate() {
        let root = component_root(&mut component, index);
        let slot = *slots[root].get_or_insert_with(|| {
            components.push(Vec::new());
            components.len() - 1
        });
        components[slot].push(fork);
    }
    components
}

/// The representative of a fork component, shortening its path as we walk.
fn component_root(parent: &mut [usize], mut index: usize) -> usize {
    while parent[index] != index {
        parent[index] = parent[parent[index]];
        index = parent[index];
    }
    index
}

/// Backtracking DFS over `pending` fork points. Returns [`ForkOutcome::Solved`]
/// after committing the winning branch combination into `sess`,
/// [`ForkOutcome::Contradicted`] only when every branch combination was
/// explored and proved contradictory, or [`ForkOutcome::Undecided`] when
/// `*budget` reaches zero before refuting every combination, or a branch
/// leaves the session unsettled, as `sess` is then too.
fn try_resolve_forks<'db>(
    sess: &mut InferenceSession<'db>,
    db: &'db dyn Db,
    policy: &dyn InferencePolicy<'db>,
    pending: &[ForkPoint<'db>],
    budget: &mut usize,
) -> ForkOutcome<'db> {
    let Some((fork, rest)) = pending.split_first() else {
        if sess.fork_points.is_empty() {
            return ForkOutcome::Solved;
        }
        let nested = std::mem::take(&mut sess.fork_points);
        return try_resolve_forks(sess, db, policy, &nested, budget);
    };

    let mut reported: Option<Constraint<'db>> = None;
    for branch in &fork.branches {
        salsa::Database::unwind_if_revision_cancelled(db);
        if *budget == 0 {
            return ForkOutcome::Undecided;
        }
        *budget -= 1;

        let mut trial = sess.clone();
        let substituted = Constraint {
            lhs: trial.substitute(db, branch.lhs),
            rhs: trial.substitute(db, branch.rhs),
            ..*branch
        };
        trial.add_constraint(db, policy, substituted);
        trial.incorporate(db, policy);
        let outcome = if trial.unsettled {
            ForkOutcome::Undecided
        } else if trial.inconsistent {
            ForkOutcome::Contradicted(trial.failure.unwrap_or(fork.origin))
        } else {
            try_resolve_forks(&mut trial, db, policy, rest, budget)
        };
        match outcome {
            ForkOutcome::Solved => {
                *sess = trial;
                return ForkOutcome::Solved;
            }
            ForkOutcome::Undecided => {
                sess.unsettled = trial.unsettled;
                return ForkOutcome::Undecided;
            }
            ForkOutcome::Contradicted(failure) => {
                let from_declared = |c: &Constraint<'db>| c.source.is_from_declared_bound();
                if reported.is_none_or(|kept| from_declared(&kept) && !from_declared(&failure)) {
                    reported = Some(failure);
                }
            }
        }
    }
    ForkOutcome::Contradicted(reported.unwrap_or(fork.origin))
}
