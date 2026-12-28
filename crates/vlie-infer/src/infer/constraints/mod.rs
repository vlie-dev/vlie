// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Language-neutral constraint reduction, resolution, and capture helpers
//! shared by the Java and Kotlin inference policies.
//!
//! Each policy handles its own language-specific rewrites (boxing, nullness,
//! nullable inference variables, integer literals, ground checks, and `throws`
//! or `glb` resolution) and delegates shared structural decomposition,
//! type-argument containment, type-variable reduction, proper-bound selection,
//! lower-bound `lub`, and capture instantiation here.

use rustc_hash::FxHashSet;
use vlie_salsa::{Db, TypeId};
use vlie_types::{InferVarId, Nullability, Type, TypeArg, TypeKind};

use crate::subtype_checker::{SubtypeChecker, promote_by_declared_variance, variance_owner};

use super::bounds::{Bound, BoundSource};
use super::{CaptureOf, Constraint, InferencePolicy, InferenceSession, Reduced, Rel};

/// Policy-controlled switches for neutral structural constraint reduction.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReductionOptions {
    /// Whether bare type arguments at a declared `out`/`in` type parameter are
    /// promoted by declaration-site variance under [`Rel::Subtype`].
    pub declaration_site_variance: bool,
    /// Whether wildcard equality preserves argument kind and applicability
    /// rejects uncaptured wildcards in invariant argument positions.
    pub strict_wildcard_containment: bool,
    /// Whether a nested `Function` return type against a non-ground target
    /// return type is skipped as a poly expression with no target yet.
    pub skip_nested_functional_return: bool,
}

/// Record a bound when `c.lhs` or `c.rhs` is a bare inference variable of
/// `sess`. Returns `true` when a bound was emitted.
pub(crate) fn reduce_var_bound<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    c: Constraint<'db>,
    out: &mut Reduced<'db>,
) -> bool {
    if let Some(id) = sess.var_of(db, c.lhs) {
        // α REL T  →  α <: T (or α = T)
        let bound = match c.rel {
            Rel::Equal => Bound::equal(c.rhs, c.source),
            Rel::Subtype | Rel::Compatible => Bound::upper(c.rhs, c.source),
        };
        out.push_bound(id, bound);
        return true;
    }
    if let Some(id) = sess.var_of(db, c.rhs) {
        // S REL α  →  S <: α (or α = S)
        let bound = match c.rel {
            Rel::Equal => Bound::equal(c.lhs, c.source),
            Rel::Subtype | Rel::Compatible => Bound::lower(c.lhs, c.source),
        };
        out.push_bound(id, bound);
        return true;
    }
    false
}

