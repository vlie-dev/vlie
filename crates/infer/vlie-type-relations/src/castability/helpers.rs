// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type-argument containment, capture rewriting, bound lookup, and structural
//! helpers for Java castability.

use vlie_declaration_index::ClassViewKey;
use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use crate::subtype_checker::SubtypeChecker;

use super::{Castability, MAX_DEPTH, MAX_TYPE_DEPTH, cast};

/// The type arguments of a class type and of each class type enclosing it,
/// outermost first (javac's `allparams`).
pub(super) fn all_params<'db>(db: &'db dyn Db, ty: Type<'db>) -> Vec<TypeArg<'db>> {
    all_params_depth(db, ty, 0)
}

fn all_params_depth<'db>(db: &'db dyn Db, ty: Type<'db>, depth: u8) -> Vec<TypeArg<'db>> {
    if depth >= MAX_TYPE_DEPTH {
        return Vec::new();
    }
    match ty.kind(db) {
        TypeKind::Applied { args, outer, .. } => {
            let mut params = outer
                .map(|o| all_params_depth(db, o, depth + 1))
                .unwrap_or_default();
            params.extend(args.iter().cloned());
            params
        }
        _ => Vec::new(),
    }
}

/// Whether two argument lists hold a pair of provably distinct arguments,
/// so no type has both parameterizations (JLS 4.5, javac's
/// `disjointTypes`). Lists of different lengths, a raw side among them,
/// decide nothing.
pub(super) fn disjoint_params<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    a: &[TypeArg<'db>],
    b: &[TypeArg<'db>],
    depth: u8,
) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .any(|(x, y)| disjoint(db, view, &as_wildcard(db, x), &as_wildcard(db, y), depth))
}

/// A capture in a type-argument position as the wildcard it stands for, as
/// javac's `isCastable` rewrites one before comparing arguments
/// (`Types.rewriteQuantifiers`): `? super L` for a capture with the lower
/// bound `L`, `?` for one bounded by `Object`, and `? extends U` for its upper
/// bound `U` otherwise. A bound that is itself a capture reads as that
/// capture's own bound on the same side, as javac's rewriter visits it.
pub(super) fn as_wildcard<'db>(db: &'db dyn Db, arg: &TypeArg<'db>) -> TypeArg<'db> {
    as_wildcard_within(db, arg, 0, &mut Vec::new())
}

/// [`as_wildcard`] of an argument in the bounds of the captures `within`,
/// `depth` levels down. An argument that leads back to one of them reads as
/// `?`.
fn as_wildcard_within<'db>(
    db: &'db dyn Db,
    arg: &TypeArg<'db>,
    depth: u8,
    within: &mut Vec<Type<'db>>,
) -> TypeArg<'db> {
    let TypeArg::Invariant(t) = arg else {
        return arg.clone();
    };
    let TypeKind::Captured { lower, .. } = t.kind(db) else {
        return arg.clone();
    };
    if within.contains(t) {
        return TypeArg::Star;
    }
    if let Some(lower) = lower {
        let outside = within.len();
        within.push(*t);
        let mut lower = *lower;
        while let TypeKind::Captured { lower: deeper, .. } = lower.kind(db) {
            if within.contains(&lower) {
                within.truncate(outside);
                return TypeArg::Star;
            }
            within.push(lower);
            match deeper {
                Some(deeper) => lower = *deeper,
                None => {
                    within.truncate(outside);
                    return TypeArg::Star;
                }
            }
        }
        let wildcard = if within.contains(&lower) {
            TypeArg::Star
        } else {
            TypeArg::Contravariant(rewrite_captures(db, lower, depth + 1, within))
        };
        within.truncate(outside);
        return wildcard;
    }
    let outside = within.len();
    let mut upper = *t;
    while let Some(deeper) = upper.captured_upper(db)
        && !within.contains(&upper)
    {
        within.push(upper);
        upper = deeper;
    }
    let wildcard = if upper.is_bare(db, WellKnownType::JavaLangObject) || within.contains(&upper) {
        TypeArg::Star
    } else {
        TypeArg::Covariant(rewrite_captures(db, upper, depth + 1, within))
    };
    within.truncate(outside);
    wildcard
}

