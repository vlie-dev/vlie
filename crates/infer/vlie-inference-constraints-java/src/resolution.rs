// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolution of one variable from its bounds (JLS §18.4).

use rustc_hash::FxHashSet;
use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_inference_constraints::constraints::{
    canonical_type_key, captured_type, collect_type_variable_owners, preferring_proper,
    resolve_lower_lub,
};
use vlie_inference_constraints::{InferVar, InferenceSession, Resolution, StepSet};
use vlie_salsa::Db;
use vlie_type_model::{Nullability, Type, TypeKind};
use vlie_type_relations::SubtypeChecker;

use crate::fresh;

/// The instantiation of `var` by the steps `steps` allows.
///
/// A Java type has no nullness (JLS 4.1), so the type a variable resolves to
/// has the platform nullability, whatever its bounds came from: `T` inferred
/// from the boxed `1` of `of(1)` is the `Integer` that a later `insert(0,
/// null)` passes `null` to.
pub(crate) fn resolve<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    steps: StepSet,
) -> Resolution<'db> {
    match by_steps(db, sess, var, steps) {
        // A variable bounded from above alone whose bounds name itself,
        // `T extends Comparable<T>` with nothing else said, has no
        // instantiation from proper bounds that meets them, which is JLS
        // 18.4's first method failing: it resolves by the second, as a fresh
        // type variable ([`fresh::cyclic_projection`]), with every proper
        // bound beside the recursive one. One an equality or a lower bound
        // names resolves through it, and a thrown one as
        // `RuntimeException`.
        Resolution::Solved(t) => {
            let projection = (!var.throws && fresh::is_bounded_above_alone(var))
                .then(|| fresh::cyclic_projection(db, sess, var))
                .flatten();
            Resolution::Solved(projection.unwrap_or_else(|| t.with_nullability_stripped(db)))
        }
        // JLS 18.4: with no proper bound at all, the glb of the upper
        // bounds is the implicit `Object` (REQ-9764). A variable an
        // error-typed argument or target would have informed is dropped
        // after the solve as blind, so it still stays unresolved
        // (REQ-2415).
        Resolution::NoBound if steps >= StepSet::All => {
            object_type(db, sess.view).map_or(Resolution::NoBound, Resolution::Solved)
        }
        other => other,
    }
}

/// §18.4 Java resolution steps (`CAPTURED`, `EQ`, `LOWER`, `THROWS`, `UPPER`).
///
/// Java rejects a primitive instantiation, because a Java argument is boxed
/// before it bounds a variable, so a primitive there means the bounds were
/// wrong (`NoUniqueMinimalInstanceExists`).
fn by_steps<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    steps: StepSet,
) -> Resolution<'db> {
    // JLS 18.4: a variable of a capture bound resolves to a fresh capture of
    // its wildcard, by the `CAPTURED` step alone, which comes last.
    if let Some(capture) = &var.capture {
        if steps < StepSet::All {
            return Resolution::NoBound;
        }
        return Resolution::Solved(captured_type(db, sess, var.id, capture));
    }
    let usable = |t: Type<'db>| match t.kind(db) {
        TypeKind::Error | TypeKind::Primitive(_) => Resolution::Failed,
        _ => Resolution::Solved(t),
    };
    let mut lowers = preferring_proper(db, sess, &var.bounds.lower);
    // A Java lower bound of the null type, from `() -> null`, or of a body
    // that only throws, says nothing about the variable (JLS 15.27.3), so the
    // variable resolves from its other bounds, as javac's does.
    lowers.retain(|t| !matches!(t.kind(db), TypeKind::Never));
    let proper_lower = lowers.iter().any(|t| sess.is_ground(db, *t));
    // javac's `EQ` step accepts a proper equality alone; an equality with
    // another open variable waits while a proper lower bound can resolve the
    // variable by the `LOWER` step, so `α = β` beside `α :> Integer` makes
    // `α` an `Integer`, which `β` then equals, rather than `α` the variable
    // `β`.
    if let Some(&eq) = preferring_proper(db, sess, &var.bounds.equal).first()
        && (sess.is_ground(db, eq) || !proper_lower)
    {
        return usable(eq);
    }
    // JLS 18.4: a `throws α` variable with no proper lower bound resolves to
    // `RuntimeException` when that is a subtype of each proper upper bound,
    // so a lambda that throws nothing checked makes the call throw nothing
    // checked.
    if var.throws
        && steps >= StepSet::All
        && !proper_lower
        && let Some(runtime) = class_type(db, sess.view, "RuntimeException")
    {
        let mut checker = SubtypeChecker::new(db, sess.view);
        if var
            .bounds
            .upper
            .iter()
            .filter(|b| sess.is_ground(db, b.ty))
            .all(|b| checker.is_subtype(runtime, b.ty.with_nullability_stripped(db)))
        {
            return Resolution::Solved(runtime);
        }
    }
    if steps >= StepSet::EqLower && !lowers.is_empty() {
        // `A <: B` with `B <: List<A>` bounds `B` by no type from below: the
        // two resolve together as fresh type variables in the last step.
        if steps < StepSet::All
            && !proper_lower
            && fresh::cycle_instantiations(db, sess, var).is_some()
        {
            return Resolution::NoBound;
        }
        return usable(resolve_lower_lub(db, sess.view, &lowers));
    }
    if steps >= StepSet::All {
        let uppers = preferring_proper(db, sess, &var.bounds.upper);
        if !uppers.is_empty() {
            return usable(java_glb(db, sess.view, &uppers));
        }
    }
    Resolution::NoBound
}

