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
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use crate::subtype_checker::{SubtypeChecker, promote_by_declared_variance, variance_owner};

use super::bounds::{Bound, BoundSource};
use super::{Constraint, InferencePolicy, InferenceSession, Reduced, Rel};

mod resolve;
pub(crate) use resolve::{
    canonical_type_key, captured_type, collect_type_variable_owners, has_unreadable_bounds,
    preferring_proper, raw, resolve_lower_lub,
};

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
            Rel::Subtype | Rel::SubtypeUnchecked | Rel::Compatible => Bound::upper(c.rhs, c.source),
        };
        out.push_bound(id, bound);
        return true;
    }
    if let Some(id) = sess.var_of(db, c.rhs) {
        // S REL α  →  S <: α (or α = S)
        let bound = match c.rel {
            Rel::Equal => Bound::equal(c.lhs, c.source),
            Rel::Subtype | Rel::SubtypeUnchecked | Rel::Compatible => Bound::lower(c.lhs, c.source),
        };
        out.push_bound(id, bound);
        return true;
    }
    false
}

/// Bundled state for structural constraint reduction so recursive helpers avoid
/// wide parameter lists.
struct ReduceCtx<'a, 'db> {
    policy: &'a dyn InferencePolicy<'db>,
    db: &'db dyn Db,
    sess: &'a InferenceSession<'db>,
    options: ReductionOptions,
    out: &'a mut Reduced<'db>,
    unchecked: &'a mut bool,
}

impl<'db> ReduceCtx<'_, 'db> {
    fn reduce(&mut self, c: Constraint<'db>) -> bool {
        self.policy
            .reduce_with(self.db, self.sess, c, self.out, self.unchecked)
    }
}

/// Decompose a non-ground, non-variable constraint structurally, recursing
/// through `policy.reduce_with` so the calling policy sees every derived
/// constraint.
///
/// Covers rigid type variables and captures, supertype projection and
/// argument-wise containment for parameterized types (§18.2.3), element-wise
/// array reduction, parameter- and return-wise function reduction, and
/// intersection decomposition.
pub(crate) fn reduce_structural<'db>(
    policy: &dyn InferencePolicy<'db>,
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    c: Constraint<'db>,
    options: ReductionOptions,
    out: &mut Reduced<'db>,
    unchecked: &mut bool,
) -> bool {
    let mut ctx = ReduceCtx {
        policy,
        db,
        sess,
        options,
        out,
        unchecked,
    };
    reduce_structural_inner(&mut ctx, c)
}

