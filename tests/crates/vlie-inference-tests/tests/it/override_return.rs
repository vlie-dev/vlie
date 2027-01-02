// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::ClassViewKey;
use vlie_salsa::{Db, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};
use vlie_type_relations::override_return::{owner_reach, unchecked_conversion};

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
    let inner_id = vlie_declaration_index::declared_nested_type_id_in(db, view, outer_id, "Inner")
        .expect("Outer.Inner");
    let sub_inner_id =
        vlie_declaration_index::resolve_type_id(db, "", "SubInner").expect("SubInner");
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
