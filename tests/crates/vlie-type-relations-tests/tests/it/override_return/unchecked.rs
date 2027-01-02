// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `unchecked_conversion` and `reaches_through_raw_type`.

use vlie_declaration_index::{ClassViewKey, declared_nested_type_id_in, resolve_type_id};
use vlie_salsa::TestDb;
use vlie_type_model::{CaptureSite, Nullability, PrimitiveType, Type, TypeArg, TypeKind};
use vlie_type_relations::override_return::{
    owner_reach, reaches_through_raw_type, unchecked_conversion,
};

use super::{
    applied, arr, bare, class_id, intersection, java_workspace, nested_id, parameterized,
    single_capture, tp,
};

// ============================================================================
// Migrated tests from vlie-inference-tests/tests/it/override_return.rs
// ============================================================================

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
    let list = resolve_type_id(db, "", "MyList").expect("MyList");
    let sub_id = resolve_type_id(db, "", "Sub").expect("Sub");
    let item = applied(
        db,
        resolve_type_id(db, "", "Item").expect("Item"),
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
    let outer_id = resolve_type_id(db, "", "Outer").expect("Outer");
    let inner_id = declared_nested_type_id_in(db, view, outer_id, "Inner").expect("Outer.Inner");
    let sub_inner_id = resolve_type_id(db, "", "SubInner").expect("SubInner");
    let item = applied(
        db,
        resolve_type_id(db, "", "Item").expect("Item"),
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
    let list = resolve_type_id(db, "", "MyList").expect("MyList");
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
    let list = resolve_type_id(db, "", "MyList").expect("MyList");
    let item = applied(
        db,
        resolve_type_id(db, "", "Item").expect("Item"),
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

// ============================================================================
// unchecked_conversion
// ============================================================================

#[test]
fn unchecked_conversion_reifiable_targets_always_false() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         class MyList<T> {}\n\
         class Outer<T> { class Inner<U> {} }\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let object = bare(db, class_id(db, view, "java.lang", "Object"));
    let string = bare(db, class_id(db, view, "java.lang", "String"));
    let list_id = class_id(db, view, "p", "MyList");
    let outer_id = class_id(db, view, "p", "Outer");
    let inner_id = nested_id(db, view, outer_id, "Inner");

    let raw_list = bare(db, list_id);
    let list_star = parameterized(db, list_id, &[TypeArg::Star]);
    let list_ext_obj = parameterized(db, list_id, &[TypeArg::Covariant(object)]);
    let raw_outer = bare(db, outer_id);
    let wild_outer = parameterized(db, outer_id, &[TypeArg::Star]);
    let raw_inner = applied(db, inner_id, Box::new([]), Some(raw_outer));
    let wild_inner = applied(db, inner_id, Box::new([TypeArg::Star]), Some(wild_outer));

    let reifiable_targets = [
        string,
        object,
        raw_list,
        list_star,
        list_ext_obj,
        arr(db, object),
        arr(db, list_star),
        arr(db, arr(db, list_star)),
        wild_inner,
        Type::new_primitive(db, PrimitiveType::Int),
        Type::new_primitive(db, PrimitiveType::Boolean),
        Type::new_unit(db),
        Type::new_never(db, Nullability::NotNull),
        Type::new_error(db),
    ];

    for target in reifiable_targets {
        assert!(
            !unchecked_conversion(db, view, raw_list, target),
            "reifiable target {target:?} must never require unchecked conversion from raw_list"
        );
        assert!(
            !unchecked_conversion(db, view, raw_inner, target),
            "reifiable target {target:?} must never require unchecked conversion from raw_inner"
        );
    }
}

#[test]
fn unchecked_conversion_raw_vs_parameterized_applied_and_wildcards() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         class MyList<T> {}\n\
         class MyMap<K, V> {}\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let list_id = class_id(db, view, "p", "MyList");
    let map_id = class_id(db, view, "p", "MyMap");
    let object = bare(db, class_id(db, view, "java.lang", "Object"));
    let string = bare(db, class_id(db, view, "java.lang", "String"));
    let number = bare(db, class_id(db, view, "java.lang", "Number"));
    let integer = bare(db, class_id(db, view, "java.lang", "Integer"));

    let raw_list = bare(db, list_id);
    let list_string = parameterized(db, list_id, &[TypeArg::Invariant(string)]);
    let list_object = parameterized(db, list_id, &[TypeArg::Invariant(object)]);
    let list_cov_num = parameterized(db, list_id, &[TypeArg::Covariant(number)]);
    let list_contra_int = parameterized(db, list_id, &[TypeArg::Contravariant(integer)]);
    let raw_map = bare(db, map_id);
    let map_star_str = parameterized(db, map_id, &[TypeArg::Star, TypeArg::Invariant(string)]);
    let map_star_star = parameterized(db, map_id, &[TypeArg::Star, TypeArg::Star]);

    // Raw -> non-reifiable parameterized targets require unchecked conversion.
    assert!(unchecked_conversion(db, view, raw_list, list_string));
    assert!(unchecked_conversion(db, view, raw_list, list_object));
    assert!(unchecked_conversion(db, view, raw_list, list_cov_num));
    assert!(unchecked_conversion(db, view, raw_list, list_contra_int));
    assert!(unchecked_conversion(db, view, raw_map, map_star_str));
    // Fully unbounded wildcard map is reifiable -> false.
    assert!(!unchecked_conversion(db, view, raw_map, map_star_star));

    // Parameterized -> parameterized is never unchecked conversion.
    assert!(!unchecked_conversion(db, view, list_string, list_string));
    assert!(!unchecked_conversion(db, view, list_object, list_string));
    assert!(!unchecked_conversion(db, view, list_cov_num, list_cov_num));
    assert!(!unchecked_conversion(db, view, map_star_str, map_star_str));
}

#[test]
fn unchecked_conversion_subclass_chains_raw_vs_parameterized() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         interface MyCollection<E> {}\n\
         interface MyList<E> extends MyCollection<E> {}\n\
         class RawSub implements MyList {}\n\
         class GenRawSub<X> implements MyList {}\n\
         class ParamSub<X> implements MyList<X> {}\n\
         class LeafOfRaw extends RawSub {}\n\
         class LeafOfParam extends ParamSub<String> {}\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let coll_id = class_id(db, view, "p", "MyCollection");
    let list_id = class_id(db, view, "p", "MyList");
    let raw_sub = bare(db, class_id(db, view, "p", "RawSub"));
    let gen_raw_id = class_id(db, view, "p", "GenRawSub");
    let param_sub_id = class_id(db, view, "p", "ParamSub");
    let leaf_of_raw = bare(db, class_id(db, view, "p", "LeafOfRaw"));
    let leaf_of_param = bare(db, class_id(db, view, "p", "LeafOfParam"));
    let string = bare(db, class_id(db, view, "java.lang", "String"));

    let list_str = parameterized(db, list_id, &[TypeArg::Invariant(string)]);
    let coll_str = parameterized(db, coll_id, &[TypeArg::Invariant(string)]);
    let gen_raw_str = parameterized(db, gen_raw_id, &[TypeArg::Invariant(string)]);
    let param_sub_str = parameterized(db, param_sub_id, &[TypeArg::Invariant(string)]);
    let raw_param_sub = bare(db, param_sub_id);

    // Subclasses reaching MyList/MyCollection raw need unchecked conversion.
    assert!(unchecked_conversion(db, view, raw_sub, list_str));
    assert!(unchecked_conversion(db, view, raw_sub, coll_str));
    assert!(unchecked_conversion(db, view, gen_raw_str, list_str));
    assert!(unchecked_conversion(db, view, gen_raw_str, coll_str));
    assert!(unchecked_conversion(db, view, leaf_of_raw, list_str));
    assert!(unchecked_conversion(db, view, leaf_of_raw, coll_str));
    assert!(unchecked_conversion(db, view, raw_param_sub, list_str));
    assert!(unchecked_conversion(db, view, raw_param_sub, coll_str));

    // Parameterized subclasses reaching MyList/MyCollection with arguments do not.
    assert!(!unchecked_conversion(db, view, param_sub_str, list_str));
    assert!(!unchecked_conversion(db, view, param_sub_str, coll_str));
    assert!(!unchecked_conversion(db, view, leaf_of_param, list_str));
    assert!(!unchecked_conversion(db, view, leaf_of_param, coll_str));
}

