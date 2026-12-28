// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin's inference policy, after K2's `resolution.common` constraint system.
//!
//! The engine (`infer/mod.rs`), bound representation (`infer/bounds.rs`), and
//! neutral structural reduction/resolution helpers (`infer/constraints/mod.rs`)
//! are shared with Java; Kotlin's own rules live here:
//!
//! - **Nullability is significant.** K2's `ConstraintInjector` keeps `String`
//!   and `String?` apart, so ground checks compare types as-is, nullable
//!   inference variables (`α?`) reduce directly, and a `Nothing?` lower bound
//!   makes the resolved type nullable.
//! - **No boxing.** Kotlin has no primitive/boxed split at the type level, so
//!   compatibility (`S → T`) is plain subtyping.
//! - **Declaration-site variance.** Bare arguments at `out`/`in` parameters
//!   relax under subtyping via `ReductionOptions::declaration_site_variance`.
//!
//! - **Default upper bound.** `kotlin.Any?` (and unannotated Java `Object` /
//!   platform `kotlin.Any!`) is filtered from declared upper bounds in
//!   `initial_bounds`, while explicit non-null `kotlin.Any` is kept.
//! - **Complete incorporation.** `InferenceSession::incorporate` propagates
//!   inter-variable bounds on both sides and substitutes proper equalities
//!   into all bounds mentioning them.
//!
//! Scheduling follows K2's `VariableReadinessCalculator` lexicographic
//! readiness qualities (`FixationReadiness`), breaking ties by declaration
//! order. Resolution prefers equality, then the least upper bound of lower
//! bounds, then the first upper bound, settling integer literal types after
//! resolution.

use std::cmp::Reverse;

use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_types::{InferVarId, Nullability, Type, TypeKind};

use crate::kotlin_view;
use crate::subtype_checker::SubtypeChecker;
use crate::subtype_checker::integer_literal::{default_type, is_integer_type};

use super::bounds::{Bound, BoundSource};
use super::constraints::{
    ReductionOptions, captured_type, has_unreadable_bounds, preferring_proper, reduce_structural,
    reduce_var_bound, resolve_lower_lub,
};
use super::{Constraint, InferVar, InferencePolicy, InferenceSession, Rel, Resolution, StepSet};

mod readiness;

const KOTLIN_REDUCTION: ReductionOptions = ReductionOptions {
    declaration_site_variance: true,
    strict_wildcard_containment: false,
    skip_nested_functional_return: false,
};

/// K2 inference policy.
pub(crate) struct KotlinPolicy;

impl KotlinPolicy {
    /// Reduction after Kotlin's pre-rewrite arms (`IntegerLiteral`,
    /// `TypeParam <: α?`, `T & Any`).
    fn reduce_core<'db>(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        c: Constraint<'db>,
        out: &mut Vec<(InferVarId, Bound<'db>)>,
    ) -> bool {
        // `Error` carries no information; constraining on it would let a
        // missing fact masquerade as a bound.
        if matches!(c.lhs.kind(db), TypeKind::Error) || matches!(c.rhs.kind(db), TypeKind::Error) {
            return true;
        }
        if c.lhs == c.rhs {
            return true;
        }

        let is_ground = sess.is_ground(db, c.lhs) && sess.is_ground(db, c.rhs);

        // Kotlin has no primitive/boxed split at the type level, so
        // compatibility is plain subtyping for non-ground constraints.
        let c = if c.rel == Rel::Compatible && !is_ground {
            Constraint {
                rel: Rel::Subtype,
                ..c
            }
        } else {
            c
        };

        if let Some(holds) = reduce_nullable_variable(db, sess, c, out) {
            return holds;
        }

        if reduce_var_bound(db, sess, c, out) {
            return true;
        }

        if is_ground {
            return reduce_ground_kotlin(db, sess.view, c);
        }

        // In Kotlin, `Array<T>` is a subtype of `kotlin.Any`.
        if c.rel == Rel::Subtype
            && matches!(c.lhs.kind(db), TypeKind::Array(_))
            && let TypeKind::Applied { base, .. } = c.rhs.kind(db)
            && is_kotlin_any(db, *base)
        {
            return true;
        }

        reduce_structural(self, db, sess, c, KOTLIN_REDUCTION, out)
    }
}

