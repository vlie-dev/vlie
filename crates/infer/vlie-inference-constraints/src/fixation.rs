// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fixing variables: one at a time, as a fresh type variable, or a cycle of
//! them at once.

use vlie_salsa::Db;
use vlie_type_model::{InferVarId, Type, TypeKind};

use super::{Bound, BoundKind, BoundSource, Constraint, InferencePolicy, InferenceSession, Rel};

impl<'db> InferenceSession<'db> {
    /// Fix `id` to `ty` and re-incorporate the consequences.
    pub fn fix(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        id: InferVarId,
        ty: Type<'db>,
    ) {
        let dependent_captures = self.captures_depending_on(db, &[id]);
        let resolved = !matches!(ty.kind(db), TypeKind::Error);
        let informed = resolved && self.is_informed(id);
        let fresh_recursive = resolved
            && self.var(id).is_some_and(|v| {
                v.capture.is_none()
                    && v.bounds.equal.is_empty()
                    && v.bounds.lower.is_empty()
                    && policy.fresh_type_variable(db, self, v) == Some(ty)
            });
        let nullable_var_bounds: Vec<Bound<'db>> = self
            .var(id)
            .into_iter()
            .flat_map(|v| v.bounds.upper.iter().chain(&v.bounds.lower))
            .filter(|b| self.nullable_var_of(db, b.ty).is_some())
            .copied()
            .collect();
        let fixation_source = if informed {
            BoundSource::Incorporated
        } else {
            BoundSource::DeclaredBound
        };
        policy.incorporate_fixation(db, self, id, Bound::equal(ty, fixation_source));
        if let Some(v) = self.var_mut(id) {
            v.instantiation = Some(ty);
        }
        if resolved {
            for b in nullable_var_bounds {
                let other = self.substitute(db, b.ty);
                let (lhs, rhs) = if b.kind == BoundKind::Upper {
                    (ty, other)
                } else {
                    (other, ty)
                };
                let source = self.substituted_source(db, &b, informed);
                self.add_constraint(
                    db,
                    policy,
                    Constraint {
                        lhs,
                        rhs,
                        rel: Rel::SubtypeUnchecked,
                        source,
                    },
                );
            }
        }
        self.substitute_fixed(db, &[id], informed, |vid, kind| {
            fresh_recursive && vid == id && kind == BoundKind::Upper
        });
        self.reincorporate_capture_bounds(db, policy, &dependent_captures);
        self.incorporate(db, policy);
    }

    /// Captures whose wildcard or declared type changes when `fixed` is
    /// instantiated. Follow earlier instantiations as well, so a capture of
    /// `α` where `α := β` still depends on the later fixation of `β`.
    fn captures_depending_on(&self, db: &'db dyn Db, fixed: &[InferVarId]) -> Vec<InferVarId> {
        self.vars
            .iter()
            .filter_map(|var| {
                let capture = var.capture.as_ref()?;
                salsa::Database::unwind_if_revision_cancelled(db);
                let depends = capture
                    .wildcard
                    .inner()
                    .into_iter()
                    .chain(capture.declared)
                    .any(|ty| {
                        let ty = self.substitute(db, ty);
                        fixed.iter().any(|&id| self.mentions(db, ty, id))
                    });
                depends.then_some(var.id)
            })
            .collect()
    }

    /// Whether call-site information constrains `id`, rather than pure
    /// declared bounds alone.
    fn is_informed(&self, id: InferVarId) -> bool {
        self.var(id).is_some_and(|v| {
            v.bounds
                .all()
                .any(|b| b.source != BoundSource::DeclaredBound)
        })
    }