#[test]
fn unchecked_conversion_arrays_and_nested_enclosing_types() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         class MyList<T> {}\n\
         class Outer<T> { class Inner<U> {} }\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let list_id = class_id(db, view, "p", "MyList");
    let outer_id = class_id(db, view, "p", "Outer");
    let inner_id = nested_id(db, view, outer_id, "Inner");
    let string = bare(db, class_id(db, view, "java.lang", "String"));
    let number = bare(db, class_id(db, view, "java.lang", "Number"));

    let raw_list = bare(db, list_id);
    let list_str = parameterized(db, list_id, &[TypeArg::Invariant(string)]);
    let list_cov = parameterized(db, list_id, &[TypeArg::Covariant(number)]);
    let list_star = parameterized(db, list_id, &[TypeArg::Star]);

    assert!(unchecked_conversion(
        db,
        view,
        arr(db, raw_list),
        arr(db, list_str)
    ));
    assert!(unchecked_conversion(
        db,
        view,
        arr(db, arr(db, raw_list)),
        arr(db, arr(db, list_str))
    ));
    assert!(unchecked_conversion(
        db,
        view,
        arr(db, raw_list),
        arr(db, list_cov)
    ));
    assert!(!unchecked_conversion(
        db,
        view,
        arr(db, raw_list),
        arr(db, list_star)
    ));
    assert!(!unchecked_conversion(
        db,
        view,
        arr(db, list_str),
        arr(db, list_str)
    ));

    let raw_outer = bare(db, outer_id);
    let param_outer = parameterized(db, outer_id, &[TypeArg::Invariant(string)]);
    let raw_inner = applied(db, inner_id, Box::new([]), Some(raw_outer));
    let param_inner = applied(
        db,
        inner_id,
        Box::new([TypeArg::Invariant(number)]),
        Some(param_outer),
    );
    let mixed_inner = applied(db, inner_id, Box::new([TypeArg::Star]), Some(param_outer));

    assert!(unchecked_conversion(db, view, raw_inner, param_inner));
    assert!(unchecked_conversion(db, view, raw_inner, mixed_inner));
    assert!(!unchecked_conversion(db, view, param_inner, param_inner));
}