impl<'db> InferencePolicy<'db> for KotlinPolicy {
    fn initial_bounds(
        &self,
        db: &'db dyn Db,
        _var: &InferVar<'db>,
        declared: &[Type<'db>],
    ) -> Vec<Bound<'db>> {
        declared
            .iter()
            .filter(|b| !is_default_upper_bound(db, **b))
            .map(|b| Bound::upper(*b, BoundSource::DeclaredBound))
            .collect()
    }

    fn reduce(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        c: Constraint<'db>,
        out: &mut Vec<(InferVarId, Bound<'db>)>,
    ) -> bool {
        // An untyped constant is comparable with whatever it turns out to be,
        // so `T : Comparable<T>` leaves `mx(1, 2)` a `Long` where one is
        // expected. To any other class or array it is an `Int`.
        if let TypeKind::IntegerLiteral(constant) = c.lhs.kind(db) {
            if let TypeKind::Applied { base, args, .. } = c.rhs.kind(db)
                && base.is(db, WellKnownType::KotlinComparable)
                && let [arg] = &**args
            {
                return arg.inner().is_none_or(|compared| {
                    let rhs = compared;
                    self.reduce(db, sess, Constraint { rhs, ..c }, out)
                });
            }
            // A class file's `vararg other: T` is a Java array of `T`.
            if !sess.is_ground(db, c.rhs) && !matches!(c.rhs.kind(db), TypeKind::InferVar { .. }) {
                let lhs = default_type(db, sess.view, *constant);
                return self.reduce(db, sess, Constraint { lhs, ..c }, out);
            }
        }
        // A `T` that can hold null is an `α?` exactly where `T & Any` is an
        // `α`.
        if matches!(c.rhs.kind(db), TypeKind::InferVar { .. })
            && c.rhs.nullability(db) == Nullability::Nullable
            && matches!(c.lhs.kind(db), TypeKind::TypeParam { .. })
        {
            let lhs = kotlin_view::non_null(db, sess.view, c.lhs);
            return self.reduce_core(db, sess, Constraint { lhs, ..c }, out);
        }
        // `T & Any` is a type exactly where `T` is that type made nullable.
        if let TypeKind::Intersection(parts) = c.lhs.kind(db)
            && let [variable, any] = &**parts
            && any.is_bare(db, WellKnownType::KotlinAny)
            && matches!(variable.kind(db), TypeKind::InferVar { .. })
        {
            let lhs = *variable;
            let rhs = crate::context::nullable_type(db, c.rhs);
            let rel = if c.rel == Rel::Equal {
                Rel::Subtype
            } else {
                c.rel
            };
            return self.reduce(db, sess, Constraint { lhs, rhs, rel, ..c }, out);
        }
        self.reduce_core(db, sess, c, out)
    }

    /// K2's `VariableFixationFinder`: fix the variable of greatest
    /// [`readiness::FixationReadiness`], computed lexicographically across K2's
    /// readiness qualities. Ties go to declaration order, as K2's `maxByOrNull`
    /// chooses the earliest candidate. Only when no open variable has any
    /// proper non-declared constraint does a proper declared upper bound break
    /// ties ahead of wholly unbounded variables.
    fn next_to_fix(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
    ) -> Option<(InferVarId, StepSet)> {
        let any_proper = sess
            .open_vars()
            .any(|v| readiness::fixation_readiness(db, sess, v).has_proper_constraints);
        sess.open_vars()
            .enumerate()
            .max_by_key(|(i, v)| {
                let r = readiness::fixation_readiness(db, sess, v);
                let declared_fallback =
                    !any_proper && readiness::has_proper_declared_upper_bound(db, sess, v);
                (r, declared_fallback, Reverse(*i))
            })
            .map(|(_, v)| (v.id, StepSet::Eq))
    }

    fn resolve(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        var: &InferVar<'db>,
        steps: StepSet,
    ) -> Resolution<'db> {
        let resolved = resolve_kotlin(db, sess, var, steps);
        match resolved {
            Resolution::Solved(t) => Resolution::Solved(settled_literal(db, sess, var, t)),
            unsolved => unsolved,
        }
    }