/// Decompose a non-ground, non-variable constraint structurally, recursing
/// through `policy.reduce` so the calling policy sees every derived
/// constraint.
///
/// Covers rigid type variables and captures, raw-to-parameterized unchecked
/// conversion, supertype projection and argument-wise containment for
/// parameterized types (§18.2.3), element-wise array reduction, parameter- and
/// return-wise function reduction, and intersection decomposition.
pub(crate) fn reduce_structural<'db>(
    policy: &dyn InferencePolicy<'db>,
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    c: Constraint<'db>,
    options: ReductionOptions,
    out: &mut Reduced<'db>,
) -> bool {
    // §18.2.4: a rigid type variable or capture is never equal to a class,
    // interface or array type.
    if c.rel == Rel::Equal
        && matches!(
            (c.lhs.kind(db), c.rhs.kind(db)),
            (
                TypeKind::TypeParam { .. } | TypeKind::Captured { .. },
                TypeKind::Applied { .. } | TypeKind::Array(_)
            ) | (
                TypeKind::Applied { .. } | TypeKind::Array(_),
                TypeKind::TypeParam { .. } | TypeKind::Captured { .. }
            )
        )
    {
        return false;
    }

    // §18.2.3: a declared type variable on the left of `S <: T` has only its
    // bounds as supertypes.
    if c.rel == Rel::Subtype
        && let TypeKind::TypeParam { owner, index } = c.lhs.kind(db)
        && matches!(
            c.rhs.kind(db),
            TypeKind::Applied { .. } | TypeKind::Array(_)
        )
    {
        return reduce_type_variable(policy, db, sess, *owner, *index, c, out);
    }

    // §18.2.3: no class, interface, or array type is a subtype of a declared
    // (rigid) type variable (inference variables were already intercepted via
    // `sess.var_of`).
    if c.rel == Rel::Subtype
        && matches!(
            c.lhs.kind(db),
            TypeKind::Applied { .. } | TypeKind::Array(_)
        )
        && matches!(c.rhs.kind(db), TypeKind::TypeParam { .. })
    {
        return false;
    }

    // §18.2.3 for a capture (JLS 5.1.10): it lies below what its upper bound
    // lies below, and above only its lower bound and what lies below that.
    if c.rel == Rel::Subtype {
        if let TypeKind::Captured { upper, .. } = c.lhs.kind(db) {
            let upper = c.lhs.captured_upper(db).unwrap_or(*upper);
            return policy.reduce(db, sess, Constraint { lhs: upper, ..c }, out);
        }
        if let TypeKind::Captured { lower, .. } = c.rhs.kind(db) {
            return match lower {
                Some(lower) => policy.reduce(db, sess, Constraint { rhs: *lower, ..c }, out),
                None => false,
            };
        }
    }

    // A raw type's supertypes are erased (JLS 4.8), so it meets a
    // parameterization of one of their classes only by an unchecked
    // conversion, which javac's incorporation allows (`isSubtypeUnchecked`
    // under `IS_SUBTYPE`) and which bounds no variable: e.g.
    // `getDescriptorList(JobProperty.class)` with a raw `JobProperty` meets
    // `T extends Describable<T>`.
    if c.rel == Rel::Subtype
        && let (TypeKind::Applied { base: lb, .. }, TypeKind::Applied { base: rb, args, .. }) =
            (c.lhs.kind(db), c.rhs.kind(db))
        && !args.is_empty()
        && crate::supertypes::is_raw_class_type(db, sess.view, c.lhs)
    {
        return SubtypeChecker::new(db, sess.view).is_subtype(raw(db, *lb), raw(db, *rb));
    }

    match (c.lhs.kind(db), c.rhs.kind(db)) {
        // JVM mapped types: `kotlin.collections.List` and `java.util.List`
        // are the same type under two names, so a constraint relating them
        // must decompose their arguments rather than fall to the nominal
        // check below. Without it a Kotlin target never informed a
        // Java-declared generic call — `val a: List<String> = anyList()`
        // left `T` uninformed and inferred `List<error>`.
        (
            TypeKind::Applied {
                base: lb, args: la, ..
            },
            TypeKind::Applied {
                base: rb, args: ra, ..
            },
        ) if lb != rb
            && la.len() == ra.len()
            && vlie_def::same_mapped_type(db, sess.view.target_platform(db), *lb, *rb) =>
        {
            // `MutableList<Dog> <: List<α>` reduces at `List<out E>`'s
            // parameter, the class the subtype checker's comparison reads.
            let owner = variance_owner(db, sess.view.target_platform(db), *lb, *rb);
            la.iter().zip(ra.iter()).enumerate().all(|(i, (l, r))| {
                reduce_type_argument(
                    policy,
                    db,
                    sess,
                    (owner, i),
                    l,
                    r,
                    c.rel,
                    c.source,
                    options,
                    out,
                )
            })
        }
        // §18.2.3: `S <: G<T1..Tn>`, where `S` is not itself a
        // parameterization of `G`, reduces against the supertype of `S` that
        // is. This is the commonest constraint a generic call produces — an
        // `ArrayList<String>` argument for a `List<T>` parameter.
        (TypeKind::Applied { base: lb, .. }, TypeKind::Applied { base: rb, .. })
            if lb != rb && c.rel == Rel::Subtype =>
        {
            let platform = sess.view.target_platform(db);
            let supertypes = crate::parameterized_supertypes(db, sess.view, c.lhs);
            let of_class = |same: &dyn Fn(TypeId<'db>) -> bool| {
                supertypes
                    .iter()
                    .copied()
                    .find(|s| matches!(s.kind(db), TypeKind::Applied { base, .. } if same(*base)))
            };
            // A Kotlin `MutableList` is a Java `Collection` under its other
            // name.
            let projected = of_class(&|base| base == *rb)
                .or_else(|| of_class(&|base| vlie_def::same_mapped_type(db, platform, base, *rb)));
            match projected {
                Some(lhs) => policy.reduce(db, sess, Constraint { lhs, ..c }, out),
                // No parameterization of `T`'s class among `S`'s supertypes:
                // JLS reduces to `false`. Whether that class is a supertype at
                // all is the subtype checker's nominal answer — the one a
                // proper pair gets — which absorbs a supertype chain the
                // classpath left unresolved rather than manufacturing a
                // contradiction from it (invariant 1). Answering "no
                // information" instead made an unrelated class look
                // applicable (`Iterator` for `ofAll(Stream<? extends T>)`)
                // once applicability ran on the engine.
                None => SubtypeChecker::new(db, sess.view).is_subtype(raw(db, *lb), raw(db, *rb)),
            }
        }
        // §18.2.3 has no rule for `S = G<...>` when `S` is not itself a
        // parameterization of `G` — equality between two different declared
        // generic bases can only ever hold both ways at once, so it reduces
        // through the same nominal check as the `Subtype` case, in both
        // directions. Left as "no information" instead, an equality this can
        // never satisfy was silently deferred and never revisited: a `List`
        // argument's own `PartialFunction<Integer, T>` supertype made
        // `List<Month>` look like a `Function1<Integer, List<T2>>` for any
        // `T2` at all, because nothing ever checked that the two return
        // positions — `Month` and `List<T2>` — could be equal.
        (TypeKind::Applied { base: lb, .. }, TypeKind::Applied { base: rb, .. })
            if lb != rb && c.rel == Rel::Equal =>
        {
            let mut checker = SubtypeChecker::new(db, sess.view);
            checker.is_subtype(raw(db, *lb), raw(db, *rb))
                && checker.is_subtype(raw(db, *rb), raw(db, *lb))
        }
        (
            TypeKind::Applied {
                base: lb,
                args: la,
                outer: lo,
            },
            TypeKind::Applied {
                base: rb,
                args: ra,
                outer: ro,
            },
        ) if lb == rb && la.len() == ra.len() => {
            // `Outer<A>.Inner<X>` against `Outer<B>.Inner<Y>` relates both
            // levels: the inner class's own arguments and the enclosing type's.
            la.iter().zip(ra.iter()).enumerate().all(|(i, (l, r))| {
                reduce_type_argument(
                    policy,
                    db,
                    sess,
                    (*lb, i),
                    l,
                    r,
                    c.rel,
                    c.source,
                    options,
                    out,
                )
            }) && match (lo, ro) {
                (Some(lo), Some(ro)) => policy.reduce(
                    db,
                    sess,
                    Constraint {
                        lhs: *lo,
                        rhs: *ro,
                        ..c
                    },
                    out,
                ),
                _ => true,
            }
        }
        // JLS §4.10.3 & §18.2.3: array covariance applies only to reference
        // element types. A primitive array (`double[]`, `int[]`, …) is never a
        // subtype of or equal to `T[]` or a different primitive array.
        (TypeKind::Array(le), TypeKind::Array(re)) => {
            if matches!(le.kind(db), TypeKind::Primitive(_))
                || matches!(re.kind(db), TypeKind::Primitive(_))
            {
                le.kind(db) == re.kind(db)
            } else {
                policy.reduce(
                    db,
                    sess,
                    Constraint {
                        lhs: *le,
                        rhs: *re,
                        ..c
                    },
                    out,
                )
            }
        }
        // §4.10.3: an array type's direct JVM class/interface supertypes are
        // only `java.lang.Object`, `java.lang.Cloneable`, and
        // `java.io.Serializable`. No class or interface type is a subtype of
        // or equal to an array type, and no array type is equal to any class
        // or interface type or a subtype of any other class or interface
        // (whether generic or non-generic).
        (TypeKind::Applied { .. }, TypeKind::Array(_))
            if matches!(c.rel, Rel::Subtype | Rel::Equal) =>
        {
            false
        }
        (TypeKind::Array(_), TypeKind::Applied { .. }) if c.rel == Rel::Equal => false,
        (TypeKind::Array(_), TypeKind::Applied { base, .. }) if c.rel == Rel::Subtype => {
            let fqn = base.fqn(db);
            fqn.class_path.len() == 1
                && matches!(
                    (fqn.package.as_str(), fqn.class_path[0].as_str()),
                    ("java.lang", "Object" | "Cloneable") | ("java.io", "Serializable")
                )
        }
        // Two function types with as many inputs reduce part by part. A
        // Kotlin extension function type's receiver is its first input, so
        // `A.(B) -> C` meets `(A, B) -> C`, as `check_function_subtype` reads
        // them; Java has no receiver. A `suspend` function type and a plain
        // one are unrelated: Kotlin converts only an argument, before it is
        // constrained.
        //
        // Under equality, as between two invariant type arguments, every part
        // is equal. Under subtyping this is §18.2.1 for a lambda that is
        // already typed: contravariant in the inputs, covariant (by
        // compatibility, so boxing) in the result. This is how a lambda's
        // return type reaches a variable in the callee's return position
        // (`<R> map(Function<T, R>)`'s `R`).
        (
            TypeKind::Function {
                receiver: lr,
                params: lp,
                ret: lret,
                suspend: ls,
            },
            TypeKind::Function {
                receiver: rr,
                params: rp,
                ret: rret,
                suspend: rs,
            },
        ) if matches!(c.rel, Rel::Subtype | Rel::Equal)
            && lr.iter().count() + lp.len() == rr.iter().count() + rp.len() =>
        {
            if ls != rs {
                return false;
            }
            let source = c.source;
            let equal = c.rel == Rel::Equal;
            let input_rel = if equal { Rel::Equal } else { Rel::Compatible };
            let mut pairs: Vec<(Type<'db>, Type<'db>, Rel)> = Vec::with_capacity(lp.len() + 2);
            // §15.27.3: an explicitly-typed lambda parameter (and, by the
            // same rule, a method reference's own declared parameter) is
            // compatible with the function type's corresponding parameter
            // when one of the two is primitive and the other its boxed
            // wrapper — `(int x) -> …` implements `Function<Integer, R>`,
            // and a `long` parameter implements `Function<? super Integer, R>`
            // via unboxing and widening. Plain subtyping rejected
            // `Integer <: int` outright and failed the constraint system
            // before it ever reached the return position.
            pairs.extend(
                rr.iter()
                    .chain(rp)
                    .copied()
                    .zip(lr.iter().chain(lp).copied())
                    .map(|(r, l)| (r, l, input_rel)),
            );
            // A `Unit`/`void` result accepts any lambda body: Kotlin coerces
            // the lambda's last expression to `Unit`, and a Java expression
            // lambda is void-compatible when its body is a statement
            // expression (§15.27.3). Neither says anything about the body's
            // type.
            //
            // §18.2.1: an explicit lambda's own body is compatible with the
            // function type's return, not merely a subtype of it — boxing
            // allowed, as an assignment context would. Plain subtyping here
            // recorded a `boolean` body's return as an unboxed lower bound,
            // which javac never does, and a primitive lower bound then fails
            // resolution outright.
            //
            // When `skip_nested_functional_return` is set (Java), a lambda or
            // method reference returned by a lambda has no type of its own:
            // against a result that is still an inference variable it is a
            // poly expression with no target yet, which bounds nothing
            // (JLS 18.2.1, 15.12.2.2: it is not pertinent to applicability).
            let nested_functional = options.skip_nested_functional_return
                && matches!(lret.kind(db), TypeKind::Function { .. })
                && !sess.is_ground(db, *rret);
            if equal {
                pairs.push((*lret, *rret, Rel::Equal));
            } else if !matches!(rret.kind(db), TypeKind::Unit) && !nested_functional {
                pairs.push((*lret, *rret, Rel::Compatible));
            }
            pairs.into_iter().all(|(lhs, rhs, rel)| {
                policy.reduce(
                    db,
                    sess,
                    Constraint {
                        lhs,
                        rhs,
                        rel,
                        source,
                    },
                    out,
                )
            })
        }
        // §18.2.3: `I1 & .. & In <: T` holds through a component that is a
        // subtype of `T`'s class; javac's `asSuper` takes the first one that
        // is, and with none the constraint is false.
        (TypeKind::Intersection(parts), TypeKind::Applied { base: rb, .. })
            if c.rel == Rel::Subtype =>
        {
            let mut checker = SubtypeChecker::new(db, sess.view);
            let through = parts.iter().copied().find(|part| match part.kind(db) {
                TypeKind::Applied { base, .. } => {
                    base == rb || checker.is_subtype(raw(db, *base), raw(db, *rb))
                }
                _ => false,
            });
            match through {
                Some(lhs) => policy.reduce(db, sess, Constraint { lhs, ..c }, out),
                // A component that isn't a class type, a type variable say,
                // may still reach `T`; only an all-class intersection is
                // decided here.
                None => !parts
                    .iter()
                    .all(|p| matches!(p.kind(db), TypeKind::Applied { .. })),
            }
        }
        // §18.2.3: `S <: I1 & .. & In` reduces to `S <: Ii` for every `i`.
        (_, TypeKind::Intersection(parts)) if c.rel == Rel::Subtype => parts
            .iter()
            .all(|part| policy.reduce(db, sess, Constraint { rhs: *part, ..c }, out)),
        // Mentions an unfixed variable but does not decompose: it is revisited
        // once incorporation or fixing has made it ground.
        _ => true,
    }
}

