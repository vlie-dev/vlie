// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Supertype arguments and return-type substitutability (JLS 8.4.8.3).

use vlie_salsa::{Db, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use vlie_type_hierarchy::type_resolve::type_args_as_types;

use crate::subtype_checker::SubtypeChecker;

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
pub fn owner_reach<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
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
    let supertypes = vlie_type_hierarchy::supertypes::parameterized_supertypes(db, view, this);
    let &matched_ty = supertypes
        .iter()
        .find(|t| matches!(t.kind(db), TypeKind::Applied { base, .. } if *base == owner))?;
    if vlie_type_hierarchy::supertypes::is_raw_class_type(db, view, matched_ty) {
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
pub fn owner_enclosing<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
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
    vlie_type_hierarchy::supertypes::parameterized_supertypes(db, view, this)
        .iter()
        .find_map(|t| match t.kind(db) {
            TypeKind::Applied { base, outer, .. } if *base == owner => *outer,
            _ => None,
        })
}

/// Whether `sub`, already a subtype of `sup` to the subtype check, reaches
/// `sup` only through an unchecked conversion (JLS 5.1.9): `sup` is
/// non-reifiable and `sub` is raw, or reaches `sup`'s class only through a
/// raw supertype.
pub fn unchecked_conversion<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    sub: Type<'db>,
    sup: Type<'db>,
) -> bool {
    if sup.is_reifiable(db) {
        return false;
    }
    crate::override_return::raw_unchecked_conversion(db, view, sub, sup)
}

/// `class`'s own type parameters, as type variables.
fn type_params_of<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    class: TypeId<'db>,
) -> Vec<Type<'db>> {
    (0..vlie_hir_queries::class_type_params(db, view, class).len())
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

/// Decide a ground constraint — neither side mentions an unfixed variable —
/// with the subtype checker. One that does not hold is a `false` bound.
///
/// Both sides are compared with their nullness removed at every depth: the
/// top level, each type argument, wildcard bound, array element and
/// intersection component (REQ-5850). javac's subtyping never reads a type-use
/// annotation, and Java has one nullness diagnostic, which this is not, so a
/// `Supplier<@Nullable String>` meeting a `Supplier<String>`, or a `String[]`
/// meeting one whose element is not-null, must not make a whole system
/// inconsistent over nothing. The null type keeps its own nullability, so it
/// still does not convert to a primitive.
/// Whether `from` converts to `to` by JLS §18.2.2 bullets 4–5 / §5.1.9
/// unchecked conversion: `to` is a parameterized type `G<T1..Tn>` or an array
/// `G<T1..Tn>[]k` (`k >= 1`), `from` has no supertype of the form `G<...>` (or
/// `G<...>[]k`), and the raw type `G` (or `G[]k`) is a supertype of `from`.
///
/// Uses an explicit worklist with visited tracking and Salsa cancellation
/// checks so deeply nested arrays or cyclic recovery types cannot overflow the
/// stack or spin.
pub fn raw_unchecked_conversion<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    from: Type<'db>,
    to: Type<'db>,
) -> bool {
    let mut visited: rustc_hash::FxHashSet<(Type<'db>, Type<'db>)> =
        rustc_hash::FxHashSet::default();
    let mut work: Vec<(Type<'db>, Type<'db>)> = vec![(from, to)];
    while let Some((cur_from, cur_to)) = work.pop() {
        db.unwind_if_revision_cancelled();
        if !visited.insert((cur_from, cur_to)) {
            continue;
        }
        match (cur_from.kind(db), cur_to.kind(db)) {
            (TypeKind::Array(fe), TypeKind::Array(te)) => {
                work.push((*fe, *te));
            }
            (TypeKind::Applied { .. }, TypeKind::Applied { base, .. })
                if is_parameterized(db, cur_to) =>
            {
                if reaches_through_raw_type(db, view, cur_from, *base) {
                    return true;
                }
            }
            (TypeKind::TypeParam { .. }, TypeKind::Applied { .. } | TypeKind::Array(_)) => {
                let mut seen_bounds: rustc_hash::FxHashSet<Type<'db>> =
                    rustc_hash::FxHashSet::default();
                let mut bound_work = vec![cur_from];
                let mut concrete_bounds = Vec::new();
                let mut has_param_super = false;
                while let Some(bound) = bound_work.pop() {
                    db.unwind_if_revision_cancelled();
                    if !seen_bounds.insert(bound) {
                        continue;
                    }
                    match bound.kind(db) {
                        TypeKind::TypeParam { owner, index } => {
                            if let Some(bounds) =
                                vlie_type_hierarchy::declared_bounds::declared_bounds_as_written(
                                    db, view, *owner, *index,
                                )
                            {
                                bound_work.extend(bounds);
                            }
                        }
                        TypeKind::Intersection(parts) => bound_work.extend(parts.iter().copied()),
                        TypeKind::Captured { upper, .. } => {
                            bound_work.push(bound.captured_upper(db).unwrap_or(*upper));
                        }
                        TypeKind::Applied { .. } | TypeKind::Array(_) => {
                            if has_parameterized_supertype_of(db, view, bound, cur_to) {
                                has_param_super = true;
                                break;
                            }
                            concrete_bounds.push(bound);
                        }
                        _ => {}
                    }
                }
                if !has_param_super {
                    for bound in concrete_bounds {
                        work.push((bound, cur_to));
                    }
                }
            }
            (TypeKind::Captured { upper, .. }, TypeKind::Applied { .. } | TypeKind::Array(_)) => {
                let upper = cur_from.captured_upper(db).unwrap_or(*upper);
                work.push((upper, cur_to));
            }
            (TypeKind::Intersection(parts), TypeKind::Applied { .. } | TypeKind::Array(_))
                if !parts
                    .iter()
                    .any(|&p| has_parameterized_supertype_of(db, view, p, cur_to)) =>
            {
                for &part in parts.iter() {
                    work.push((part, cur_to));
                }
            }
            _ => {}
        }
    }
    false
}