fn reduce_structural_inner<'db>(ctx: &mut ReduceCtx<'_, 'db>, mut c: Constraint<'db>) -> bool {
    let db = ctx.db;
    salsa::Database::unwind_if_revision_cancelled(db);
    let sess = ctx.sess;
    let options = ctx.options;

    // Unwrap top-level type aliases iteratively with a cycle guard so
    // non-ground constraints over aliases reduce through their expansions.
    let mut seen_aliases = rustc_hash::FxHashSet::default();
    while let TypeKind::Alias { expansion, .. } = c.lhs.kind(db) {
        if !seen_aliases.insert(c.lhs) {
            return true;
        }
        c.lhs = if c.lhs.nullability(db) == Nullability::Nullable {
            expansion.or_null(db)
        } else {
            *expansion
        };
    }
    seen_aliases.clear();
    while let TypeKind::Alias { expansion, .. } = c.rhs.kind(db) {
        if !seen_aliases.insert(c.rhs) {
            return true;
        }
        c.rhs = if c.rhs.nullability(db) == Nullability::Nullable {
            expansion.or_null(db)
        } else {
            *expansion
        };
    }

    // §18.2.4: a rigid type variable or capture is never equal to a class,
    // interface, array, or function type.
    if c.rel == Rel::Equal
        && matches!(
            (c.lhs.kind(db), c.rhs.kind(db)),
            (
                TypeKind::TypeParam { .. } | TypeKind::Captured { .. },
                TypeKind::Applied { .. } | TypeKind::Array(_) | TypeKind::Function { .. }
            ) | (
                TypeKind::Applied { .. } | TypeKind::Array(_) | TypeKind::Function { .. },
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
            TypeKind::Applied { .. } | TypeKind::Array(_) | TypeKind::Function { .. }
        )
    {
        return reduce_type_variable(ctx, *owner, *index, c);
    }

    // §18.2.3: no class, interface, array, or function type is a subtype of a
    // declared (rigid) type variable (inference variables were already
    // intercepted via `sess.var_of`).
    if c.rel == Rel::Subtype
        && matches!(
            c.lhs.kind(db),
            TypeKind::Applied { .. } | TypeKind::Array(_) | TypeKind::Function { .. }
        )
        && matches!(c.rhs.kind(db), TypeKind::TypeParam { .. })
    {
        return false;
    }

    // §18.2.3 for a capture (JLS 5.1.10): it lies below what its upper bound
    // lies below, and above only its lower bound and what lies below that.
    // Unfold iteratively with a cycle guard because mutually bounded captures
    // rotate through `captured_upper` without terminating on their own.
    if c.rel == Rel::Subtype {
        if matches!(c.lhs.kind(db), TypeKind::Captured { .. }) {
            let mut seen_captures = rustc_hash::FxHashSet::default();
            let mut lhs = c.lhs;
            while let TypeKind::Captured { upper, .. } = lhs.kind(db) {
                if !seen_captures.insert(lhs) {
                    return true;
                }
                let next = lhs.captured_upper(db).unwrap_or(*upper);
                lhs = if lhs.nullability(db) == Nullability::Nullable {
                    next.or_null(db)
                } else {
                    next
                };
            }
            return ctx.reduce(Constraint { lhs, ..c });
        }
        if matches!(c.rhs.kind(db), TypeKind::Captured { .. }) {
            let mut seen_captures = rustc_hash::FxHashSet::default();
            let mut rhs = c.rhs;
            while let TypeKind::Captured { lower, .. } = rhs.kind(db) {
                if !seen_captures.insert(rhs) {
                    return true;
                }
                match lower {
                    Some(lower) => {
                        rhs = if rhs.nullability(db) == Nullability::Nullable {
                            lower.or_null(db)
                        } else {
                            *lower
                        };
                    }
                    None => return false,
                }
            }
            return ctx.reduce(Constraint { rhs, ..c });
        }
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
            la.iter()
                .zip(ra.iter())
                .enumerate()
                .all(|(i, (l, r))| reduce_type_argument(ctx, (owner, i), la, l, r, c.rel, c.source))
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
                Some(lhs) => ctx.reduce(Constraint { lhs, ..c }),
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
            la.iter()
                .zip(ra.iter())
                .enumerate()
                .all(|(i, (l, r))| reduce_type_argument(ctx, (*lb, i), la, l, r, c.rel, c.source))
                && match (lo, ro) {
                    (Some(lo), Some(ro)) => ctx.reduce(Constraint {
                        lhs: *lo,
                        rhs: *ro,
                        ..c
                    }),
                    _ => true,
                }
        }
        // Same generic declaration with mismatched arities: parameterized-to-raw
        // `G<T1..Tn> <: G` holds (JLS §4.10.2), while raw-to-parameterized
        // `G <: G<T1..Tn>` and any arity mismatch under equality (`G = G<T1..Tn>`,
        // JLS §18.2.4) reduce to `false`.
        (
            TypeKind::Applied {
                base: lb, args: la, ..
            },
            TypeKind::Applied {
                base: rb, args: ra, ..
            },
        ) if lb == rb && la.len() != ra.len() => {
            c.rel == Rel::Subtype
                && (ra.is_empty()
                    || (!options.strict_wildcard_containment
                        && la.is_empty()
                        && ra.iter().all(|a| matches!(a, TypeArg::Star))))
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
                ctx.reduce(Constraint {
                    lhs: *le,
                    rhs: *re,
                    ..c
                })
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
        (TypeKind::Array(_), TypeKind::Function { .. })
        | (TypeKind::Function { .. }, TypeKind::Array(_))
            if matches!(c.rel, Rel::Subtype | Rel::Equal) =>
        {
            false
        }
        // Two function types with as many inputs reduce part by part; function
        // types of different arity or suspend-ness are unrelated. A Kotlin
        // extension function type's receiver is its first input, so
        // `A.(B) -> C` meets `(A, B) -> C`, as `check_function_subtype` reads
        // them; Java has no receiver. A `suspend` function type and a plain
        // one are unrelated: Kotlin converts only an argument, before it is
        // constrained.
        //
        // Each relation preserves its own strength: under `Rel::Compatible`
        // (JLS §18.2.1/§18.2.2 lambda/method-reference compatibility), inputs
        // and results relate by `Rel::Compatible` (boxing and raw unchecked
        // conversion allowed); under `Rel::Subtype` (strict subtyping) inputs
        // and results relate strictly by `Rel::Subtype`; under
        // `Rel::SubtypeUnchecked` they relate by `Rel::SubtypeUnchecked`; and
        // under `Rel::Equal` every part is equal.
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
        ) => {
            if ls != rs || lr.iter().count() + lp.len() != rr.iter().count() + rp.len() {
                return false;
            }
            let source = c.source;
            let equal = c.rel == Rel::Equal;
            let part_rel = c.rel;
            let mut pairs: Vec<(Type<'db>, Type<'db>, Rel)> = Vec::with_capacity(lp.len() + 2);
            pairs.extend(
                rr.iter()
                    .chain(rp)
                    .copied()
                    .zip(lr.iter().chain(lp).copied())
                    .map(|(r, l)| (r, l, part_rel)),
            );
            // A `Unit`/`void` result accepts any lambda body: Kotlin coerces
            // the lambda's last expression to `Unit`, and a Java expression
            // lambda is void-compatible when its body is a statement
            // expression (§15.27.3). Neither says anything about the body's
            // type.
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
                pairs.push((*lret, *rret, part_rel));
            }
            pairs.into_iter().all(|(lhs, rhs, rel)| {
                ctx.reduce(Constraint {
                    lhs,
                    rhs,
                    rel,
                    source,
                })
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
                Some(lhs) => ctx.reduce(Constraint { lhs, ..c }),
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
            .all(|part| ctx.reduce(Constraint { rhs: *part, ..c })),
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
/// subtype checker's nominal comparison applies (`SPC-0510`): with
/// `class Producer<out T>`, `Producer<Cat> <: Producer<α>` gives `Cat <: α`,
/// and with `class Consumer<in T>`, `Consumer<Animal> <: Consumer<α>` gives
/// `α <: Animal`. Under equality, for an invariant parameter, or when
/// `declaration_site_variance` is `false` (Java has no declaration-site
/// variance), a bare pair stays an equality, as JLS 18.2.3 states.
fn reduce_type_argument<'db>(
    ctx: &mut ReduceCtx<'_, 'db>,
    param: (TypeId<'db>, usize),
    lhs_args: &[TypeArg<'db>],
    l: &TypeArg<'db>,
    r: &TypeArg<'db>,
    rel: Rel,
    source: BoundSource,
) -> bool {
    let db = ctx.db;
    let sess = ctx.sess;
    let options = ctx.options;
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
        // `Resolve.MostSpecificCheck` finds. In Kotlin K2, star projections
        // match open generic parameters during specificity comparison so a
        // non-generic `Dataset<*>` overload ties and beats `<T> Dataset<T>`.
        (Star | Covariant(_) | Contravariant(_), Invariant(_))
            if options.strict_wildcard_containment && sess.uncaptured_wildcards =>
        {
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
                raw(db, object).with_nullability_stripped(db),
                Rel::Equal,
            )
        }
        (Star, _) | (_, Star) if options.strict_wildcard_containment && rel == Rel::Equal => {
            return false;
        }
        // During applicability, an uncaptured ground wildcard (such as a type
        // variable's declared bound `K extends A<?>`) is not contained by an
        // invariant argument position. An improper covariant wildcard
        // (`? extends α`, left uncaptured by `capture_propagated_return` for a
        // nested generic call's return type) still flows through to the
        // `(Covariant(s), Invariant(t))` rule below.
        (Star | Covariant(_) | Contravariant(_), Invariant(_))
            if options.strict_wildcard_containment
                && sess.capture_star_arguments
                && !matches!(l, Covariant(s) if !sess.is_ground(db, *s)) =>
        {
            return false;
        }
        // In Kotlin, star projection (`List<*>`) projects covariant positions
        // to the type parameter's upper bound (`Any?` when unbounded), so
        // `List<*> <: Iterable<α>` bounds `Any? <: α` instead of leaving `α`
        // unconstrained.
        (Star, Covariant(t)) if !options.strict_wildcard_containment && rel == Rel::Subtype => {
            let upper = star_projection_upper_bound(
                db,
                sess.view,
                param.0,
                param.1,
                lhs_args,
                &mut FxHashSet::default(),
            );
            (upper, *t, Rel::Subtype)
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
    ctx.reduce(Constraint {
        lhs,
        rhs,
        rel,
        source,
    })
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
    ctx: &mut ReduceCtx<'_, 'db>,
    mut owner: TypeId<'db>,
    mut index: u16,
    c: Constraint<'db>,
) -> bool {
    let db = ctx.db;
    let sess = ctx.sess;
    if matches!(owner.origin(db), vlie_salsa::DeclOrigin::Error) {
        return true;
    }
    // Follow declared type-variable bounds iteratively with a cycle guard,
    // including cross-owner bounds (`<S extends T>` inside `class Insert<T>`)
    // as well as sibling bounds (`<T, U extends T>`), so cyclic declarations
    // never overflow the stack (`REQ-9889`).
    let mut visited = FxHashSet::default();
    let ids = loop {
        if !visited.insert((owner, index)) {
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
            if let Some(written) =
                crate::declared_bounds::declared_bounds_as_written(db, sess.view, owner, index)
                && let Some((next_owner, next_index)) =
                    written.iter().find_map(|b| match b.kind(db) {
                        TypeKind::TypeParam {
                            owner: bo,
                            index: bi,
                        } if !matches!(bo.origin(db), vlie_salsa::DeclOrigin::Error) => {
                            Some((*bo, *bi))
                        }
                        _ => None,
                    })
            {
                owner = next_owner;
                index = next_index;
                continue;
            }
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
    let platform = sess.view.target_platform(db);
    let reaches_target = |base: TypeId<'db>| {
        base == *target || vlie_def::same_mapped_type(db, platform, base, *target)
    };
    let reaching = bounds.into_iter().find(|bound| {
        matches!(bound.kind(db), TypeKind::Applied { base, .. } if reaches_target(*base))
            || crate::parameterized_supertypes(db, sess.view, *bound)
                .iter()
                .any(|s| {
                    matches!(s.kind(db), TypeKind::Applied { base, .. } if reaches_target(*base))
                })
    });
    match reaching {
        Some(bound) => ctx.reduce(Constraint { lhs: bound, ..c }),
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

/// Upper bound of a Kotlin star-projected type argument at `(owner, index)`:
/// the instantiated upper bound (or canonical minimal intersection when multiple
/// upper bounds are declared), substituting sibling type parameters of `owner`
/// from `owner_args` with a cycle guard, or `kotlin.Any?` when unbounded.
fn star_projection_upper_bound<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: usize,
    owner_args: &[TypeArg<'db>],
    visiting: &mut FxHashSet<(TypeId<'db>, usize)>,
) -> Type<'db> {
    let any_nullable = || {
        crate::kotlin_view::kotlin_class(db, view, "Any", Box::new([]))
            .map(|any| any.or_null(db))
            .unwrap_or_else(|| Type::new_error(db))
    };
    if !visiting.insert((owner, index)) {
        return any_nullable();
    }
    let result = (|| {
        let idx = u16::try_from(index).ok()?;
        let raw_bounds = crate::declared_bounds::type_parameter_upper_bounds(db, view, owner, idx);
        if raw_bounds.is_empty() {
            return None;
        }
        let mut resolved = Vec::with_capacity(raw_bounds.len());
        for bound in raw_bounds {
            if super::contains_unresolved_type(db, bound) {
                continue;
            }
            let instantiated = instantiate_star_bound(db, view, owner, bound, owner_args, visiting);
            if matches!(instantiated.kind(db), TypeKind::Error) {
                continue;
            }
            match instantiated.kind(db) {
                TypeKind::Intersection(parts) => resolved.extend(parts.iter().copied()),
                _ => resolved.push(instantiated),
            }
        }
        let is_default_top = |t: Type<'db>| {
            (t.is_bare(db, vlie_salsa::WellKnownType::KotlinAny)
                && t.nullability(db) != Nullability::NotNull)
                || t.is_bare(db, vlie_salsa::WellKnownType::JavaLangObject)
        };
        if resolved.iter().any(|&t| !is_default_top(t)) {
            resolved.retain(|&t| !is_default_top(t));
        }
        if resolved.is_empty() {
            return None;
        }
        let mut owners = FxHashSet::default();
        for &ty in &resolved {
            collect_type_variable_owners(db, ty, &mut owners);
        }
        let mut checker = SubtypeChecker::with_distinct_rigid(db, view, owners);
        let mut minimal: Vec<Type<'db>> = Vec::new();
        for cand in resolved {
            if minimal.iter().any(|&kept| checker.is_subtype(kept, cand)) {
                continue;
            }
            minimal.retain(|&kept| !checker.is_subtype(cand, kept));
            minimal.push(cand);
        }
        match minimal.as_slice() {
            [] => None,
            [only] => Some(*only),
            _ => {
                let null = if minimal
                    .iter()
                    .any(|t| t.nullability(db) == Nullability::NotNull)
                {
                    Nullability::NotNull
                } else if minimal
                    .iter()
                    .all(|t| t.nullability(db) == Nullability::Unknown)
                {
                    Nullability::Unknown
                } else {
                    Nullability::Nullable
                };
                Some(Type::new(
                    db,
                    TypeKind::Intersection(minimal.into_boxed_slice()),
                    null,
                ))
            }
        }
    })();
    visiting.remove(&(owner, index));
    result.unwrap_or_else(any_nullable)
}

/// Maximum recursive substitution depth inside [`instantiate_star_bound_with_polarity`].
const MAX_STAR_BOUND_DEPTH: usize = 32;

struct StarBoundCtx<'a, 'db> {
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    owner: TypeId<'db>,
    owner_args: &'a [TypeArg<'db>],
}

/// Substitute `owner`'s type parameters inside a star-projected upper bound
/// using the enclosing type's actual arguments `owner_args`, preserving
/// sibling projections (`*`, `out`, `in`) when they land in type arguments.
fn instantiate_star_bound<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    owner: TypeId<'db>,
    ty: Type<'db>,
    owner_args: &[TypeArg<'db>],
    visiting: &mut FxHashSet<(TypeId<'db>, usize)>,
) -> Type<'db> {
    let ctx = StarBoundCtx {
        db,
        view,
        owner,
        owner_args,
    };
    instantiate_star_bound_with_polarity(&ctx, ty, true, 0, visiting)
}

fn instantiate_star_bound_with_polarity<'db>(
    ctx: &StarBoundCtx<'_, 'db>,
    ty: Type<'db>,
    covariant: bool,
    depth: usize,
    visiting: &mut FxHashSet<(TypeId<'db>, usize)>,
) -> Type<'db> {
    let db = ctx.db;
    db.unwind_if_revision_cancelled();
    if !ty.mentions_type_param_of(db, ctx.owner) {
        return ty;
    }
    if depth >= MAX_STAR_BOUND_DEPTH {
        return Type::new_error(db);
    }
    let view = ctx.view;
    let owner = ctx.owner;
    let owner_args = ctx.owner_args;
    let null = ty.nullability(db);
    let lift_null = |t: Type<'db>, n: Nullability| match n {
        Nullability::Nullable => t.or_null(db),
        Nullability::Unknown if t.nullability(db) == Nullability::NotNull => {
            t.with_top_nullability(db, Nullability::Unknown)
        }
        _ => t,
    };
    let any_nullable = || {
        crate::kotlin_view::kotlin_class(db, view, "Any", Box::new([]))
            .map(|any| any.or_null(db))
            .unwrap_or_else(|| Type::new_error(db))
    };
    let nothing = || Type::new(db, TypeKind::Never, Nullability::NotNull);
    match ty.kind(db) {
        TypeKind::TypeParam {
            owner: tp_owner,
            index,
        } if *tp_owner == owner => {
            let i = usize::from(*index);
            let replacement = if covariant {
                match owner_args.get(i) {
                    Some(TypeArg::Invariant(t) | TypeArg::Covariant(t)) => *t,
                    Some(TypeArg::Star) => {
                        star_projection_upper_bound(db, view, owner, i, owner_args, visiting)
                    }
                    Some(TypeArg::Contravariant(_)) | None => any_nullable(),
                }
            } else {
                match owner_args.get(i) {
                    Some(TypeArg::Invariant(t) | TypeArg::Contravariant(t)) => *t,
                    Some(TypeArg::Covariant(_) | TypeArg::Star) | None => nothing(),
                }
            };
            lift_null(replacement, null)
        }
        TypeKind::Applied { base, args, outer } => {
            let new_outer = outer.map(|o| {
                instantiate_star_bound_with_polarity(ctx, o, covariant, depth + 1, visiting)
            });
            let declared_params = vlie_hir::class_type_params(db, view, *base);
            let new_args: Box<[TypeArg<'db>]> = args
                .iter()
                .enumerate()
                .map(|(arg_idx, arg)| {
                    let declared_var = declared_params
                        .get(arg_idx)
                        .map_or(vlie_def::Variance::Invariant, |tp| tp.variance);
                    instantiate_star_type_arg(
                        ctx,
                        arg,
                        declared_var,
                        covariant,
                        depth + 1,
                        visiting,
                    )
                })
                .collect();
            Type::new(
                db,
                TypeKind::Applied {
                    base: *base,
                    args: new_args,
                    outer: new_outer,
                },
                null,
            )
        }
        TypeKind::Array(elem) => Type::new(
            db,
            TypeKind::Array(instantiate_star_bound_with_polarity(
                ctx,
                *elem,
                covariant,
                depth + 1,
                visiting,
            )),
            null,
        ),
        TypeKind::Function {
            receiver,
            params,
            ret,
            suspend,
        } => Type::new(
            db,
            TypeKind::Function {
                receiver: receiver.map(|r| {
                    instantiate_star_bound_with_polarity(ctx, r, !covariant, depth + 1, visiting)
                }),
                params: params
                    .iter()
                    .map(|p| {
                        instantiate_star_bound_with_polarity(
                            ctx,
                            *p,
                            !covariant,
                            depth + 1,
                            visiting,
                        )
                    })
                    .collect(),
                ret: instantiate_star_bound_with_polarity(
                    ctx,
                    *ret,
                    covariant,
                    depth + 1,
                    visiting,
                ),
                suspend: *suspend,
            },
            null,
        ),
        TypeKind::Intersection(parts) => Type::new(
            db,
            TypeKind::Intersection(
                parts
                    .iter()
                    .map(|p| {
                        instantiate_star_bound_with_polarity(
                            ctx,
                            *p,
                            covariant,
                            depth + 1,
                            visiting,
                        )
                    })
                    .collect(),
            ),
            null,
        ),
        TypeKind::Flexible { lower, upper } => Type::new(
            db,
            TypeKind::Flexible {
                lower: instantiate_star_bound_with_polarity(
                    ctx,
                    *lower,
                    covariant,
                    depth + 1,
                    visiting,
                ),
                upper: instantiate_star_bound_with_polarity(
                    ctx,
                    *upper,
                    covariant,
                    depth + 1,
                    visiting,
                ),
            },
            null,
        ),
        _ => ty,
    }
}

/// Instantiate one type argument inside a star-projected upper bound,
/// preserving the projection (`*`, `out`, `in`) of a sibling type parameter
/// rather than stripping it into an invariant argument.
fn instantiate_star_type_arg<'db>(
    ctx: &StarBoundCtx<'_, 'db>,
    arg: &TypeArg<'db>,
    declared_var: vlie_def::Variance,
    covariant: bool,
    depth: usize,
    visiting: &mut FxHashSet<(TypeId<'db>, usize)>,
) -> TypeArg<'db> {
    use vlie_def::Variance;
    let db = ctx.db;
    let view = ctx.view;
    let owner = ctx.owner;
    let owner_args = ctx.owner_args;
    let lift_null = |t: Type<'db>, n: Nullability| match n {
        Nullability::Nullable => t.or_null(db),
        Nullability::Unknown if t.nullability(db) == Nullability::NotNull => {
            t.with_top_nullability(db, Nullability::Unknown)
        }
        _ => t,
    };
    let sibling_param = |t: Type<'db>| match t.kind(db) {
        TypeKind::TypeParam {
            owner: tp_owner,
            index,
        } if *tp_owner == owner => Some((usize::from(*index), t.nullability(db))),
        _ => None,
    };
    match arg {
        TypeArg::Star => TypeArg::Star,
        TypeArg::Invariant(t) => {
            if let Some((i, tp_null)) = sibling_param(*t) {
                return match owner_args.get(i) {
                    Some(TypeArg::Invariant(sib)) => TypeArg::Invariant(lift_null(*sib, tp_null)),
                    Some(TypeArg::Covariant(sib)) => {
                        if declared_var == Variance::Contravariant {
                            TypeArg::Star
                        } else {
                            TypeArg::Covariant(lift_null(*sib, tp_null))
                        }
                    }
                    Some(TypeArg::Contravariant(sib)) => {
                        if declared_var == Variance::Covariant {
                            TypeArg::Star
                        } else {
                            TypeArg::Contravariant(lift_null(*sib, tp_null))
                        }
                    }
                    Some(TypeArg::Star) => {
                        if declared_var == Variance::Contravariant {
                            TypeArg::Star
                        } else {
                            let upper = star_projection_upper_bound(
                                db, view, owner, i, owner_args, visiting,
                            );
                            TypeArg::Covariant(lift_null(upper, tp_null))
                        }
                    }
                    None => TypeArg::Star,
                };
            }
            let polarity = match declared_var {
                Variance::Contravariant => !covariant,
                Variance::Covariant | Variance::Invariant => covariant,
            };
            TypeArg::Invariant(instantiate_star_bound_with_polarity(
                ctx, *t, polarity, depth, visiting,
            ))
        }
        TypeArg::Covariant(t) => {
            if let Some((i, tp_null)) = sibling_param(*t) {
                return match owner_args.get(i) {
                    Some(TypeArg::Invariant(sib) | TypeArg::Covariant(sib)) => {
                        TypeArg::Covariant(lift_null(*sib, tp_null))
                    }
                    Some(TypeArg::Star) => {
                        let upper =
                            star_projection_upper_bound(db, view, owner, i, owner_args, visiting);
                        TypeArg::Covariant(lift_null(upper, tp_null))
                    }
                    Some(TypeArg::Contravariant(_)) | None => TypeArg::Star,
                };
            }
            TypeArg::Covariant(instantiate_star_bound_with_polarity(
                ctx, *t, covariant, depth, visiting,
            ))
        }
        TypeArg::Contravariant(t) => {
            if let Some((i, tp_null)) = sibling_param(*t) {
                return match owner_args.get(i) {
                    Some(TypeArg::Invariant(sib) | TypeArg::Contravariant(sib)) => {
                        TypeArg::Contravariant(lift_null(*sib, tp_null))
                    }
                    Some(TypeArg::Covariant(_) | TypeArg::Star) | None => TypeArg::Star,
                };
            }
            TypeArg::Contravariant(instantiate_star_bound_with_polarity(
                ctx, *t, !covariant, depth, visiting,
            ))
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

#[cfg(test)]
mod tests;