/// `t` with each capture in a type-argument position, at any depth, read as
/// the wildcard it stands for, as javac's rewriter visits a bound's own
/// arguments: the capture of `AbstractProject<?, ?>`'s `R extends
/// AbstractBuild<P, R>` is bounded by `AbstractBuild<CAP of P, ?>`, which
/// reads as `AbstractBuild<? extends AbstractProject<?, ?>, ?>`, so a
/// `MatrixBuild` is no provably distinct argument. `t` is in the bounds of
/// the captures `within`.
fn rewrite_captures<'db>(
    db: &'db dyn Db,
    t: Type<'db>,
    depth: u8,
    within: &mut Vec<Type<'db>>,
) -> Type<'db> {
    let TypeKind::Applied { base, args, outer } = t.kind(db) else {
        return t;
    };
    if depth > MAX_DEPTH {
        return t;
    }
    let args: Box<[TypeArg<'db>]> = args
        .iter()
        .map(|a| match a {
            TypeArg::Invariant(x) if matches!(x.kind(db), TypeKind::Captured { .. }) => {
                if depth >= MAX_DEPTH {
                    TypeArg::Star
                } else {
                    as_wildcard_within(db, a, depth + 1, within)
                }
            }
            TypeArg::Invariant(x) => {
                TypeArg::Invariant(rewrite_captures(db, *x, depth + 1, within))
            }
            TypeArg::Covariant(x) => {
                TypeArg::Covariant(rewrite_captures(db, *x, depth + 1, within))
            }
            TypeArg::Contravariant(x) => {
                TypeArg::Contravariant(rewrite_captures(db, *x, depth + 1, within))
            }
            TypeArg::Star => TypeArg::Star,
        })
        .collect();
    let outer = outer.map(|o| rewrite_captures(db, o, depth + 1, within));
    Type::new(
        db,
        TypeKind::Applied {
            base: *base,
            args,
            outer,
        },
        t.nullability(db),
    )
}

/// Whether no type is contained in both arguments (javac's `disjointType`).
pub(super) fn disjoint<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    a: &TypeArg<'db>,
    b: &TypeArg<'db>,
    depth: u8,
) -> bool {
    use TypeArg::{Contravariant, Covariant, Invariant, Star};
    match (a, b) {
        (Star, _) | (_, Star) => false,
        (Invariant(x), Invariant(y)) => {
            not_soft_subtype(db, view, *x, *y, depth) || not_soft_subtype(db, view, *y, *x, depth)
        }
        (Covariant(upper), Invariant(x)) | (Invariant(x), Covariant(upper)) => {
            not_soft_subtype(db, view, *x, *upper, depth)
        }
        (Contravariant(lower), Invariant(x)) | (Invariant(x), Contravariant(lower)) => {
            not_soft_subtype(db, view, *lower, *x, depth)
        }
        (Covariant(u1), Covariant(u2)) => cast(db, view, *u1, *u2, depth + 1) == Castability::Never,
        (Covariant(upper), Contravariant(lower)) | (Contravariant(lower), Covariant(upper)) => {
            not_soft_subtype(db, view, *lower, *upper, depth)
        }
        (Contravariant(_), Contravariant(_)) => false,
    }
}

/// Whether `t` provably isn't a subtype of `s` where either may stand for
/// some type (javac's `notSoftSubtype`): a type variable `t` stands for any
/// type its bound casts to, and a type variable or captured `s` for its
/// bound.
fn not_soft_subtype<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    t: Type<'db>,
    s: Type<'db>,
    depth: u8,
) -> bool {
    if same(db, t, s) || depth > MAX_DEPTH {
        return false;
    }
    // javac's `relaxBound`: a type variable reads as the erasure of the first
    // bound up its chain of variable bounds that isn't itself a variable
    // (`skipTypeVars`), so `V1 extends V` relaxes to `Object`, not to `V`.
    let relaxed = |s: Type<'db>| -> Option<Type<'db>> {
        if !is_type_variable(db, s) {
            return Some(s);
        }
        let mut s = s;
        for _ in 0..=MAX_DEPTH {
            if !is_type_variable(db, s) {
                return Some(erasure(db, view, s));
            }
            s = upper_bound(db, view, s)?;
        }
        None
    };
    if is_type_variable(db, t) {
        let (Some(upper), Some(s)) = (upper_bound(db, view, t), relaxed(s)) else {
            return false;
        };
        return cast(db, view, upper, s, depth + 1) == Castability::Never;
    }
    let Some(s) = relaxed(s) else {
        return false;
    };
    !subtype(db, view, t, s)
}

