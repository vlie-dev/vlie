// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Variables resolved as fresh type variables (JLS §18.4's second method).
//!
//! A variable whose upper bounds name itself or a variable depending back on
//! it, the group a cycle `<A extends List<B>, B extends List<A>>` makes, is a
//! fresh type variable bounded by them. Its every use is its upward
//! projection (JLS 4.10.5), the bound with the group's variables as
//! wildcards: `var v = make()` for `<T extends Comparable<T>>` is a
//! `Comparable<? extends Comparable<?>>`, so `v.compareTo(v)` takes no `v`.

use rustc_hash::FxHashMap;
use vlie_inference_constraints::{InferVar, InferenceSession};
use vlie_salsa::{Db, WellKnownType};
use vlie_type_model::{InferVarId, Type, TypeArg, TypeKind};

use crate::resolution::{java_glb, object_type};

/// Whether nothing bounds `var` but from above, and it is no capture's.
pub(crate) fn is_bounded_above_alone(var: &InferVar<'_>) -> bool {
    has_no_lower_type(var, |_| false)
}

/// Whether `var`, no capture's, has no equality and no lower bound but those
/// `is_sibling` names.
fn has_no_lower_type<'db>(var: &InferVar<'db>, is_sibling: impl Fn(Type<'db>) -> bool) -> bool {
    var.capture.is_none()
        && var.bounds.equal.is_empty()
        && var.bounds.lower.iter().all(|b| is_sibling(b.ty))
}

/// The type JLS 18.4's second method gives `var`, as javac's
/// `instantiateAsUninferredVars` makes it, which this decision follows where
/// it departs from the letter: the upward projection of a fresh type variable
/// when the upper bounds lead back to `var` ([`cyclic_projection`]), otherwise
/// the glb of the proper upper bounds, or `Object` with none; its lower bounds
/// are checked against that when the caller incorporates it. A capture
/// variable resolves by its own `CAPTURED` step and has none.
pub(crate) fn type_variable<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
) -> Option<Type<'db>> {
    if var.capture.is_some() {
        return None;
    }
    if let Some(projection) = cyclic_projection(db, sess, var) {
        return Some(projection);
    }
    let mut proper = upper_types(var);
    proper.retain(|t| sess.is_ground(db, *t));
    if proper.is_empty() {
        return object_type(db, sess.view);
    }
    Some(java_glb(db, sess.view, &proper).with_nullability_stripped(db))
}

/// The upward projection of the fresh type variable `var` resolves to when
/// one of its upper bounds is a type that names itself or a variable that
/// depends back on it; `None` when none is.
pub(crate) fn cyclic_projection<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
) -> Option<Type<'db>> {
    let mut projection = Projection {
        db,
        sess,
        group: cycle(db, sess, var).iter().map(|v| v.id).collect(),
        projected: FxHashMap::default(),
    };
    let uppers = projection.upper_types(var);
    if !uppers.iter().any(|t| projection.mentions(*t)) {
        return None;
    }
    let bound = java_glb(db, sess.view, &uppers);
    Some(projection.of(bound, true).with_nullability_stripped(db))
}

/// The fresh type variable of each variable of `var`'s cycle, when `var`
/// reaches another variable through upper bounds that leads back to it, and
/// no type bounds any of them but from above.
pub(crate) fn cycle_instantiations<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
) -> Option<Vec<(InferVarId, Type<'db>)>> {
    let group = cycle(db, sess, var);
    // `A <: B` is kept on `B` as well, and says no more there.
    let is_sibling = |t| {
        sess.var_of(db, t)
            .is_some_and(|o| group.iter().any(|v| v.id == o))
    };
    if group.len() < 2 || !group.iter().all(|v| has_no_lower_type(v, is_sibling)) {
        return None;
    }
    group
        .iter()
        .map(|v| cyclic_projection(db, sess, v).map(|t| (v.id, t)))
        .collect()
}

/// `var`, then each variable upper bounds reach from it that depends back on
/// it.
fn cycle<'a, 'db>(
    db: &'db dyn Db,
    sess: &'a InferenceSession<'db>,
    var: &'a InferVar<'db>,
) -> Vec<&'a InferVar<'db>> {
    let mut group = vec![var];
    let mut next = 0;
    while let Some(&member) = group.get(next) {
        next += 1;
        for other in upper_types(member)
            .into_iter()
            .flat_map(|t| sess.vars_in(db, t))
            .filter_map(|o| sess.var(o))
        {
            if group.iter().all(|v| v.id != other.id) && depends_on(db, sess, other.id, var.id) {
                group.push(other);
            }
        }
    }
    group
}