// ============================================================================
// reaches_through_raw_type
// ============================================================================

#[test]
fn reaches_through_raw_type_non_applied_returns_false() {
    let (tdb, file) = java_workspace("package p; class MyList<T> {}\n");
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let list_id = class_id(db, view, "p", "MyList");
    let raw_list = bare(db, list_id);
    let string = bare(db, class_id(db, view, "java.lang", "String"));
    let cap = single_capture(db, list_id, 0, raw_list, None, CaptureSite::Expression(1));

    let non_applied = [
        Type::new_primitive(db, PrimitiveType::Int),
        Type::new_unit(db),
        Type::new_never(db, Nullability::NotNull),
        Type::new_error(db),
        arr(db, raw_list),
        tp(db, list_id, 0),
        intersection(db, &[raw_list, string]),
        cap,
        Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([]),
                ret: raw_list,
                suspend: false,
            },
            Nullability::NotNull,
        ),
    ];

    for ty in non_applied {
        assert!(
            !reaches_through_raw_type(db, view, ty, list_id),
            "non-applied {ty:?} must return false"
        );
    }
}

#[test]
fn reaches_through_raw_type_raw_self_supertype_and_unrelated() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         interface MyIterable<T> {}\n\
         interface MyCollection<E> extends MyIterable<E> {}\n\
         interface MyList<E> extends MyCollection<E> {}\n\
         interface MySet<E> extends MyCollection<E> {}\n\
         class Plain {}\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let iterable_id = class_id(db, view, "p", "MyIterable");
    let coll_id = class_id(db, view, "p", "MyCollection");
    let list_id = class_id(db, view, "p", "MyList");
    let set_id = class_id(db, view, "p", "MySet");
    let plain_id = class_id(db, view, "p", "Plain");
    let object_id = class_id(db, view, "java.lang", "Object");

    let raw_list = bare(db, list_id);

    // Raw MyList reaches itself and all of its supertypes raw.
    assert!(reaches_through_raw_type(db, view, raw_list, list_id));
    assert!(reaches_through_raw_type(db, view, raw_list, coll_id));
    assert!(reaches_through_raw_type(db, view, raw_list, iterable_id));
    assert!(reaches_through_raw_type(db, view, raw_list, object_id));

    // Raw MyList does NOT reach unrelated Set or Plain.
    assert!(!reaches_through_raw_type(db, view, raw_list, set_id));
    assert!(!reaches_through_raw_type(db, view, raw_list, plain_id));

    // Non-generic Plain never reaches anything raw.
    let plain = bare(db, plain_id);
    assert!(!reaches_through_raw_type(db, view, plain, plain_id));
    assert!(!reaches_through_raw_type(db, view, plain, object_id));
}