/// The greatest lower bound of `uppers`, at least one type (JLS 5.1.10): each
/// bound no other bound is a subtype of, `Object` dropped beside any other, and
/// an intersection when more than one remains.
pub(crate) fn java_glb<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    uppers: &[Type<'db>],
) -> Type<'db> {
    // Sort by deterministic structural key so incomparable upper bounds always
    // yield the same canonical intersection regardless of arrival order
    // (REQ-2403).
    let mut candidates = uppers.to_vec();
    candidates.sort_by_cached_key(|&t| canonical_type_key(db, t));

    // A type variable anywhere in proper bounds is one the inferred code
    // declares, a fixed type there (JLS 18.4): no other bound lies below it
    // through its own bound, and a wildcard such as `Box<?>` is not contained
    // by `Box<E>`, so `glb(Box<?>, Box<E>)` is `Box<E>` and `glb(B, T)` is `T`.
    let mut rigid = FxHashSet::default();
    for &upper in &candidates {
        collect_type_variable_owners(db, upper, &mut rigid);
    }
    let mut checker = SubtypeChecker::with_rigid(db, view, rigid);
    let mut minimal: Vec<Type<'db>> = Vec::new();
    for candidate in candidates {
        salsa::Database::unwind_if_revision_cancelled(db);
        let stripped = candidate.with_nullability_stripped(db);
        if minimal
            .iter()
            .any(|kept| checker.is_subtype(kept.with_nullability_stripped(db), stripped))
        {
            continue;
        }
        minimal.retain(|kept| !checker.is_subtype(stripped, kept.with_nullability_stripped(db)));
        minimal.push(candidate);
    }
    if let [only] = minimal.as_slice() {
        return *only;
    }
    Type::new(
        db,
        TypeKind::Intersection(minimal.into_boxed_slice()),
        Nullability::NotNull,
    )
}

/// `java.lang.Object` at Java's platform nullability, when it can be read.
pub(crate) fn object_type<'db>(db: &'db dyn Db, view: ClassViewKey<'db>) -> Option<Type<'db>> {
    class_type(db, view, "Object")
}

/// The class `name` of `java.lang`, which declares no type parameters, at
/// Java's platform nullability, when it can be read.
fn class_type<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, name: &str) -> Option<Type<'db>> {
    resolve_type_id_in_view(db, view, "java.lang", name).map(|base| {
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: Box::new([]),
                outer: None,
            },
            Nullability::Unknown,
        )
    })
}