fn upper_types<'db>(var: &InferVar<'db>) -> Vec<Type<'db>> {
    var.bounds.upper.iter().map(|b| b.ty).collect()
}

/// Whether `from` is `to`, or reaches it through the bounds of open variables
/// (javac's `BOUND` edges).
fn depends_on<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    from: InferVarId,
    to: InferVarId,
) -> bool {
    let mut seen = vec![from];
    let mut next = 0;
    while let Some(&id) = seen.get(next) {
        if id == to {
            return true;
        }
        next += 1;
        let Some(var) = sess.var(id).filter(|v| v.instantiation.is_none()) else {
            continue;
        };
        for o in var.bounds.all().flat_map(|b| sess.vars_in(db, b.ty)) {
            if !seen.contains(&o) {
                seen.push(o);
            }
        }
    }
    false
}

/// The upward projection (JLS 4.10.5) of types that mention the variables of
/// `group`, fresh type variables of one capture step.
struct Projection<'a, 'db> {
    db: &'db dyn Db,
    sess: &'a InferenceSession<'db>,
    group: Vec<InferVarId>,
    /// The projections made, so a type that several others share is read once.
    projected: FxHashMap<(Type<'db>, bool), Type<'db>>,
}

impl<'db> Projection<'_, 'db> {
    /// `t` with each type argument that mentions a variable of the group read
    /// as a wildcard bounded by the argument's own projection. A variable's
    /// projection is that of its upper bound when `expand` allows a level, and
    /// `Object` below it: `List<Z>` for `Z extends List<Z>` is a `List<?
    /// extends List<?>>`, which a cast to `List<String>` can't reach.
    fn of(&mut self, t: Type<'db>, expand: bool) -> Type<'db> {
        let db = self.db;
        if let Some(&projected) = self.projected.get(&(t, expand)) {
            return projected;
        }
        let kind = match t.kind(db) {
            TypeKind::Applied { base, args, outer } => TypeKind::Applied {
                base: *base,
                args: args.iter().map(|a| self.argument(a, expand)).collect(),
                outer: outer.map(|o| self.of(o, expand)),
            },
            TypeKind::Array(elem) => TypeKind::Array(if self.names(*elem) {
                self.upper_bound(*elem, expand)
                    .or_else(|| object_type(db, self.sess.view))
                    .unwrap_or_else(|| Type::new_error(db))
            } else {
                self.of(*elem, expand)
            }),
            TypeKind::Intersection(parts) => {
                TypeKind::Intersection(parts.iter().map(|p| self.of(*p, expand)).collect())
            }
            _ => return t,
        };
        let projected = Type::new(db, kind, t.nullability(db));
        self.projected.insert((t, expand), projected);
        projected
    }

    fn argument(&mut self, argument: &TypeArg<'db>, expand: bool) -> TypeArg<'db> {
        match argument {
            TypeArg::Invariant(t) | TypeArg::Covariant(t) if self.mentions(*t) => {
                let upper = if self.names(*t) {
                    self.upper_bound(*t, expand)
                } else {
                    Some(self.of(*t, expand))
                };
                upper.map_or(TypeArg::Star, TypeArg::Covariant)
            }
            // A fresh type variable has no lower bound, so a `? super` of it
            // has no downward projection to keep.
            TypeArg::Contravariant(t) if self.mentions(*t) => TypeArg::Star,
            other => other.clone(),
        }
    }

    /// The projection of the variable `t`'s upper bound; `None` when that is
    /// `Object`.
    fn upper_bound(&mut self, t: Type<'db>, expand: bool) -> Option<Type<'db>> {
        let db = self.db;
        let var = self.sess.var_of(db, t).filter(|_| expand)?;
        let uppers = self.upper_types(self.sess.var(var)?);
        let bound = (!uppers.is_empty()).then(|| java_glb(db, self.sess.view, &uppers))?;
        (!bound.is_bare(db, WellKnownType::JavaLangObject)).then(|| self.of(bound, false))
    }

    /// The upper bounds of `var` but for the variables of the group it is
    /// below, whose own upper bounds it has too (JLS 18.3.1).
    fn upper_types(&self, var: &InferVar<'db>) -> Vec<Type<'db>> {
        let mut uppers = upper_types(var);
        uppers.retain(|t| !self.names(*t));
        uppers
    }

    /// Whether `t` is a variable of the group.
    fn names(&self, t: Type<'db>) -> bool {
        self.sess
            .var_of(self.db, t)
            .is_some_and(|o| self.group.contains(&o))
    }

    fn mentions(&self, t: Type<'db>) -> bool {
        self.group
            .iter()
            .any(|o| self.sess.mentions(self.db, t, *o))
    }
}
