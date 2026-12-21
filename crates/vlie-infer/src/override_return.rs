// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Supertype arguments and return-type substitutability (JLS 8.4.8.3).

use vlie_salsa::{Db, TypeId};
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use crate::context::type_args_as_types;

/// How an override's return type relates to the return type of the
/// method it overrides (JLS 8.4.8.3).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ReturnSubstitution {
    /// The override's return type is a subtype of the overridden one.
    Substitutable,
    /// The override's return type is substitutable only through an unchecked
    /// conversion, which javac accepts with an `unchecked` warning.
    Unchecked,
    /// The override's return type is not substitutable, a compile error.
    Incompatible,
}

/// How `class` reaches `owner` through its supertype chain: `None` when it
/// doesn't, `Some(None)` when it reaches `owner` raw, and otherwise the type
/// arguments it gives `owner`'s type variables.
pub(crate) fn owner_reach<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    class: TypeId<'db>,
    owner: TypeId<'db>,
) -> Option<Option<Vec<Type<'db>>>> {
    if owner == class {
        return Some(Some(type_params_of(db, view, class)));
    }
    let this = Type::new(
        db,
        TypeKind::Applied {
            base: class,
            args: type_params_of(db, view, class)
                .into_iter()
                .map(TypeArg::Invariant)
                .collect(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let supertypes = crate::supertypes::parameterized_supertypes(db, view, this);
    let TypeKind::Applied { args, .. } = supertypes
        .iter()
        .find(|t| matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == owner))?
        .kind(db)
    else {
        return None;
    };
    if args.is_empty() && !vlie_hir::class_type_params(db, view, owner).is_empty() {
        return Some(None);
    }
    Some(Some(type_args_as_types(db, owner, args)))
}

/// The enclosing type `class` reaches `owner`'s enclosing classes through:
/// the outer of `owner` among `class`'s supertypes, `Standard<R, C, V>` when
/// `Tree<R, C, V> extends Standard<R, C, V>` has an inner class extending
/// `Standard`'s inner `Row`. `None` when `owner` is no inner class of a
/// generic class there, or isn't reached.
pub(crate) fn owner_enclosing<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    class: TypeId<'db>,
    owner: TypeId<'db>,
) -> Option<Type<'db>> {
    if owner == class {
        return None;
    }
    let this = Type::new(
        db,
        TypeKind::Applied {
            base: class,
            args: type_params_of(db, view, class)
                .into_iter()
                .map(TypeArg::Invariant)
                .collect(),
            outer: None,
        },
        Nullability::NotNull,
    );
    crate::supertypes::parameterized_supertypes(db, view, this)
        .iter()
        .find_map(|t| match t.kind(db) {
            TypeKind::Applied { base, outer, .. } if *base == owner => *outer,
            _ => None,
        })
}

/// Whether `sub`, already a subtype of `sup` to the subtype check, reaches
/// `sup` only through an unchecked conversion (JLS 5.1.9): `sup` is
/// parameterized with an argument other than `?`, and `sub` is raw, or its
/// class reaches `sup`'s class only through a raw supertype.
pub(crate) fn unchecked_conversion<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    sub: Type<'db>,
    sup: Type<'db>,
) -> bool {
    let wildcard = |a: &TypeArg<'db>| matches!(a, TypeArg::Star);
    match (sub.kind(db), sup.kind(db)) {
        (TypeKind::Array(sub), TypeKind::Array(sup)) => unchecked_conversion(db, view, *sub, *sup),
        (
            TypeKind::Applied { base, args, .. },
            TypeKind::Applied {
                base: target,
                args: target_args,
                ..
            },
        ) => {
            if target_args.iter().all(wildcard) {
                return false;
            }
            if args.is_empty() && !vlie_hir::class_type_params(db, view, *base).is_empty() {
                return true;
            }
            if base == target || args.iter().any(wildcard) {
                return false;
            }
            crate::supertypes::parameterized_supertypes(db, view, sub)
                .iter()
                .any(|t| {
                    matches!(t.kind(db), TypeKind::Applied { base, args, .. }
                        if base == target && args.iter().all(wildcard))
                })
        }
        _ => false,
    }
}

/// `class`'s own type parameters, as type variables.
fn type_params_of<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    class: TypeId<'db>,
) -> Vec<Type<'db>> {
    (0..vlie_hir::class_type_params(db, view, class).len())
        .map(|index| {
            Type::new(
                db,
                TypeKind::TypeParam {
                    owner: class,
                    index: index as u16,
                },
                Nullability::NotNull,
            )
        })
        .collect()
}