#[test]
fn reaches_through_raw_type_parameterized_subclass_of_raw_vs_parameterized_parent() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         interface MyCollection<E> {}\n\
         interface MyList<E> extends MyCollection<E> {}\n\
         interface MySet<E> {}\n\
         class SubRaw implements MyList {}\n\
         class GenSubRaw<X> implements MyList {}\n\
         class GenSubParam<X> implements MyList<X> {}\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let coll_id = class_id(db, view, "p", "MyCollection");
    let list_id = class_id(db, view, "p", "MyList");
    let set_id = class_id(db, view, "p", "MySet");
    let sub_raw_id = class_id(db, view, "p", "SubRaw");
    let gen_sub_raw_id = class_id(db, view, "p", "GenSubRaw");
    let gen_sub_param_id = class_id(db, view, "p", "GenSubParam");
    let string = bare(db, class_id(db, view, "java.lang", "String"));

    let sub_raw = bare(db, sub_raw_id);
    assert!(!reaches_through_raw_type(db, view, sub_raw, sub_raw_id));
    assert!(reaches_through_raw_type(db, view, sub_raw, list_id));
    assert!(reaches_through_raw_type(db, view, sub_raw, coll_id));
    assert!(!reaches_through_raw_type(db, view, sub_raw, set_id));

    let gen_sub_raw_str = parameterized(db, gen_sub_raw_id, &[TypeArg::Invariant(string)]);
    assert!(!reaches_through_raw_type(
        db,
        view,
        gen_sub_raw_str,
        gen_sub_raw_id
    ));
    assert!(reaches_through_raw_type(db, view, gen_sub_raw_str, list_id));
    assert!(reaches_through_raw_type(db, view, gen_sub_raw_str, coll_id));
    assert!(!reaches_through_raw_type(db, view, gen_sub_raw_str, set_id));

    let gen_sub_param_str = parameterized(db, gen_sub_param_id, &[TypeArg::Invariant(string)]);
    assert!(!reaches_through_raw_type(
        db,
        view,
        gen_sub_param_str,
        gen_sub_param_id
    ));
    assert!(!reaches_through_raw_type(
        db,
        view,
        gen_sub_param_str,
        list_id
    ));
    assert!(!reaches_through_raw_type(
        db,
        view,
        gen_sub_param_str,
        coll_id
    ));

    // When GenSubParam itself is used raw, it reaches itself, MyList, and MyCollection raw.
    let gen_sub_param_raw = bare(db, gen_sub_param_id);
    assert!(reaches_through_raw_type(
        db,
        view,
        gen_sub_param_raw,
        gen_sub_param_id
    ));
    assert!(reaches_through_raw_type(
        db,
        view,
        gen_sub_param_raw,
        list_id
    ));
    assert!(reaches_through_raw_type(
        db,
        view,
        gen_sub_param_raw,
        coll_id
    ));
    assert!(!reaches_through_raw_type(
        db,
        view,
        gen_sub_param_raw,
        set_id
    ));
}

#[test]
fn reaches_through_raw_type_inner_classes_and_non_generic_chains() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         class Plain {}\n\
         class PlainSub extends Plain {}\n\
         class Outer<T> { class Inner {} }\n\
         class SubInnerRaw extends Outer.Inner {}\n\
         class SubInnerParam extends Outer<String>.Inner {}\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);

    let plain_id = class_id(db, view, "p", "Plain");
    let plain_sub_id = class_id(db, view, "p", "PlainSub");
    let outer_id = class_id(db, view, "p", "Outer");
    let inner_id = nested_id(db, view, outer_id, "Inner");
    let sub_inner_raw_id = class_id(db, view, "p", "SubInnerRaw");
    let sub_inner_param_id = class_id(db, view, "p", "SubInnerParam");
    let string = bare(db, class_id(db, view, "java.lang", "String"));

    // Plain hierarchy never reaches raw.
    assert!(!reaches_through_raw_type(
        db,
        view,
        bare(db, plain_sub_id),
        plain_id
    ));

    // Direct raw inner vs parameterized inner.
    let raw_inner = applied(db, inner_id, Box::new([]), Some(bare(db, outer_id)));
    let param_inner = applied(
        db,
        inner_id,
        Box::new([]),
        Some(parameterized(db, outer_id, &[TypeArg::Invariant(string)])),
    );
    assert!(reaches_through_raw_type(db, view, raw_inner, inner_id));
    assert!(!reaches_through_raw_type(db, view, param_inner, inner_id));

    // Subclasses of raw vs parameterized inner.
    assert!(reaches_through_raw_type(
        db,
        view,
        bare(db, sub_inner_raw_id),
        inner_id
    ));
    assert!(!reaches_through_raw_type(
        db,
        view,
        bare(db, sub_inner_param_id),
        inner_id
    ));
}