/// §18.2.3 containment for the arguments at one position of two
/// parameterizations of the same class, or of a JVM mapped-type pair: `l <= r`
/// under subtyping, `l = r` under equality. Only reached when a variable is
/// involved — ground pairs are decided whole. `param` is the class and index
/// of the type parameter the two arguments stand for; for a mapped pair, the
/// class `variance_owner` names.
///
/// When `declaration_site_variance` is `true`, a bare argument under subtyping
/// first takes its parameter's declaration-site variance from
/// `vlie_hir::class_type_params` via `promote_by_declared_variance`, as the
/// subtype checker's nominal comparison does: with `class Producer<out T>`,
/// `Producer<Cat> <: Producer<α>` gives `Cat <: α`, and with
/// `class Consumer<in T>`, `Consumer<Animal> <: Consumer<α>` gives
/// `α <: Animal`. Under equality, for an invariant parameter, or when
/// `declaration_site_variance` is `false` (Java has no declaration-site
/// variance), a bare pair stays an equality, as JLS 18.2.3 states.
#[expect(
    clippy::too_many_arguments,
    reason = "parameters not yet grouped; #865"
)]
fn reduce_type_argument<'db>(
    policy: &dyn InferencePolicy<'db>,
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    param: (TypeId<'db>, usize),
    l: &TypeArg<'db>,
    r: &TypeArg<'db>,
    rel: Rel,
    source: BoundSource,
    options: ReductionOptions,
    out: &mut Reduced<'db>,
) -> bool {
    use TypeArg::{Contravariant, Covariant, Invariant, Star};
    let promoted;
    let (l, r) = if options.declaration_site_variance
        && rel == Rel::Subtype
        && (matches!(l, Invariant(_)) || matches!(r, Invariant(_)))
    {
        let declared = vlie_hir::class_type_params(db, sess.view, param.0)
            .get(param.1)
            .map(|tp| tp.variance);
        promoted = (
            promote_by_declared_variance(declared, l),
            promote_by_declared_variance(declared, r),
        );
        (&promoted.0, &promoted.1)
    } else {
        (l, r)
    };
    let (lhs, rhs, rel) = match (l, r) {
        // `? extends T` contains a `?` only when the capture's upper bound,
        // the parameter's declared bound, is a subtype of `T`. Only the
        // bound's class is checked, so this records no bound and rejects
        // only a `T` whose class the bound never reaches. Applied only when
        // the session decides applicability (`solve_for_applicability`).
        (Star, Covariant(t)) if rel == Rel::Subtype && sess.capture_star_arguments => {
            return SubtypeChecker::new(db, sess.view)
                .star_within_upper_bound(param.0, param.1, *t);
        }
        // A declared wildcard compared with another method's parameter
        // (JLS 18.5.4) is contained by no type: `‹? <= α›` and `‹? = α›` are
        // false (JLS 18.2.3, 18.2.4), so `assertThat(Map<?, ?>)` is no more
        // specific than `<K, V> assertThat(Map<K, V>)`, as javac's
        // `Resolve.MostSpecificCheck` finds.
        (Star | Covariant(_) | Contravariant(_), Invariant(_)) if sess.uncaptured_wildcards => {
            return false;
        }
        // Equality of type arguments distinguishes invariant and wildcard
        // arguments (JLS 18.2.4). Only an unbounded wildcard and
        // `? extends Object` are equal across different wildcard forms.
        (Star, Star) => return true,
        (Star, Covariant(t)) | (Covariant(t), Star)
            if options.strict_wildcard_containment && rel == Rel::Equal =>
        {
            let Some(object) =
                vlie_def::resolve_type_id_in_view(db, sess.view, "java.lang", "Object")
            else {
                return true;
            };
            (
                *t,
                raw(db, object).with_platform_nullability(db),
                Rel::Equal,
            )
        }
        (Star, _) | (_, Star) if options.strict_wildcard_containment && rel == Rel::Equal => {
            return false;
        }
        (Star | Covariant(_) | Contravariant(_), Invariant(_))
            if options.strict_wildcard_containment && sess.capture_star_arguments =>
        {
            return false;
        }
        // An unbounded wildcard parameter constrains nothing.
        (Star, _) | (_, Star) => return true,
        // `List<S>` is a `List<T>` only when `S = T`.
        (Invariant(s), Invariant(t)) => (*s, *t, Rel::Equal),
        // Under equality both arguments must be the same kind of wildcard.
        (Covariant(s), Covariant(t)) | (Contravariant(s), Contravariant(t))
            if rel == Rel::Equal =>
        {
            (*s, *t, Rel::Equal)
        }
        _ if rel == Rel::Equal => return !options.strict_wildcard_containment,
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
    policy.reduce(
        db,
        sess,
        Constraint {
            lhs,
            rhs,
            rel,
            source,
        },
        out,
    )
}

/// §18.2.3 with a type variable `S` — a declared type parameter, not a
/// variable of this problem — on the left of `S <: T`, `T` a class or array
/// type that still mentions a variable: `S`'s supertypes are its declared
/// bounds, so the bound that has `T`'s class among its supertypes is reduced
/// against `T` (`SPC-0580`, "Type variables in reduction (JLS 18.2.3)").
///
/// An unbounded `S` has only the top class above it, so it is `false` against
/// any other class and every array type — `of(T[])` can never take a bare
/// `U`, which is what makes it more specific than `of(T)`. When no bound is a
/// parameterization of `T`'s class, whether any of them is a subtype of it at
/// all is the subtype checker's nominal answer, the one a proper pair gets.
/// Nothing is decided by an owner whose bounds cannot be read, or by a bound
/// the declaration could not resolve (invariant 1).
fn reduce_type_variable<'db>(
    policy: &dyn InferencePolicy<'db>,
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    owner: TypeId<'db>,
    mut index: u16,
    c: Constraint<'db>,
    out: &mut Reduced<'db>,
) -> bool {
    if matches!(owner.origin(db), vlie_salsa::DeclOrigin::Error) {
        return true;
    }
    // Follow sibling type-variable bounds iteratively with a cycle guard
    // (`<T, U extends T>`) so cyclic declarations never overflow the stack
    // (`REQ-9889`).
    let mut visited = FxHashSet::default();
    let ids = loop {
        if !visited.insert(index) {
            return match c.rhs.kind(db) {
                TypeKind::Applied { base, .. } => is_top_class(db, *base),
                _ => false,
            };
        }
        let Some(declared) = vlie_hir::class_type_params(db, sess.view, owner)
            .get(usize::from(index))
            .map(|tp| tp.bounds.len())
        else {
            return true;
        };
        let ids = crate::declared_bounds::type_param_bound_classes(db, sess.view, owner, index);
        let vars = crate::declared_bounds::type_param_bound_siblings(db, sess.view, owner, index);
        if ids.len() + vars.len() < declared {
            return true;
        }
        if let Some(&next) = vars.first() {
            index = next;
            continue;
        }
        break ids;
    };
    let TypeKind::Applied { base: target, .. } = c.rhs.kind(db) else {
        // No declared bound of a type variable is an array type.
        return false;
    };
    if ids.is_empty() {
        return is_top_class(db, *target);
    }
    // The bounds with their own arguments, so `T <: Tr<α>` for `<A, T extends
    // Tr<A>>` gives `α = A`: a raw bound would say nothing of `α`.
    let bounds: Vec<Type<'db>> =
        crate::declared_bounds::declared_bound_types(db, sess.view, owner, index)
            .filter(|typed| typed.len() == ids.len())
            .unwrap_or_else(|| ids.iter().map(|b| raw(db, *b)).collect());
    let reaching = bounds.into_iter().find(|bound| {
        matches!(bound.kind(db), TypeKind::Applied { base, .. } if base == target)
            || crate::parameterized_supertypes(db, sess.view, *bound)
                .iter()
                .any(|s| matches!(s.kind(db), TypeKind::Applied { base, .. } if base == target))
    });
    match reaching {
        Some(bound) => policy.reduce(db, sess, Constraint { lhs: bound, ..c }, out),
        // No bound is a parameterization of `T`'s class: whether any of them
        // is a subtype of it at all is the subtype checker's nominal answer,
        // the one a proper pair gets. Answering "no information" instead made
        // a variable bounded only by `Object` look like an `Iterable`, so
        // `assertThat(T)` and `assertThat(Iterable<? extends E>)` were each
        // more specific than the other.
        None => {
            let mut checker = SubtypeChecker::new(db, sess.view);
            ids.iter()
                .any(|bound| checker.is_subtype(raw(db, *bound), raw(db, *target)))
        }
    }
}

