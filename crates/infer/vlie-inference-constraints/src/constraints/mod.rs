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

use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_type_model::{Type, TypeArg, TypeKind};
use vlie_type_relations::subtype_checker::{SubtypeChecker, variance_owner};

use super::bounds::Bound;
use super::{Constraint, InferencePolicy, InferenceSession, Reduced, Rel};

mod capture;
mod containment;
mod resolve;
mod star_bound;
mod type_variable;

pub use resolve::{captured_type, has_unreadable_bounds, preferring_proper, resolve_lower_lub};
pub(crate) use vlie_type_views::type_keys::raw;
pub use vlie_type_views::type_keys::{canonical_type_key, collect_type_variable_owners};

/// Policy-controlled switches for neutral structural constraint reduction.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ReductionOptions {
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
pub fn reduce_var_bound<'db>(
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
/// intersection decomposition. Every relation but [`Rel::Equal`] is read as
/// subtyping, and is the relation of the constraints derived from it.
pub fn reduce_structural<'db>(
    policy: &dyn InferencePolicy<'db>,
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    c: Constraint<'db>,
    options: ReductionOptions,
    out: &mut Reduced<'db>,
    unchecked: &mut bool,
) -> bool {
    let ctx = &mut ReduceCtx {
        policy,
        db,
        sess,
        options,
        out,
        unchecked,
    };
    salsa::Database::unwind_if_revision_cancelled(db);
    let equality = c.rel == Rel::Equal;
    match (c.lhs.kind(db), c.rhs.kind(db)) {
        // §18.2.4: a rigid type variable or capture is never equal to a class,
        // interface, array, or function type.
        (
            TypeKind::TypeParam { .. } | TypeKind::Captured { .. },
            TypeKind::Applied { .. } | TypeKind::Array(_) | TypeKind::Function { .. },
        )
        | (
            TypeKind::Applied { .. } | TypeKind::Array(_) | TypeKind::Function { .. },
            TypeKind::TypeParam { .. } | TypeKind::Captured { .. },
        ) if equality => false,
        // §18.2.3: a declared type variable on the left of `S <: T` has only
        // its bounds as supertypes.
        (
            TypeKind::TypeParam { owner, index },
            TypeKind::Applied { .. } | TypeKind::Array(_) | TypeKind::Function { .. },
        ) => type_variable::reduce_type_variable(ctx, *owner, *index, c),
        // §18.2.3: no class, interface, array, or function type is a subtype
        // of a declared (rigid) type variable (inference variables were
        // already intercepted via `sess.var_of`).
        (
            TypeKind::Applied { .. } | TypeKind::Array(_) | TypeKind::Function { .. },
            TypeKind::TypeParam { .. },
        ) => false,
        (TypeKind::Captured { .. }, _) | (_, TypeKind::Captured { .. }) if !equality => {
            capture::reduce_capture(ctx, c)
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
        ) => reduce_class_types(ctx, (*lb, la, *lo), (*rb, ra, *ro), c),
        // JLS §4.10.3 & §18.2.3: array covariance applies only to reference
        // element types. A primitive array (`double[]`, `int[]`, …) is never a
        // subtype of or equal to `T[]` or a different primitive array.
        (TypeKind::Array(le), TypeKind::Array(re)) => match (le.kind(db), re.kind(db)) {
            (TypeKind::Primitive(le), TypeKind::Primitive(re)) => le == re,
            (TypeKind::Primitive(_), _) | (_, TypeKind::Primitive(_)) => false,
            _ => ctx.reduce(Constraint {
                lhs: *le,
                rhs: *re,
                ..c
            }),
        },
        // §4.10.3: an array type's direct JVM class/interface supertypes are
        // only `java.lang.Object`, `java.lang.Cloneable`, and
        // `java.io.Serializable`. No class or interface type is a subtype of
        // or equal to an array type, and no array type is equal to any class
        // or interface type or a subtype of any other class or interface
        // (whether generic or non-generic).
        (TypeKind::Array(_), TypeKind::Applied { base, .. }) => {
            !equality
                && [
                    WellKnownType::JavaLangObject,
                    WellKnownType::JavaLangCloneable,
                    WellKnownType::JavaIoSerializable,
                ]
                .iter()
                .any(|supertype| base.is(db, *supertype))
        }
        (TypeKind::Applied { .. } | TypeKind::Function { .. }, TypeKind::Array(_))
        | (TypeKind::Array(_), TypeKind::Function { .. }) => false,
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
            let inputs = |receiver: &Option<Type<'db>>, params: &[Type<'db>]| -> Vec<Type<'db>> {
                receiver.iter().chain(params).copied().collect()
            };
            let (lhs_inputs, rhs_inputs) = (inputs(lr, lp), inputs(rr, rp));
            ls == rs
                && lhs_inputs.len() == rhs_inputs.len()
                && rhs_inputs
                    .into_iter()
                    .zip(lhs_inputs)
                    .all(|(lhs, rhs)| ctx.reduce(Constraint { lhs, rhs, ..c }))
                && reduce_function_results(ctx, *lret, *rret, c)
        }
        // §18.2.3: `I1 & .. & In <: T` holds through a component that is a
        // subtype of `T`'s class; javac's `asSuper` takes the first one that
        // is, and with none the constraint is false.
        (TypeKind::Intersection(parts), TypeKind::Applied { base: rb, .. }) if !equality => {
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
        (_, TypeKind::Intersection(parts)) if !equality => parts
            .iter()
            .all(|part| ctx.reduce(Constraint { rhs: *part, ..c })),
        // Mentions an unfixed variable but does not decompose: it is revisited
        // once incorporation or fixing has made it ground.
        _ => true,
    }
}