    fn approximate(&self, _db: &'db dyn Db, t: Type<'db>) -> Type<'db> {
        t
    }
}

/// Kotlin resolution steps: capture, equality, lower-bound `lub` (preserving
/// `Nothing?` nullability), then first upper bound.
fn resolve_kotlin<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    steps: StepSet,
) -> Resolution<'db> {
    if let Some(capture) = &var.capture {
        if steps < StepSet::All {
            return Resolution::NoBound;
        }
        return Resolution::Solved(captured_type(db, sess, var.id, capture));
    }
    let equalities = preferring_proper(db, sess, &var.bounds.equal);
    if let Some(eq) = equalities.first() {
        return Resolution::Solved(*eq);
    }
    let lowers = preferring_proper(db, sess, &var.bounds.lower);
    if steps >= StepSet::EqLower && !lowers.is_empty() {
        let lub = resolve_lower_lub(db, sess.view, &lowers);
        if matches!(lub.kind(db), TypeKind::Error) {
            return Resolution::Failed;
        }
        // The lub leaves the null type out, but Kotlin's `null` is
        // `Nothing?`, whose lower bound makes the variable nullable:
        // `T :> Nothing?, T :> Int` resolves `T = Int?`.
        if lowers.iter().any(|t| {
            matches!(t.kind(db), TypeKind::Never) && t.nullability(db) == Nullability::Nullable
        }) {
            return Resolution::Solved(kotlin_nullable(db, sess.view, lub));
        }
        return Resolution::Solved(lub);
    }
    if steps >= StepSet::All
        && let Some(upper) = preferring_proper(db, sess, &var.bounds.upper)
            .first()
            .copied()
    {
        if matches!(upper.kind(db), TypeKind::Error) {
            return Resolution::Failed;
        }
        return Resolution::Solved(upper);
    }
    Resolution::NoBound
}

/// Whether `ty` is Kotlin's implicit default upper bound (`kotlin.Any?`,
/// platform `kotlin.Any!`, or `java.lang.Object`). Explicit non-null
/// `kotlin.Any` (`<T : Any>`) is a real constraint and returns `false`.
fn is_default_upper_bound<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    (ty.is_bare(db, WellKnownType::KotlinAny) && ty.nullability(db) != Nullability::NotNull)
        || ty.is_bare(db, WellKnownType::JavaLangObject)
}

/// Whether `tid` is `kotlin.Any`.
fn is_kotlin_any<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
    let fqn = tid.fqn(db);
    fqn.package.as_str() == "kotlin"
        && fqn.class_path.len() == 1
        && fqn.class_path[0].as_str() == "Any"
}