/// Whether `tid` is the top class every reference type has as a supertype:
/// `java.lang.Object` or `kotlin.Any`.
fn is_top_class<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
    let fqn = tid.fqn(db);
    let is = |package: &str, name: &str| {
        fqn.package.as_str() == package
            && fqn.class_path.len() == 1
            && fqn.class_path[0].as_str() == name
    };
    is("java.lang", "Object") || is("kotlin", "Any")
}

/// Whether `t` is a type parameter whose declared bounds cannot be read: its
/// owner is a synthetic, `Error`-origin placeholder with no declaration behind
/// it, such as a method's of a class whose members cannot be read. A
/// function's own type parameters are owned by a location-keyed origin whose
/// bounds are read, a local or anonymous class method's too. Whether such a
/// type is a subtype of anything is not a known fact, so a ground check on it
/// answers "holds" (invariant 1) rather than manufacturing a contradiction out
/// of missing information.
pub(crate) fn has_unreadable_bounds<'db>(db: &'db dyn Db, t: Type<'db>) -> bool {
    matches!(
        t.kind(db),
        TypeKind::TypeParam { owner, .. } if matches!(owner.origin(db), vlie_salsa::DeclOrigin::Error)
    )
}

/// Select the proper (ground) bounds from `bounds`, falling back to all
/// `bounds` when none is proper.
pub(crate) fn preferring_proper<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    bounds: &[Bound<'db>],
) -> Vec<Type<'db>> {
    let proper: Vec<Type<'db>> = bounds
        .iter()
        .filter(|b| sess.is_ground(db, b.ty))
        .map(|b| b.ty)
        .collect();
    if proper.is_empty() {
        bounds.iter().map(|b| b.ty).collect()
    } else {
        proper
    }
}