/// The results of two function types `c` relates, `lhs` of its left side.
/// Each relation preserves its own strength on them as on the inputs: under
/// `Rel::Compatible` (JLS §18.2.1/§18.2.2 lambda/method-reference
/// compatibility) boxing and raw unchecked conversion are allowed, under
/// `Rel::Subtype` they aren't, and under `Rel::Equal` every part is equal.
///
/// Two function types with as many inputs reduce part by part; function types
/// of different arity or suspend-ness are unrelated. A Kotlin extension
/// function type's receiver is its first input, so `A.(B) -> C` meets
/// `(A, B) -> C`, as `check_function_subtype` reads them; Java has no
/// receiver. A `suspend` function type and a plain one are unrelated: Kotlin
/// converts only an argument, before it is constrained.
fn reduce_function_results<'db>(
    ctx: &mut ReduceCtx<'_, 'db>,
    lhs: Type<'db>,
    rhs: Type<'db>,
    c: Constraint<'db>,
) -> bool {
    let db = ctx.db;
    // A `Unit`/`void` result accepts any lambda body: Kotlin coerces the
    // lambda's last expression to `Unit`, and a Java expression lambda is
    // void-compatible when its body is a statement expression (§15.27.3).
    // Neither says anything about the body's type.
    let accepts_any = matches!(rhs.kind(db), TypeKind::Unit);
    // When `skip_nested_functional_return` is set (Java), a lambda or method
    // reference returned by a lambda has no type of its own: against a result
    // that is still an inference variable it is a poly expression with no
    // target yet, which bounds nothing (JLS 18.2.1, 15.12.2.2: it is not
    // pertinent to applicability).
    let has_no_target = ctx.options.skip_nested_functional_return
        && matches!(lhs.kind(db), TypeKind::Function { .. })
        && !ctx.sess.is_ground(db, rhs);
    if c.rel != Rel::Equal && (accepts_any || has_no_target) {
        return true;
    }
    ctx.reduce(Constraint { lhs, rhs, ..c })
}

