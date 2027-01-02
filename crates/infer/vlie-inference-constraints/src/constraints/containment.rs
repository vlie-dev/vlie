// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Containment of type arguments (JLS 18.2.3, 18.2.4).

use vlie_salsa::TypeId;
use vlie_type_model::TypeArg;
use vlie_type_relations::subtype_checker::{SubtypeChecker, promote_by_declared_variance};

use super::ReduceCtx;
use super::resolve::object_type;
use super::star_bound::star_projection_upper_bound;
use crate::{Constraint, Rel};

/// §18.2.3 containment for the arguments at each position of two
/// parameterizations of the same class, or of a JVM mapped-type pair: `l <= r`
/// under subtyping, `l = r` under equality. Only reached when a variable is
/// involved — ground pairs are decided whole. `owner` is the class whose type
/// parameters the arguments stand for; for a mapped pair, the class
/// `variance_owner` names. `c` relates the two parameterizations.
pub(super) fn reduce_type_arguments<'db>(
    ctx: &mut ReduceCtx<'_, 'db>,
    owner: TypeId<'db>,
    lhs_args: &[TypeArg<'db>],
    rhs_args: &[TypeArg<'db>],
    c: Constraint<'db>,
) -> bool {
    (0u16..)
        .zip(lhs_args)
        .zip(rhs_args)
        .all(|((index, l), r)| reduce_type_argument(ctx, (owner, index), lhs_args, l, r, c))
}

/// [`reduce_type_arguments`] at the one position `param` names, `l` and `r`
/// its arguments in the two parameterizations.
///
/// When `declaration_site_variance` is `true`, a bare argument under subtyping
/// first takes its parameter's declaration-site variance from
/// `vlie_hir_queries::class_type_params` via `promote_by_declared_variance`, as the
/// subtype checker's nominal comparison applies (`SPC-0510`): with
/// `class Producer<out T>`, `Producer<Cat> <: Producer<α>` gives `Cat <: α`,
/// and with `class Consumer<in T>`, `Consumer<Animal> <: Consumer<α>` gives
/// `α <: Animal`. Under equality, for an invariant parameter, or when
/// `declaration_site_variance` is `false` (Java has no declaration-site
/// variance), a bare pair stays an equality, as JLS 18.2.3 states.
fn reduce_type_argument<'db>(
    ctx: &mut ReduceCtx<'_, 'db>,
    (owner, index): (TypeId<'db>, u16),
    lhs_args: &[TypeArg<'db>],
    l: &TypeArg<'db>,
    r: &TypeArg<'db>,
    c: Constraint<'db>,
) -> bool {
    use TypeArg::{Contravariant, Covariant, Invariant, Star};
    let db = ctx.db;
    let sess = ctx.sess;
    let strict = ctx.options.strict_wildcard_containment;
    let equality = c.rel == Rel::Equal;
    let promoted;
    let (l, r) = if ctx.options.declaration_site_variance && !equality {
        let declared = vlie_hir_queries::class_type_params(db, sess.view, owner)
            .get(usize::from(index))
            .map(|tp| tp.variance);
        promoted = [l, r].map(|arg| promote_by_declared_variance(declared, arg));
        (&promoted[0], &promoted[1])
    } else {
        (l, r)
    };
    let (lhs, rhs, rel) = match (l, r) {
        // `? extends T` contains a `?` only when the capture's upper bound,
        // the parameter's declared bound, is a subtype of `T`. Only the
        // bound's class is checked, so this records no bound and rejects
        // only a `T` whose class the bound never reaches. Applied only when
        // the session decides applicability (`solve_for_applicability`).
        (Star, Covariant(t)) if !equality && sess.capture_star_arguments => {
            return SubtypeChecker::new(db, sess.view).star_within_upper_bound(
                owner,
                usize::from(index),
                *t,
            );
        }
        // A declared wildcard compared with another method's parameter
        // (JLS 18.5.4) is contained by no type: `‹? <= α›` and `‹? = α›` are
        // false (JLS 18.2.3, 18.2.4), so `assertThat(Map<?, ?>)` is no more
        // specific than `<K, V> assertThat(Map<K, V>)`, as javac's
        // `Resolve.MostSpecificCheck` finds. In Kotlin K2, star projections
        // match open generic parameters during specificity comparison so a
        // non-generic `Dataset<*>` overload ties and beats `<T> Dataset<T>`.
        (Star | Covariant(_) | Contravariant(_), Invariant(_))
            if strict && sess.uncaptured_wildcards =>
        {
            return false;
        }
        // Equality of type arguments distinguishes invariant and wildcard
        // arguments (JLS 18.2.4). Only an unbounded wildcard and
        // `? extends Object` are equal across different wildcard forms.
        (Star, Star) => return true,
        (Star, Covariant(t)) | (Covariant(t), Star) if strict && equality => {
            let Some(object) = object_type(db, sess.view) else {
                return true;
            };
            (*t, object, Rel::Equal)
        }
        (Star, _) | (_, Star) if strict && equality => return false,
        // During applicability, an uncaptured ground wildcard (such as a type
        // variable's declared bound `K extends A<?>`) is not contained by an
        // invariant argument position. An improper covariant wildcard
        // (`? extends α`, left uncaptured by `capture_propagated_return` for a
        // nested generic call's return type) still flows through to the
        // `(Covariant(s), Invariant(t))` rule below.
        (Star | Covariant(_) | Contravariant(_), Invariant(_))
            if strict
                && sess.capture_star_arguments
                && !matches!(l, Covariant(s) if !sess.is_ground(db, *s)) =>
        {
            return false;
        }
        // In Kotlin, star projection (`List<*>`) projects covariant positions
        // to the type parameter's upper bound (`Any?` when unbounded), so
        // `List<*> <: Iterable<α>` bounds `Any? <: α` instead of leaving `α`
        // unconstrained.
        (Star, Covariant(t)) if !strict && !equality => {
            let upper = star_projection_upper_bound(db, sess.view, owner, index, lhs_args);
            (upper, *t, Rel::Subtype)
        }
        // An unbounded wildcard parameter constrains nothing.
        (Star, _) | (_, Star) => return true,
        // `List<S>` is a `List<T>` only when `S = T`.
        (Invariant(s), Invariant(t)) => (*s, *t, Rel::Equal),
        // Under equality both arguments must be the same kind of wildcard.
        (Covariant(s), Covariant(t)) | (Contravariant(s), Contravariant(t)) if equality => {
            (*s, *t, Rel::Equal)
        }
        _ if equality => return !strict,
        // `? extends T` contains both `S` and `? extends S` when `S <: T`.
        (Invariant(s) | Covariant(s), Covariant(t)) => (*s, *t, Rel::Subtype),
        // `? super T` contains both `S` and `? super S` when `T <: S`.
        (Invariant(s) | Contravariant(s), Contravariant(t)) => (*t, *s, Rel::Subtype),
        // An argument reaches the system captured (`walk::solve`), and a
        // return type through its capture bound, so a `? extends S` meets an
        // invariant variable position here only in a bound incorporation
        // derived, such as a lub's `List<? extends Number>` below `List<α>`.
        // javac captures that side within subtyping; this projects the capture
        // to its upper bound, `α = S`, so it doesn't tell two captures of one
        // wildcard type apart.
        (Covariant(s), Invariant(t)) => (*s, *t, Rel::Equal),
        // The remaining mixes (`? super` for an invariant position, `? extends`
        // against `? super` and back) either need a real capture or are not
        // containments at all; neither may invent a bound.
        _ => return true,
    };
    ctx.reduce(Constraint { lhs, rhs, rel, ..c })
}