/// Compute the least upper bound of `lowers` (JLS 4.10.4), holding every
/// declared type variable mentioned in `lowers` rigid so `Iterator<T>` is not
/// conflated with `Iterator<CAP of ? extends T>`.
pub(crate) fn resolve_lower_lub<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    lowers: &[Type<'db>],
) -> Type<'db> {
    let mut rigid = FxHashSet::default();
    for lower in lowers {
        collect_type_variable_owners(db, *lower, &mut rigid);
    }
    SubtypeChecker::with_rigid(db, view, rigid).jls_lub(lowers)
}

/// The fresh capture `capture` resolves a variable to (JLS 5.1.10): bounded
/// above by a `? extends` wildcard's bound, or else by the declared bound or
/// `Object`, and below by a `? super` wildcard's bound. The capture is the
/// variable's own, so two variables never resolve to one capture.
pub(crate) fn captured_type<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: InferVarId,
    capture: &CaptureOf<'db>,
) -> Type<'db> {
    let object = || {
        vlie_def::resolve_type_id_in_view(db, sess.view, "java.lang", "Object").map_or_else(
            || Type::new_error(db),
            |base| {
                Type::new(
                    db,
                    TypeKind::Applied {
                        base,
                        args: Box::new([]),
                        outer: None,
                    },
                    Nullability::Unknown,
                )
            },
        )
    };
    let (upper, lower) = match &capture.wildcard {
        TypeArg::Covariant(t) => (sess.substitute(db, *t), None),
        TypeArg::Contravariant(t) => (
            capture.declared.unwrap_or_else(object),
            Some(sess.substitute(db, *t)),
        ),
        TypeArg::Star | TypeArg::Invariant(_) => (capture.declared.unwrap_or_else(object), None),
    };
    Type::new(
        db,
        TypeKind::Captured {
            owner: capture.owner,
            index: capture.index,
            upper,
            lower,
            site: vlie_types::CaptureSite::Resolution(var),
        },
        Nullability::Unknown,
    )
}