/// Whether the argument `outer` contains the argument `inner` (JLS 4.5.1).
pub(super) fn contains<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    outer: &TypeArg<'db>,
    inner: &TypeArg<'db>,
) -> bool {
    use TypeArg::{Contravariant, Covariant, Invariant};
    if outer.is_unbounded_wildcard(db) {
        return true;
    }
    match (outer, inner) {
        (Invariant(o), Invariant(i)) => same(db, *o, *i),
        (Covariant(o), Invariant(i) | Covariant(i)) => subtype(db, view, *i, *o),
        (Contravariant(o), Invariant(i) | Contravariant(i)) => subtype(db, view, *o, *i),
        _ => false,
    }
}

/// The upper bounds of a type variable or a captured variable (JLS 4.4,
/// 5.1.10): its declared bounds, each type of an intersection apart, or
/// `Object` when it declares none. `None` for a bound that can't be read.
pub(super) fn upper_bounds<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Option<Vec<Type<'db>>> {
    let declared: Vec<Type<'db>> = match ty.kind(db) {
        TypeKind::TypeParam { owner, index } => {
            let bounds = vlie_type_hierarchy::declared_bounds::declared_bounds_as_written(
                db, view, *owner, *index,
            )?;
            if bounds.is_empty() {
                return Some(vec![vlie_type_hierarchy::supertypes::object_type(db, view)]);
            }
            bounds.to_vec()
        }
        TypeKind::Captured { .. } => vec![ty.captured_upper(db)?],
        _ => return None,
    };
    declared
        .into_iter()
        .flat_map(|d| match d.kind(db) {
            TypeKind::Intersection(parts) => parts.to_vec(),
            _ => vec![d],
        })
        .map(|d| judgeable(db, d).then(|| strip(db, d)))
        .collect()
}

/// The one upper bound of a type variable or a captured variable; `None`
/// for an intersection, which `not_soft_subtype` doesn't judge.
fn upper_bound<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Option<Type<'db>> {
    match upper_bounds(db, view, ty)?.as_slice() {
        [one] => Some(*one),
        _ => None,
    }
}

/// How a cast goes that must go as each of several casts does: never when
/// one never does, unknown when one is unknown, and unchecked when one is.
pub(super) fn all_of(casts: impl Iterator<Item = Castability>) -> Castability {
    let mut acc = Castability::Checked;
    for cast in casts {
        match cast {
            Castability::Never => return Castability::Never,
            Castability::Unknown => acc = Castability::Unknown,
            Castability::Unchecked if acc == Castability::Checked => acc = Castability::Unchecked,
            Castability::Unchecked | Castability::Checked => {}
        }
    }
    acc
}

/// The erasure of a reference type (JLS 4.6), as `not_soft_subtype` relaxes
/// a type variable's bound.
fn erasure<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> Type<'db> {
    erasure_depth(db, view, ty, 0)
}

fn erasure_depth<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
    depth: u8,
) -> Type<'db> {
    if depth >= MAX_TYPE_DEPTH {
        return ty;
    }
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => vlie_type_hierarchy::supertypes::erased_class_type(
            db,
            view,
            *base,
            Nullability::NotNull,
        ),
        TypeKind::Array(elem) => Type::new(
            db,
            TypeKind::Array(erasure_depth(db, view, *elem, depth + 1)),
            Nullability::NotNull,
        ),
        _ => ty,
    }
}

pub(super) fn unchecked_unless_never(c: Castability) -> Castability {
    match c {
        Castability::Never => Castability::Never,
        Castability::Unknown => Castability::Unknown,
        Castability::Checked | Castability::Unchecked => Castability::Unchecked,
    }
}

pub(super) fn is_type_variable<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    matches!(
        ty.kind(db),
        TypeKind::TypeParam { .. } | TypeKind::Captured { .. }
    )
}

/// Whether a class type's arguments, and its enclosing types', are all
/// unbounded or absent (javac's `isUnbounded`): each contains the unbounded
/// wildcard of its parameter, so a `? extends B` whose parameter's declared
/// bound is within `B` counts, as `NodeList<? extends Node>` of a
/// `NodeList<N extends Node>` does.
pub(super) fn unbounded<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> bool {
    unbounded_depth(db, view, ty, 0)
}

fn unbounded_depth<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
    depth: u8,
) -> bool {
    if depth >= MAX_TYPE_DEPTH {
        return false;
    }
    let TypeKind::Applied { base, args, outer } = ty.kind(db) else {
        return true;
    };
    outer.is_none_or(|o| unbounded_depth(db, view, o, depth + 1))
        && args.iter().enumerate().all(|(index, arg)| {
            arg.is_unbounded_wildcard(db)
                || matches!(arg, TypeArg::Covariant(bound)
                    if declared_bound_within(db, view, *base, index, *bound))
        })
}