/// Reduce a constraint with Kotlin's `α?` on one side, or answer `None` for
/// any other. `S <: α?` holds for `null` whatever `α` is, so it bounds `α` by
/// the non-null part of `S`; `α? <: T` needs a `T` that takes `null` and
/// bounds `α` by it; and an equality is both. Two variables bound each other
/// as they are written.
fn reduce_nullable_variable<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    c: Constraint<'db>,
    out: &mut Vec<(InferVarId, Bound<'db>)>,
) -> Option<bool> {
    let (lhs, rhs) = (
        sess.nullable_var_of(db, c.lhs),
        sess.nullable_var_of(db, c.rhs),
    );
    if lhs.is_none() && rhs.is_none() {
        return None;
    }
    let takes_null = |t: Type<'db>| {
        t.nullability(db) != Nullability::NotNull
            || matches!(
                t.kind(db),
                TypeKind::TypeParam { .. } | TypeKind::InferVar { .. }
            )
    };
    let non_null = |t: Type<'db>| Type::new(db, t.kind(db).clone(), Nullability::NotNull);
    // Two nullable variables relate as the variables do.
    if let (Some(a), Some(b)) = (lhs, rhs) {
        let b = sess.var_type(db, b);
        out.push((
            a,
            match c.rel {
                Rel::Equal => Bound::equal(b, c.source),
                Rel::Subtype | Rel::Compatible => Bound::upper(b, c.source),
            },
        ));
        return Some(true);
    }
    if let Some(var) = lhs {
        if !takes_null(c.rhs) {
            return Some(false);
        }
        match sess.var_of(db, c.rhs) {
            Some(above) => out.push((above, Bound::lower(c.lhs, c.source))),
            None => out.push((var, Bound::upper(c.rhs, c.source))),
        }
        if c.rel == Rel::Equal {
            out.push((var, Bound::lower(non_null(c.rhs), c.source)));
        }
    }
    if let Some(var) = rhs {
        if c.rel == Rel::Equal {
            if !takes_null(c.lhs) {
                return Some(false);
            }
            match sess.var_of(db, c.lhs) {
                Some(above) => out.push((above, Bound::lower(c.rhs, c.source))),
                None => out.push((var, Bound::upper(c.lhs, c.source))),
            }
        }
        out.push((var, Bound::lower(non_null(c.lhs), c.source)));
    }
    Some(true)
}

/// Decide a ground constraint under Kotlin's rules: nullability is part of the
/// question, so both sides are compared as they are.
fn reduce_ground_kotlin<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    c: Constraint<'db>,
) -> bool {
    if has_unreadable_bounds(db, c.lhs) || has_unreadable_bounds(db, c.rhs) {
        return true;
    }
    let mut checker = SubtypeChecker::new(db, view);
    // A platform type `T!` is any type from `T` to `T?`, so it is a subtype
    // of what its lower bound `T` is one of.
    let lower = |t: Type<'db>| {
        if t.nullability(db) == Nullability::Unknown {
            Type::new(db, t.kind(db).clone(), Nullability::NotNull)
        } else {
            t
        }
    };
    let mut is_subtype = |sub: Type<'db>, sup: Type<'db>| checker.is_subtype(lower(sub), sup);
    match c.rel {
        Rel::Subtype => is_subtype(c.lhs, c.rhs),
        Rel::Equal => is_subtype(c.lhs, c.rhs) && is_subtype(c.rhs, c.lhs),
        Rel::Compatible => checker.is_assignable(c.lhs, c.rhs),
    }
}

/// `ty` as Kotlin's nullable type: a JVM primitive as the nullable Kotlin
/// class it stands for (`int` as `Int?`), and `Nothing` as `Nothing?`.
fn kotlin_nullable<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    let ty = match ty.kind(db) {
        TypeKind::Primitive(primitive) => {
            crate::kotlin_view::builtin(db, view, primitive.kotlin_name())
        }
        // A literal that meets `null` takes its default type first.
        TypeKind::IntegerLiteral(constant) => default_type(db, view, *constant),
        _ => ty,
    };
    match ty.kind(db) {
        TypeKind::Error | TypeKind::Unit => ty,
        kind => Type::new(db, kind.clone(), Nullability::Nullable),
    }
}

/// `solution`, with an integer literal type settled as K2 approximates one:
/// the integer type an upper bound of `var` names, `Long` for `val x: Long =
/// id(1)`, and otherwise its default type.
fn settled_literal<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    solution: Type<'db>,
) -> Type<'db> {
    let TypeKind::IntegerLiteral(constant) = solution.kind(db) else {
        return solution;
    };
    var.bounds
        .upper
        .iter()
        .map(|b| Type::new(db, b.ty.kind(db).clone(), Nullability::NotNull))
        .find(|t| is_integer_type(db, *t, constant.unsigned))
        .unwrap_or_else(|| default_type(db, sess.view, *constant))
}

#[cfg(test)]
mod tests;
