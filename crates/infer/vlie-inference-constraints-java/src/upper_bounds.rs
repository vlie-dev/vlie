// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What two bounds of one variable say of each other through the classes both
//! reach (javac's `CheckUpperBounds` and `getParameterizedSupers`).

use rustc_hash::FxHashSet;
use vlie_declaration_index::{ClassViewKey, type_decl_in};
use vlie_declaration_types::DeclKind;
use vlie_salsa::{Db, FqName};
use vlie_type_hierarchy::declared_bounds::declared_bounds_as_written;
use vlie_type_hierarchy::supertypes::parameterized_supertypes;
use vlie_type_model::{Type, TypeArg, TypeKind};
use vlie_type_relations::SubtypeChecker;

/// JLS 5.1.10: a glb holds at most one class type, the others being
/// interfaces, so two proper upper bounds that are classes, neither a
/// subclass of the other, can't both hold (javac's `CheckUpperBounds`,
/// `incompatible.upper.bounds`). A bound that isn't a class type, such as
/// a type variable or an array, decides nothing here.
pub(crate) fn compatible<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    existing_uppers: &[Type<'db>],
    added: Type<'db>,
) -> bool {
    let Some(added_class) = class_name(db, view, added) else {
        return true;
    };
    // A Java class type has no nullness at any depth (JLS 4.1,
    // REQ-5850): strip nested annotations before comparing.
    let added = added.with_nullability_stripped(db);
    let mut checker = SubtypeChecker::new(db, view);
    existing_uppers.iter().all(|a| {
        let Some(class) = class_name(db, view, *a) else {
            return true;
        };
        let a = a.with_nullability_stripped(db);
        // One class reached through two classpath entries is one class.
        class == added_class || checker.is_subtype(a, added) || checker.is_subtype(added, a)
    })
}

/// The name of the class `t` is a type of, when it is no interface.
fn class_name<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, t: Type<'db>) -> Option<FqName> {
    let TypeKind::Applied { base, .. } = t.kind(db) else {
        return None;
    };
    matches!(
        type_decl_in(db, view, *base).kind(db),
        DeclKind::Class | DeclKind::ValueClass | DeclKind::Enum | DeclKind::Record
    )
    .then(|| base.fqn(db))
}

/// JLS 18.3.1, as javac's `CheckUpperBounds` applies it: the generic
/// classes two upper bounds share are those of their least upper bound,
/// the minimal ones among the classes both reach, and each pair of type
/// arguments the two bounds give one of them, or a class that encloses it,
/// that are both types is an equality. `R <: List<String>` beside `R <:
/// Collection<V>` gives `String = V` through `Collection`.
pub(crate) fn implied_equalities<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    a: Type<'db>,
    b: Type<'db>,
) -> Vec<(Type<'db>, Type<'db>)> {
    let mut out = Vec::new();
    for (ga, gb) in common_supertypes(db, view, a, b) {
        for (x, y) in all_arguments(db, ga).zip(all_arguments(db, gb)) {
            if let (TypeArg::Invariant(x), TypeArg::Invariant(y)) = (x, y)
                && x != y
            {
                out.push((*x, *y));
            }
        }
    }
    out
}

/// The type arguments of `t`, then those of each type that encloses it
/// (javac's `allparams`).
fn all_arguments<'db>(db: &'db dyn Db, t: Type<'db>) -> impl Iterator<Item = &'db TypeArg<'db>> {
    enclosing_types(db, t).flat_map(move |t| match t.kind(db) {
        TypeKind::Applied { args, .. } => args.iter(),
        _ => [].iter(),
    })
}

/// `t`, then the type that encloses it, and so on outwards.
pub(crate) fn enclosing_types<'db>(
    db: &'db dyn Db,
    t: Type<'db>,
) -> impl Iterator<Item = Type<'db>> {
    std::iter::successors(Some(t), move |t| match t.kind(db) {
        TypeKind::Applied { outer, .. } => *outer,
        _ => None,
    })
}

/// The class and array types a value of `t` has: `t` itself, each part of an
/// intersection, and what bounds a type variable or a capture from above
/// (JLS 4.9). Nothing for an inference variable.
pub(crate) fn nominal_bounds<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    t: Type<'db>,
) -> Vec<Type<'db>> {
    let mut found = Vec::new();
    let mut seen = FxHashSet::default();
    let mut work = vec![t];
    while let Some(t) = work.pop() {
        salsa::Database::unwind_if_revision_cancelled(db);
        if !seen.insert(t) {
            continue;
        }
        match t.kind(db) {
            TypeKind::Applied { .. } | TypeKind::Array(_) => found.push(t),
            TypeKind::Intersection(parts) => work.extend(parts.iter().rev().copied()),
            TypeKind::Captured { .. } => work.extend(t.captured_upper(db)),
            TypeKind::TypeParam { owner, index } => {
                let bounds = declared_bounds_as_written(db, view, *owner, *index);
                work.extend(bounds.into_iter().flatten().rev());
            }
            _ => {}
        }
    }
    found
}

/// The parameterizations `a` and `b` give each class of their least upper
/// bound, the minimal classes both reach (javac's `getParameterizedSupers`),
/// as `(a's, b's)` pairs.
pub(crate) fn common_supertypes<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    a: Type<'db>,
    b: Type<'db>,
) -> Vec<(Type<'db>, Type<'db>)> {
    let class = |t: Type<'db>| match t.kind(db) {
        TypeKind::Applied { base, .. } => Some(base.fqn(db)),
        _ => None,
    };
    let reached = |t: Type<'db>| -> Vec<(FqName, Type<'db>)> {
        nominal_bounds(db, view, t)
            .into_iter()
            .flat_map(|t| {
                let above = parameterized_supertypes(db, view, t);
                std::iter::once(t).chain(above.to_vec())
            })
            .filter_map(|t| class(t).map(|name| (name, t)))
            .collect()
    };
    let of_b = reached(b);
    let mut common: Vec<(FqName, Type<'db>, Type<'db>)> = Vec::new();
    for (name, of_a) in reached(a) {
        if common.iter().all(|(known, ..)| *known != name)
            && let Some((_, of_b)) = of_b.iter().find(|(other, _)| *other == name)
        {
            common.push((name, of_a, *of_b));
        }
    }
    // A common class that another common class reaches is no class of the
    // least upper bound, which names only the minimal ones.
    let reached_by_another = |name: &FqName| {
        common.iter().any(|(other, of_a, _)| {
            other != name
                && parameterized_supertypes(db, view, *of_a)
                    .iter()
                    .any(|s| class(*s).as_ref() == Some(name))
        })
    };
    common
        .iter()
        .filter(|(name, ..)| !reached_by_another(name))
        .map(|(_, of_a, of_b)| (*of_a, *of_b))
        .collect()
}