/// Whether the declared bound of `class`'s `index`-th type parameter is a
/// subtype of `bound`, so `? extends bound` contains every argument the
/// parameter admits.
fn declared_bound_within<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    index: usize,
    bound: Type<'db>,
) -> bool {
    let Ok(index) = u16::try_from(index) else {
        return false;
    };
    let Some(declared) =
        vlie_type_hierarchy::declared_bounds::declared_bounds_as_written(db, view, class, index)
    else {
        return false;
    };
    declared
        .iter()
        .flat_map(|d| match d.kind(db) {
            TypeKind::Intersection(parts) => parts.to_vec(),
            _ => vec![*d],
        })
        .any(|d| judgeable(db, d) && subtype(db, view, d, bound))
}

/// Subtyping alone (JLS 4.10), with every type variable in either type one
/// unknown type of its own, as it is where the cast is written: `List<T>` is
/// no `List<U>`. A Java type has no nullness (JLS 4.1), and a supertype or a
/// bound read along the way carries the nullness of its declaration, so both
/// sides are stripped of it first: `PrivateBuilder` read from a supertype's
/// arguments is a subtype of the raw `Builder` whatever its declaration says.
pub(super) fn subtype<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    sub: Type<'db>,
    sup: Type<'db>,
) -> bool {
    let (sub, sup) = (strip(db, sub), strip(db, sup));
    if same(db, sub, sup) {
        return true;
    }
    let mut rigid = rustc_hash::FxHashSet::default();
    type_variable_owners(db, sub, &mut rigid);
    type_variable_owners(db, sup, &mut rigid);
    SubtypeChecker::with_distinct_rigid(db, view, rigid)
        .strict()
        .is_subtype(sub, sup)
}

/// The owners of the type variables `ty` names.
fn type_variable_owners<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    out: &mut rustc_hash::FxHashSet<TypeId<'db>>,
) {
    type_variable_owners_depth(db, ty, out, 0);
}

fn type_variable_owners_depth<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    out: &mut rustc_hash::FxHashSet<TypeId<'db>>,
    depth: u8,
) {
    if depth >= MAX_TYPE_DEPTH {
        return;
    }
    match ty.kind(db) {
        TypeKind::TypeParam { owner, .. } => {
            out.insert(*owner);
        }
        TypeKind::Applied { args, outer, .. } => {
            for arg in args.iter() {
                if let TypeArg::Invariant(t) | TypeArg::Covariant(t) | TypeArg::Contravariant(t) =
                    arg
                {
                    type_variable_owners_depth(db, *t, out, depth + 1);
                }
            }
            if let Some(outer) = outer {
                type_variable_owners_depth(db, *outer, out, depth + 1);
            }
        }
        TypeKind::Array(elem) => type_variable_owners_depth(db, *elem, out, depth + 1),
        captured @ TypeKind::Captured { .. } => {
            for bound in captured.capture_bounds() {
                type_variable_owners_depth(db, bound, out, depth + 1);
            }
        }
        TypeKind::Intersection(parts) => {
            for part in parts.iter() {
                type_variable_owners_depth(db, *part, out, depth + 1);
            }
        }
        _ => {}
    }
}

/// Whether two types are one, compared by the qualified names of their
/// classes and without nullness, which no Java type has, so one class
/// reached through two classpath entries stays one type.
pub fn same<'db>(db: &'db dyn Db, a: Type<'db>, b: Type<'db>) -> bool {
    same_depth(db, a, b, 0)
}

