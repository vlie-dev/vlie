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
    let &matched_ty = supertypes
        .iter()
        .find(|t| matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == owner))?;
    if crate::supertypes::is_raw_class_type(db, view, matched_ty) {
        return Some(None);
    }
    let TypeKind::Applied { args, .. } = matched_ty.kind(db) else {
        return None;
    };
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

/// Unwrap outer `TypeKind::Alias` layers iteratively with cycle protection.
fn peel_aliases<'db>(db: &'db dyn Db, mut ty: Type<'db>) -> Type<'db> {
    let mut seen = rustc_hash::FxHashSet::default();
    while seen.insert(ty) {
        match ty.kind(db) {
            TypeKind::Alias { expansion, .. } => ty = *expansion,
            _ => break,
        }
    }
    ty
}

/// Whether `sub`, already a subtype of `sup` to the subtype check, reaches
/// `sup` only through an unchecked conversion (JLS 5.1.9): `sup` is
/// non-reifiable and `sub` is raw, or reaches `sup`'s class only through a
/// raw supertype.
pub(crate) fn unchecked_conversion<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    sub: Type<'db>,
    sup: Type<'db>,
) -> bool {
    let sub = peel_aliases(db, sub);
    let sup = peel_aliases(db, sup);
    // Strip outer arrays iteratively before checking reifiability so deeply
    // nested arrays cannot overflow the stack.
    let mut sup_elem = sup;
    loop {
        sup_elem = peel_aliases(db, sup_elem);
        match sup_elem.kind(db) {
            TypeKind::Array(elem) => sup_elem = *elem,
            _ => break,
        }
    }
    if sup_elem.is_reifiable(db) {
        return false;
    }
    crate::infer::java::raw_unchecked_conversion(db, view, sub, sup)
}

/// `class`'s own type parameters, as type variables.
fn type_params_of<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    class: TypeId<'db>,
) -> Vec<Type<'db>> {
    (0..vlie_hir::class_type_params(db, view, class).len())
        .filter_map(|index| {
            let index = u16::try_from(index).ok()?;
            Some(Type::new(
                db,
                TypeKind::TypeParam {
                    owner: class,
                    index,
                },
                Nullability::NotNull,
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use vlie_def::ClassViewKey;
    use vlie_salsa::TestDb;

    use super::*;

    fn applied<'db>(
        db: &'db dyn Db,
        base: TypeId<'db>,
        args: Box<[TypeArg<'db>]>,
        outer: Option<Type<'db>>,
    ) -> Type<'db> {
        Type::new(
            db,
            TypeKind::Applied { base, args, outer },
            Nullability::NotNull,
        )
    }

    #[test]
    fn unchecked_conversion_wildcard_subclass_extending_raw_supertype() {
        let (mut db, _) = TestDb::single_java(
            "class MyList<T> {}\n\
             class Sub<X> extends MyList {}\n\
             class Item {}\n",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::POOL;
        let list = vlie_def::resolve_type_id(db, "", "MyList").expect("MyList");
        let sub_id = vlie_def::resolve_type_id(db, "", "Sub").expect("Sub");
        let item = applied(
            db,
            vlie_def::resolve_type_id(db, "", "Item").expect("Item"),
            Box::new([]),
            None,
        );
        let sub_wild = applied(db, sub_id, Box::new([TypeArg::Star]), None);
        let list_item = applied(db, list, Box::new([TypeArg::Invariant(item)]), None);
        let list_wild = applied(db, list, Box::new([TypeArg::Star]), None);

        assert!(unchecked_conversion(db, view, sub_wild, list_item));
        assert!(!unchecked_conversion(db, view, sub_wild, list_wild));
    }

    #[test]
    fn unchecked_conversion_and_owner_reach_for_raw_enclosing_inner_class() {
        let (mut db, _) = TestDb::single_java(
            "class Outer<T> { class Inner {} }\n\
             class SubInner extends Outer.Inner {}\n\
             class Item {}\n",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::POOL;
        let outer_id = vlie_def::resolve_type_id(db, "", "Outer").expect("Outer");
        let inner_id =
            vlie_def::declared_nested_type_id_in(db, view, outer_id, "Inner").expect("Outer.Inner");
        let sub_inner_id = vlie_def::resolve_type_id(db, "", "SubInner").expect("SubInner");
        let item = applied(
            db,
            vlie_def::resolve_type_id(db, "", "Item").expect("Item"),
            Box::new([]),
            None,
        );

        let raw_outer = applied(db, outer_id, Box::new([]), None);
        let param_outer = applied(db, outer_id, Box::new([TypeArg::Invariant(item)]), None);
        let wild_outer = applied(db, outer_id, Box::new([TypeArg::Star]), None);

        let raw_inner = applied(db, inner_id, Box::new([]), Some(raw_outer));
        let param_inner = applied(db, inner_id, Box::new([]), Some(param_outer));
        let wild_inner = applied(db, inner_id, Box::new([]), Some(wild_outer));

        assert!(unchecked_conversion(db, view, raw_inner, param_inner));
        assert!(!unchecked_conversion(db, view, raw_inner, wild_inner));
        assert_eq!(owner_reach(db, view, sub_inner_id, inner_id), Some(None));
    }

    #[test]
    fn unchecked_conversion_reifiable_wildcard_target_is_false() {
        let (mut db, _) = TestDb::single_java("class MyList<T> {}\n");
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::POOL;
        let list = vlie_def::resolve_type_id(db, "", "MyList").expect("MyList");
        let raw_list = applied(db, list, Box::new([]), None);
        let wild_list = applied(db, list, Box::new([TypeArg::Star]), None);

        assert!(!unchecked_conversion(db, view, raw_list, wild_list));
    }

    #[test]
    fn unchecked_conversion_deeply_nested_arrays_does_not_overflow() {
        let (mut db, _) = TestDb::single_java("class MyList<T> {} class Item {}\n");
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::POOL;
        let list = vlie_def::resolve_type_id(db, "", "MyList").expect("MyList");
        let item = applied(
            db,
            vlie_def::resolve_type_id(db, "", "Item").expect("Item"),
            Box::new([]),
            None,
        );
        let mut raw_arr = applied(db, list, Box::new([]), None);
        let mut param_arr = applied(db, list, Box::new([TypeArg::Invariant(item)]), None);
        let mut wild_arr = applied(db, list, Box::new([TypeArg::Star]), None);
        for _ in 0..2_000 {
            raw_arr = Type::new(db, TypeKind::Array(raw_arr), Nullability::NotNull);
            param_arr = Type::new(db, TypeKind::Array(param_arr), Nullability::NotNull);
            wild_arr = Type::new(db, TypeKind::Array(wild_arr), Nullability::NotNull);
        }

        assert!(unchecked_conversion(db, view, raw_arr, param_arr));
        assert!(!unchecked_conversion(db, view, raw_arr, wild_arr));
    }
}