    /// The source `b` carries once a variable its type names is fixed.
    /// Substituting an informed variable's instantiation into another
    /// variable's `DeclaredBound` (`U : T` or `U : List<T>`) carries that
    /// call-site information forward with the same attribution `pair_source`
    /// would assign (`Incorporated` for a variable-to-variable bound,
    /// `IncorporatedFromDeclaredBound` for a compound bound); substituting an
    /// uninformed variable keeps `DeclaredBound`.
    fn substituted_source(&self, db: &'db dyn Db, b: &Bound<'db>, informed: bool) -> BoundSource {
        if b.source != BoundSource::DeclaredBound || !informed {
            b.source
        } else if self.any_var_of(db, b.ty).is_some() {
            BoundSource::Incorporated
        } else {
            BoundSource::IncorporatedFromDeclaredBound
        }
    }

    /// javac's `SubstBounds` for the variables `fixed`, which are
    /// instantiated: rewrites every bound that mentions one of them, which
    /// can expose new ground bounds elsewhere, and queues the result. The
    /// rewritten bound replaces the old one (`UndetVar.substBounds`): the old
    /// one mentions a fixed variable, so it reads as proper, and a variable
    /// resolved from its lower bounds would take its lub with the variable
    /// standing in for the instantiation, which every type argument contains
    /// (`Set<S>` beside `PSet<Annot>` and `Set<Value>`). The bounds of a
    /// variable on a side that `keeps` names stay as they are. `informed`
    /// says whether call-site information constrains the fixed variables.
    fn substitute_fixed(
        &mut self,
        db: &'db dyn Db,
        fixed: &[InferVarId],
        informed: bool,
        keeps: impl Fn(InferVarId, BoundKind) -> bool,
    ) {
        let mut stale: Vec<(InferVarId, Bound<'db>)> = Vec::new();
        self.retain_bounds(|sess, id, b| {
            let kept = !fixed.iter().any(|&f| sess.mentions(db, b.ty, f)) || keeps(id, b.kind);
            if !kept {
                stale.push((id, *b));
            }
            kept
        });
        for (id, b) in stale {
            let ty = self.substitute(db, b.ty);
            // A bound the memo holds is held or queued: none that was removed
            // comes back, since each named a variable fixed since.
            let source = self.substituted_source(db, &b, informed);
            self.push_bound(id, Bound { ty, source, ..b });
        }
    }

    /// Transactionally fixes every `(id, ty)` of a mutually-dependent
    /// upper-bound-only cycle simultaneously, validates every member's
    /// substituted bounds (internal and external) and propagates into
    /// remaining open variables, rolling back if incorporation becomes
    /// inconsistent or unsettled.
    pub(crate) fn try_fix_cycle_group(
        &mut self,
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        pairs: &[(InferVarId, Type<'db>)],
    ) -> bool {
        let mut trial = self.clone();
        let ids: Vec<InferVarId> = pairs.iter().map(|(id, _)| *id).collect();
        let dependent_captures = trial.captures_depending_on(db, &ids);
        let informed = pairs
            .iter()
            .any(|&(id, ty)| !matches!(ty.kind(db), TypeKind::Error) && trial.is_informed(id));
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
        for &(id, ty) in pairs {
            let bounds: Vec<Bound<'db>> = self
                .var(id)
                .into_iter()
                .flat_map(|v| v.bounds.all())
                .filter(|b| !ids.iter().any(|&id| self.mentions(db, b.ty, id)))
                .copied()
                .collect();
            for b in bounds {
                let other = trial.substitute(db, b.ty);
                let (lhs, rel, rhs) = match b.kind {
                    BoundKind::Lower => (other, Rel::Subtype, ty),
                    BoundKind::Upper => (ty, Rel::Subtype, other),
                    BoundKind::Equal => (ty, Rel::Equal, other),
                };
                trial.add_constraint(
                    db,
                    policy,
                    Constraint {
                        lhs,
                        rhs,
                        rel,
                        source: b.source,
                    },
                );
            }
        }
        trial.substitute_fixed(db, &ids, informed, |id, _| ids.contains(&id));
        trial.reincorporate_capture_bounds(db, policy, &dependent_captures);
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
    pub(crate) fn fix_or_retry_fresh(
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
    pub(crate) fn retry_fresh(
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
}