/// The class, type arguments and enclosing type of a class type.
type ClassParts<'a, 'db> = (TypeId<'db>, &'a [TypeArg<'db>], Option<Type<'db>>);

/// Two class types, the sides of `c`. Parameterizations of one class, or of
/// the two classes of a JVM mapped-type pair, relate by their arguments; a
/// subtype relates by its supertype that is a parameterization of the other's
/// class.
fn reduce_class_types<'db>(
    ctx: &mut ReduceCtx<'_, 'db>,
    (lhs_class, lhs_args, lhs_outer): ClassParts<'_, 'db>,
    (rhs_class, rhs_args, rhs_outer): ClassParts<'_, 'db>,
    c: Constraint<'db>,
) -> bool {
    let db = ctx.db;
    let view = ctx.sess.view;
    let equality = c.rel == Rel::Equal;
    if lhs_class == rhs_class {
        // Same generic declaration with mismatched arities:
        // parameterized-to-raw `G<T1..Tn> <: G` holds (JLS §4.10.2), while
        // raw-to-parameterized `G <: G<T1..Tn>` and any arity mismatch under
        // equality (`G = G<T1..Tn>`, JLS §18.2.4) reduce to `false`.
        if lhs_args.len() != rhs_args.len() {
            return !equality
                && (rhs_args.is_empty()
                    || (!ctx.options.strict_wildcard_containment
                        && lhs_args.is_empty()
                        && rhs_args.iter().all(|a| matches!(a, TypeArg::Star))));
        }
        // `Outer<A>.Inner<X>` against `Outer<B>.Inner<Y>` relates both
        // levels: the inner class's own arguments and the enclosing type's.
        return containment::reduce_type_arguments(ctx, lhs_class, lhs_args, rhs_args, c)
            && match (lhs_outer, rhs_outer) {
                (Some(lhs), Some(rhs)) => ctx.reduce(Constraint { lhs, rhs, ..c }),
                _ => true,
            };
    }
    // JVM mapped types: `kotlin.collections.List` and `java.util.List` are
    // the same type under two names, so a constraint relating them must
    // decompose their arguments rather than fall to the nominal check below.
    // Without it a Kotlin target never informed a Java-declared generic call —
    // `val a: List<String> = anyList()` left `T` uninformed and inferred
    // `List<error>`.
    let platform = view.target_platform(db);
    if lhs_args.len() == rhs_args.len()
        && vlie_declaration_types::same_mapped_type(db, platform, lhs_class, rhs_class)
    {
        // `MutableList<Dog> <: List<α>` reduces at `List<out E>`'s parameter,
        // the class the subtype checker's comparison reads.
        let owner = variance_owner(db, platform, lhs_class, rhs_class);
        return containment::reduce_type_arguments(ctx, owner, lhs_args, rhs_args, c);
    }
    // Whether one class lies below another at all is the subtype checker's
    // nominal answer, the one a proper pair gets (REQ-2440). Answering "no
    // information" instead made an unrelated class look applicable
    // (`Iterator` for `ofAll(Stream<? extends T>)`) once applicability ran on
    // the engine.
    let mut checker = SubtypeChecker::new(db, view);
    let mut is_subclass = |sub, sup| checker.is_subtype(raw(db, sub), raw(db, sup));
    // §18.2.3 has no rule for `S = G<...>` when `S` is not itself a
    // parameterization of `G` — equality between two different declared
    // generic bases can only ever hold both ways at once. Left as "no
    // information" instead, an equality this can never satisfy was silently
    // deferred and never revisited: a `List` argument's own
    // `PartialFunction<Integer, T>` supertype made `List<Month>` look like a
    // `Function1<Integer, List<T2>>` for any `T2` at all, because nothing ever
    // checked that the two return positions — `Month` and `List<T2>` — could
    // be equal.
    if equality {
        return is_subclass(lhs_class, rhs_class) && is_subclass(rhs_class, lhs_class);
    }
    // §18.2.3: `S <: G<T1..Tn>`, where `S` is not itself a parameterization of
    // `G`, reduces against the supertype of `S` that is. This is the commonest
    // constraint a generic call produces — an `ArrayList<String>` argument for
    // a `List<T>` parameter.
    let supertypes = vlie_type_hierarchy::supertypes::parameterized_supertypes(db, view, c.lhs);
    let of_class = |same: &dyn Fn(TypeId<'db>) -> bool| {
        supertypes
            .iter()
            .copied()
            .find(|s| matches!(s.kind(db), TypeKind::Applied { base, .. } if same(*base)))
    };
    // A Kotlin `MutableList` is a Java `Collection` under its other name.
    let projected = of_class(&|class| class == rhs_class).or_else(|| {
        of_class(&|class| vlie_declaration_types::same_mapped_type(db, platform, class, rhs_class))
    });
    match projected {
        Some(lhs) => ctx.reduce(Constraint { lhs, ..c }),
        // No parameterization of `T`'s class among `S`'s supertypes: JLS
        // reduces to `false`.
        None => is_subclass(lhs_class, rhs_class),
    }
}