/// Whether `ty` is a parameterized class or interface type (including a member
/// of a parameterized enclosing class, JLS §4.5).
fn is_parameterized<'db>(db: &'db dyn Db, mut ty: Type<'db>) -> bool {
    let mut visited = rustc_hash::FxHashSet::default();
    while visited.insert(ty) {
        db.unwind_if_revision_cancelled();
        let TypeKind::Applied { args, outer, .. } = ty.kind(db) else {
            break;
        };
        if !args.is_empty() {
            return true;
        }
        let Some(enclosing) = outer else { break };
        ty = *enclosing;
    }
    false
}

/// Whether the concrete class or array type `from` has a parameterized
/// supertype matching `to`'s generic declaration (and array depth).
fn has_parameterized_supertype_of<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    mut from: Type<'db>,
    mut to: Type<'db>,
) -> bool {
    while let (TypeKind::Array(fe), TypeKind::Array(te)) = (from.kind(db), to.kind(db)) {
        db.unwind_if_revision_cancelled();
        from = *fe;
        to = *te;
    }
    match (from.kind(db), to.kind(db)) {
        (
            TypeKind::Applied {
                base: fb, args: fa, ..
            },
            TypeKind::Applied { base: tb, .. },
        ) if is_parameterized(db, to) => {
            if vlie_type_hierarchy::supertypes::is_raw_class_type(db, view, from) {
                return false;
            }
            if fb == tb {
                return is_parameterized(db, from);
            }
            matches!(
                vlie_type_hierarchy::supertypes::supertype_view(db, view, *fb, fa, *tb),
                Some(vlie_type_hierarchy::supertypes::SupertypeView::Args(_))
            )
        }
        _ => false,
    }
}

/// Whether the class type `ty` reaches `target` only through a raw type: `ty`
/// itself is raw, or one of the supertypes on its way to `target` is named raw
/// in an `extends` or `implements` clause (JLS §4.8).
pub fn reaches_through_raw_type<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
    target: vlie_salsa::TypeId<'db>,
) -> bool {
    let TypeKind::Applied { base, args, .. } = ty.kind(db) else {
        return false;
    };
    if vlie_type_hierarchy::supertypes::is_raw_class_type(db, view, ty) {
        let erased = |id: vlie_salsa::TypeId<'db>| {
            vlie_type_hierarchy::supertypes::erased_class_type(db, view, id, Nullability::NotNull)
        };
        return *base == target
            || SubtypeChecker::new(db, view).is_subtype(erased(*base), erased(target));
    }
    *base != target
        && vlie_type_hierarchy::supertypes::supertype_view(db, view, *base, args, target)
            == Some(vlie_type_hierarchy::supertypes::SupertypeView::Raw)
}

#[cfg(test)]
mod tests {
    use vlie_declaration_index::ClassViewKey;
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
        let list = vlie_declaration_index::resolve_type_id(db, "", "MyList").expect("MyList");
        let sub_id = vlie_declaration_index::resolve_type_id(db, "", "Sub").expect("Sub");
        let item = applied(
            db,
            vlie_declaration_index::resolve_type_id(db, "", "Item").expect("Item"),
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
        let outer_id = vlie_declaration_index::resolve_type_id(db, "", "Outer").expect("Outer");
        let inner_id =
            vlie_declaration_index::declared_nested_type_id_in(db, view, outer_id, "Inner").expect("Outer.Inner");
        let sub_inner_id = vlie_declaration_index::resolve_type_id(db, "", "SubInner").expect("SubInner");
        let item = applied(
            db,
            vlie_declaration_index::resolve_type_id(db, "", "Item").expect("Item"),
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
        let list = vlie_declaration_index::resolve_type_id(db, "", "MyList").expect("MyList");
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
        let list = vlie_declaration_index::resolve_type_id(db, "", "MyList").expect("MyList");
        let item = applied(
            db,
            vlie_declaration_index::resolve_type_id(db, "", "Item").expect("Item"),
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
