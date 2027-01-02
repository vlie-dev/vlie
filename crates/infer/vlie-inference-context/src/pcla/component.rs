// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the connected component of a body variable says of it, read from a
//! copy of its constraints that the body's storage never sees.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_inference_constraints::{
    Bound, BoundKind, CompletionMode, InferenceSession, KotlinCompletionMode,
    contains_unresolved_type,
};
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_salsa::{Db, WellKnownType};
use vlie_type_model::{InferVarFlavour, InferVarId, Nullability, Type, TypeKind};

use super::Pcla;

impl<'db> Pcla<'db> {
    /// Copy the connected constraint components of variables into a fresh
    /// candidate system. Unrelated builders in the same body stay separate.
    pub(super) fn component(&self, db: &'db dyn Db, roots: &[InferVarId]) -> InferenceSession<'db> {
        let mut references: FxHashMap<InferVarId, Vec<InferVarId>> = FxHashMap::default();
        for (id, bound) in self.session.pending_bounds() {
            for other in self.session.vars_in(db, bound.ty) {
                references.entry(id).or_default().push(other);
                references.entry(other).or_default().push(id);
            }
        }
        let mut visited = FxHashSet::default();
        let mut work = roots.to_vec();
        while let Some(id) = work.pop() {
            db.unwind_if_revision_cancelled();
            if visited.insert(id) {
                work.extend(references.get(&id).into_iter().flatten().copied());
            }
        }
        let mut candidate = InferenceSession::new(self.session.view);
        candidate.nullable_occurrences = true;
        for var in self.session.vars() {
            if visited.contains(&var.id) {
                candidate.register_var(var.id, var.flavour);
            }
        }
        for (id, bound) in self.session.pending_bounds() {
            if visited.contains(&id) {
                candidate.push_bound(id, bound);
            }
        }
        candidate
    }

    /// Whether a partially completed variable still belongs to another
    /// invocation's open component. An independent proper solution can be
    /// used immediately; connected variables remain open to body constraints.
    pub fn related_to_other_call(&self, db: &'db dyn Db, id: InferVarId) -> bool {
        let owner = self.owner(id);
        self.component(db, &[id])
            .vars()
            .iter()
            .any(|var| self.owner(var.id) != owner)
    }

    /// Test an extension's receiver constraints against the connected body
    /// constraints without committing it or approximating integer literals.
    pub fn receiver_fits(&self, db: &'db dyn Db, bounds: &[(InferVarId, Bound<'db>)]) -> bool {
        if bounds.is_empty() {
            return true;
        }
        let roots: Vec<_> = bounds.iter().map(|(id, _)| *id).collect();
        let mut candidate = self.component(db, &roots);
        for &(id, bound) in bounds {
            candidate.register_var(id, InferVarFlavour::BuilderReceiver);
            candidate.push_bound(id, bound);
        }
        candidate.incorporate(db, &KotlinPolicy);
        !candidate.inconsistent && !candidate.unsettled
    }

    /// A prospective proper argument constraint conflicts with the bounds
    /// already contributed by the body. An earlier erroneous statement
    /// must not make every subsequent invocation inapplicable.
    pub fn argument_conflicts(&self, db: &'db dyn Db, bounds: &[(InferVarId, Bound<'db>)]) -> bool {
        let proper: Vec<_> = bounds
            .iter()
            .copied()
            .filter(|(_, bound)| {
                !bound.ty.has_solver_state(db) && !contains_unresolved_type(db, bound.ty)
            })
            .collect();
        if proper.is_empty() {
            return false;
        }
        let roots: Vec<_> = proper.iter().map(|(id, _)| *id).collect();
        let mut candidate = self.component(db, &roots);
        candidate.incorporate(db, &KotlinPolicy);
        if candidate.inconsistent || candidate.unsettled {
            return false;
        }
        for (id, bound) in proper {
            candidate.register_var(id, InferVarFlavour::BuilderReceiver);
            candidate.push_bound(id, bound);
        }
        candidate.incorporate(db, &KotlinPolicy);
        candidate.inconsistent && !candidate.unsettled
    }

    /// The proper type available from the body's constraints before this
    /// nested callback is analyzed, and whether it is grounded by a lower
    /// or equality bound. A purely upper-constrained variable can type a
    /// callback input but may still narrow in the enclosing body.
    pub fn callback_input_type(
        &self,
        db: &'db dyn Db,
        id: InferVarId,
    ) -> Option<(Type<'db>, bool)> {
        self.session.var(id)?;
        let mut candidate = self.component(db, &[id]);
        candidate.incorporate(db, &KotlinPolicy);
        let lower = candidate.var(id)?.bounds.all().any(|bound| {
            matches!(bound.kind, BoundKind::Lower | BoundKind::Equal)
                && !bound.source.is_from_declared_bound()
                && candidate.is_ground(db, bound.ty)
                && !contains_unresolved_type(db, bound.ty)
        });
        candidate.solve(
            db,
            &KotlinPolicy,
            CompletionMode::Kotlin(KotlinCompletionMode::PclaPostponedCall),
        );
        if candidate.inconsistent || candidate.unsettled {
            return None;
        }
        let ty = candidate.substitute(db, candidate.var(id)?.instantiation?);
        (!contains_unresolved_type(db, ty) && !ty.has_solver_state(db)).then_some((ty, lower))
    }

    /// An open callback result constrained above by Unit already has the
    /// lambda-literal Unit adaptation, before the result variable is fixed.
    pub fn has_unit_upper_bound(&self, db: &'db dyn Db, id: InferVarId) -> bool {
        let mut candidate = self.component(db, &[id]);
        candidate.incorporate(db, &KotlinPolicy);
        candidate.var(id).is_some_and(|var| {
            var.bounds.all().any(|bound| {
                matches!(bound.kind, BoundKind::Upper | BoundKind::Equal)
                    && bound.ty.nullability(db) == Nullability::NotNull
                    && (matches!(bound.ty.kind(db), TypeKind::Unit)
                        || bound.ty.is_bare(db, WellKnownType::KotlinUnit))
            })
        })
    }
}