/// Add to `owners` the owner of each type variable `t` names at any depth: in
/// a type argument, an array's element type, a function type, an
/// intersection's part, a flexible or alias type, or a capture's bounds.
pub(crate) fn collect_type_variable_owners<'db>(
    db: &'db dyn Db,
    t: Type<'db>,
    owners: &mut FxHashSet<TypeId<'db>>,
) {
    let mut work = vec![t];
    while let Some(current) = work.pop() {
        match current.kind(db) {
            TypeKind::TypeParam { owner, .. } => {
                owners.insert(*owner);
            }
            TypeKind::Applied { args, outer, .. } => {
                for arg in args.iter() {
                    if let TypeArg::Invariant(a)
                    | TypeArg::Covariant(a)
                    | TypeArg::Contravariant(a) = arg
                    {
                        work.push(*a);
                    }
                }
                if let Some(outer) = outer {
                    work.push(*outer);
                }
            }
            TypeKind::Array(element) => work.push(*element),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                if let Some(receiver) = receiver {
                    work.push(*receiver);
                }
                work.extend(params.iter().copied());
                work.push(*ret);
            }
            TypeKind::Intersection(parts) => {
                work.extend(parts.iter().copied());
            }
            TypeKind::Flexible { lower, upper } => {
                work.push(*lower);
                work.push(*upper);
            }
            TypeKind::Alias { expansion, .. } => work.push(*expansion),
            TypeKind::Captured { upper, lower, .. } => {
                work.push(*upper);
                if let Some(lower) = lower {
                    work.push(*lower);
                }
            }
            _ => {}
        }
    }
}

/// The raw `Applied` type for `base`: no type arguments.
pub(crate) fn raw<'db>(db: &'db dyn Db, base: TypeId<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

#[cfg(test)]
mod tests;
