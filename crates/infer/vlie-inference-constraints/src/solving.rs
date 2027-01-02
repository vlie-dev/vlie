// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The solve loop: releasing stuck constraints, choosing the next variable and
//! resolving it.

use vlie_salsa::Db;
use vlie_type_model::{InferVarId, Type, TypeKind};

use super::session::Stuck;
use super::{
    BoundSource, CompletionMode, Constraint, InferencePolicy, InferenceSession,
    KotlinCompletionMode, Resolution, StepSet, forks,
};

impl<'db> InferenceSession<'db> {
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
        let open: Vec<InferVarId> = inputs.into_iter().filter(|i| self.is_open(*i)).collect();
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

    /// Reduces each stuck atom whose inputs are all instantiated, or every
    /// one when `all`, and incorporates what they say. Whether any was.
    fn release_stuck(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        all: bool,
    ) -> bool {
        let (ready, waiting): (Vec<Stuck<'db>>, Vec<Stuck<'db>>) = std::mem::take(&mut self.stuck)
            .into_iter()
            .partition(|s| all || !s.inputs.iter().any(|i| self.is_open(*i)));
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
        self.track_unchecked = prev_track;
        true
    }

    /// Whether `id` currently holds at least one proper (ground) non-declared
    /// bound (from call arguments, target, receiver, explicit argument, or
    /// incorporation with call-site information).
    fn has_proper_call_bound(&self, db: &'db dyn Db, id: InferVarId) -> bool {
        self.var(id).is_some_and(|v| {
            v.bounds
                .all()
                .any(|b| b.source != BoundSource::DeclaredBound && self.is_ground(db, b.ty))
        })
    }

    /// Completes the system as far as `mode` asks: incorporates the bounds,
    /// resolves or probes the fork points, reduces each stuck atom whose
    /// inputs are known, and fixes one variable after the other in the order
    /// the policy schedules them.
    pub fn solve(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        mode: CompletionMode,
    ) {
        if mode.fixes_uninferred_to_error() {
            self.left_open.clear();
        }
        self.incorporate(db, policy);
        let partial = mode == CompletionMode::Kotlin(KotlinCompletionMode::Partial);
        // K2's `Partial` mode probes the forks and reads the variables it may
        // not fix again whenever the bounds may have changed.
        let mut stale = partial;
        loop {
            salsa::Database::unwind_if_revision_cancelled(db);
            if self.unsettled {
                return;
            }
            if !partial {
                forks::resolve_fork_points(self, db, policy);
            } else if stale {
                forks::check_fork_satisfiability(self, db, policy);
            }
            if self.unsettled {
                return;
            }
            if stale {
                let related = self.return_type_related_vars(db);
                self.left_open.extend(related);
                let undecided = forks::pending_fork_vars(self, db);
                self.left_open.extend(undecided);
                stale = false;
            }
            // What a stuck atom says can add fork points, which come before
            // the next variable, as in K2's `ConstraintSystemCompleter`.
            if self.release_stuck(db, policy, false) {
                stale = partial;
                continue;
            }
            let Some((id, steps)) = policy.next_to_fix(db, self) else {
                // Nothing left to fix while an atom is still stuck: a cycle
                // of inputs, or inputs left open for the enclosing call. Its
                // constraints are reduced now, against what is known.
                if self.release_stuck(db, policy, true) {
                    stale = partial;
                    continue;
                }
                break;
            };
            if self.fix_next(db, policy, mode, id, steps) {
                stale = partial;
            }
        }
        if mode.fixes_uninferred_to_error() {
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
        if matches!(mode, CompletionMode::Kotlin(k2) if k2 != KotlinCompletionMode::Full)
            && !self.has_proper_call_bound(db, id)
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
            if steps == StepSet::All {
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
                    return self.give_up(db, policy, mode, id);
                }
                // Java `Applicability` never takes `StepSet::All` (`UPPER`);
                // K2 modes escalate through `All` (with `UntilFirstLambda`
                // filtering postponed-output upper bounds above).
                Resolution::NoBound => match steps
                    .escalate()
                    .filter(|next| mode != CompletionMode::Applicability || *next < StepSet::All)
                {
                    Some(next) => steps = next,
                    None => return self.give_up(db, policy, mode, id),
                },
            }
        }
    }

    /// Ends the search for an instantiation of `id`: `Error` in a mode that
    /// leaves nothing open, and otherwise a variable left for the enclosing
    /// call. A missing fact must not become a wrong one, so Java's implicit
    /// `Object` bound (JLS 18.1.3) is deliberately not adopted. Whether `id`
    /// was instantiated.
    fn give_up(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        mode: CompletionMode,
        id: InferVarId,
    ) -> bool {
        let fixed = mode.fixes_uninferred_to_error();
        if fixed {
            self.fix(db, policy, id, Type::new_error(db));
        } else {
            self.left_open.insert(id);
        }
        fixed
    }
}