fn same_depth<'db>(db: &'db dyn Db, a: Type<'db>, b: Type<'db>, depth: u8) -> bool {
    if a == b {
        return true;
    }
    if depth >= MAX_TYPE_DEPTH {
        return false;
    }
    let same_arg = |x: &TypeArg<'db>, y: &TypeArg<'db>| match (x, y) {
        (TypeArg::Invariant(x), TypeArg::Invariant(y))
        | (TypeArg::Covariant(x), TypeArg::Covariant(y))
        | (TypeArg::Contravariant(x), TypeArg::Contravariant(y)) => {
            same_depth(db, *x, *y, depth + 1)
        }
        (TypeArg::Star, TypeArg::Star) => true,
        _ => false,
    };
    match (a.kind(db), b.kind(db)) {
        (
            TypeKind::Applied {
                base: ab,
                args: aa,
                outer: ao,
            },
            TypeKind::Applied {
                base: bb,
                args: ba,
                outer: bo,
            },
        ) => {
            (ab == bb || ab.fqn_ref(db) == bb.fqn_ref(db))
                && aa.len() == ba.len()
                && aa.iter().zip(ba.iter()).all(|(x, y)| same_arg(x, y))
                && match (ao, bo) {
                    (Some(x), Some(y)) => same_depth(db, *x, *y, depth + 1),
                    (None, None) => true,
                    _ => false,
                }
        }
        (TypeKind::Array(x), TypeKind::Array(y)) => same_depth(db, *x, *y, depth + 1),
        (TypeKind::Primitive(x), TypeKind::Primitive(y)) => x == y,
        (
            TypeKind::TypeParam {
                owner: ao,
                index: ai,
            },
            TypeKind::TypeParam {
                owner: bo,
                index: bi,
            },
        ) => ao == bo && ai == bi,
        (TypeKind::Captured { .. }, TypeKind::Captured { .. }) => {
            strip_depth(db, a, depth + 1) == strip_depth(db, b, depth + 1)
        }
        (TypeKind::Intersection(a), TypeKind::Intersection(b)) => {
            a.len() == b.len()
                && a.iter()
                    .zip(b.iter())
                    .all(|(x, y)| same_depth(db, *x, *y, depth + 1))
        }
        _ => false,
    }
}

/// `ty` with every nullness made `NotNull`.
pub(super) fn strip<'db>(db: &'db dyn Db, ty: Type<'db>) -> Type<'db> {
    strip_depth(db, ty, 0)
}

fn strip_depth<'db>(db: &'db dyn Db, ty: Type<'db>, depth: u8) -> Type<'db> {
    if depth >= MAX_TYPE_DEPTH {
        return ty;
    }
    let strip_arg = |a: &TypeArg<'db>| match a {
        TypeArg::Invariant(t) => TypeArg::Invariant(strip_depth(db, *t, depth + 1)),
        TypeArg::Covariant(t) => TypeArg::Covariant(strip_depth(db, *t, depth + 1)),
        TypeArg::Contravariant(t) => TypeArg::Contravariant(strip_depth(db, *t, depth + 1)),
        TypeArg::Star => TypeArg::Star,
    };
    let kind = match ty.kind(db) {
        TypeKind::Applied { base, args, outer } => TypeKind::Applied {
            base: *base,
            args: args.iter().map(strip_arg).collect(),
            outer: outer.map(|o| strip_depth(db, o, depth + 1)),
        },
        TypeKind::Array(elem) => TypeKind::Array(strip_depth(db, *elem, depth + 1)),
        captured @ TypeKind::Captured { .. } => {
            captured.map_capture_bounds(|bound| strip_depth(db, bound, depth + 1))
        }
        TypeKind::Intersection(parts) => TypeKind::Intersection(
            parts
                .iter()
                .map(|part| strip_depth(db, *part, depth + 1))
                .collect(),
        ),
        other => other.clone(),
    };
    Type::new(db, kind, Nullability::NotNull)
}

/// Whether the relation can judge `ty`: a class, array, type variable,
/// captured type, intersection, the null type or a primitive array element,
/// with no `Error`, inference variable or function type in it.
pub(super) fn judgeable<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    judgeable_depth(db, ty, 0)
}

fn judgeable_depth<'db>(db: &'db dyn Db, ty: Type<'db>, depth: u8) -> bool {
    if depth >= MAX_TYPE_DEPTH {
        return false;
    }
    let arg_ok = |a: &TypeArg<'db>| match a {
        TypeArg::Invariant(t) | TypeArg::Covariant(t) | TypeArg::Contravariant(t) => {
            judgeable_depth(db, *t, depth + 1)
        }
        TypeArg::Star => true,
    };
    match ty.kind(db) {
        TypeKind::Applied { base, args, outer } => {
            !matches!(base.origin_ref(db), vlie_salsa::DeclOrigin::Error)
                && args.iter().all(arg_ok)
                && outer.is_none_or(|o| judgeable_depth(db, o, depth + 1))
        }
        TypeKind::Array(elem) => {
            matches!(elem.kind(db), TypeKind::Primitive(_)) || judgeable_depth(db, *elem, depth + 1)
        }
        TypeKind::TypeParam { .. } | TypeKind::Never => true,
        captured @ TypeKind::Captured { .. } => captured
            .capture_bounds()
            .all(|bound| judgeable_depth(db, bound, depth + 1)),
        TypeKind::Intersection(parts) => {
            !parts.is_empty()
                && parts
                    .iter()
                    .all(|part| judgeable_depth(db, *part, depth + 1))
        }
        _ => false,
    }
}
