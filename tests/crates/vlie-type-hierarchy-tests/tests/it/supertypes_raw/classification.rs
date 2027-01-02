// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for is_generic_class, is_raw_class_type, erased_enclosing, erased_class_type, and object_type.

use super::*;

#[test]
fn is_generic_class_covers_java_source_nesting_and_body_classes() {
    let (mut db, sf) = TestDb::single_java(
        "class Plain {}\n\
         class Box<T> {}\n\
         class Outer<T> {\n\
             class Inner {\n\
                 class DeepInner {}\n\
             }\n\
             static class StaticNested {\n\
                 class InnerOfStatic {}\n\
             }\n\
             static class GenericStatic<U> {}\n\
         }\n\
         class PlainOuter {\n\
             class PlainInner {}\n\
         }\n\
         class Host {\n\
             void m() {\n\
                 class LocalPlain {}\n\
                 class LocalGeneric<T> {}\n\
                 new Plain() {};\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));

    let plain = resolve_type_id(db, "", "Plain").unwrap();
    let box_tid = resolve_type_id(db, "", "Box").unwrap();
    let outer = resolve_type_id(db, "", "Outer").unwrap();
    let inner = declared_nested_type_id(db, outer, "Inner").unwrap();
    let deep_inner = declared_nested_type_id(db, inner, "DeepInner").unwrap();
    let static_nested = declared_nested_type_id(db, outer, "StaticNested").unwrap();
    let inner_of_static = declared_nested_type_id(db, static_nested, "InnerOfStatic").unwrap();
    let generic_static = declared_nested_type_id(db, outer, "GenericStatic").unwrap();
    let plain_outer = resolve_type_id(db, "", "PlainOuter").unwrap();
    let plain_inner = declared_nested_type_id(db, plain_outer, "PlainInner").unwrap();

    assert!(!is_generic_class(db, view, plain));
    assert!(is_generic_class(db, view, box_tid));
    assert!(is_generic_class(db, view, outer));
    assert!(is_generic_class(db, view, inner));
    assert!(is_generic_class(db, view, deep_inner));
    assert!(!is_generic_class(db, view, static_nested));
    assert!(!is_generic_class(db, view, inner_of_static));
    assert!(is_generic_class(db, view, generic_static));
    assert!(!is_generic_class(db, view, plain_outer));
    assert!(!is_generic_class(db, view, plain_inner));

    let (func, bwsm) = file_functions(db, sf)
        .iter()
        .copied()
        .find_map(|f| {
            let bwsm = function_body(db, f);
            (!bwsm.body.local_classes.is_empty()).then_some((f, bwsm))
        })
        .expect("Host.m");
    let local_plain_idx = bwsm
        .body
        .local_classes
        .iter()
        .position(|c| c.name.as_str() == "LocalPlain")
        .unwrap() as u32;
    let local_generic_idx = bwsm
        .body
        .local_classes
        .iter()
        .position(|c| c.name.as_str() == "LocalGeneric")
        .unwrap() as u32;
    let local_plain = local_class_type_id(db, &bwsm.body, func, local_plain_idx).unwrap();
    let local_generic = local_class_type_id(db, &bwsm.body, func, local_generic_idx).unwrap();
    let anon = anonymous_class_type_id(db, func, 0);

    assert!(!is_generic_class(db, view, local_plain));
    assert!(is_generic_class(db, view, local_generic));
    assert!(!is_generic_class(db, view, anon));
}

#[test]
fn is_generic_class_covers_kotlin_inner_vs_nested_and_bytecode() {
    let mut db = TestDb::new();
    install_memory_classpath(
        db.db_mut(),
        &[
            ("lib/Plain", class_bytes("lib/Plain", "java/lang/Object")),
            (
                "lib/Gen",
                class_bytes_with_signature(
                    "lib/Gen",
                    "java/lang/Object",
                    "<T:Ljava/lang/Object;>Ljava/lang/Object;",
                ),
            ),
        ],
    );
    let (ksf, kfile) = db.add_kotlin(
        "class Outer<T> {\n\
             class Nested\n\
             inner class Inner\n\
         }\n",
    );
    let _ = ksf;
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, kfile);

    let outer = resolve_type_id_in_view(db, view, "", "Outer").unwrap();
    let nested = declared_nested_type_id(db, outer, "Nested").unwrap();
    let inner = declared_nested_type_id(db, outer, "Inner").unwrap();

    assert!(is_generic_class(db, view, outer));
    assert!(!is_generic_class(db, view, nested));
    assert!(is_generic_class(db, view, inner));

    let lib_plain = classpath_type_id(db, "lib", "Plain").unwrap();
    let lib_gen = classpath_type_id(db, "lib", "Gen").unwrap();
    assert!(!is_generic_class(db, view, lib_plain));
    assert!(is_generic_class(db, view, lib_gen));
}

// ============================================================================
// is_raw_class_type
// ============================================================================

#[test]
fn is_raw_class_type_covers_all_variants_and_nested_outers() {
    let (mut db, sf) = TestDb::single_java(
        "class Item {}\n\
         class Plain {}\n\
         class Box<T> {}\n\
         class Grand<A> {\n\
             class Mid {\n\
                 class Leaf {}\n\
                 class GenLeaf<B> {}\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));

    let item = bare(db, resolve_type_id(db, "", "Item").unwrap());
    let plain = resolve_type_id(db, "", "Plain").unwrap();
    let box_tid = resolve_type_id(db, "", "Box").unwrap();
    let grand = resolve_type_id(db, "", "Grand").unwrap();
    let mid = declared_nested_type_id(db, grand, "Mid").unwrap();
    let leaf = declared_nested_type_id(db, mid, "Leaf").unwrap();
    let gen_leaf = declared_nested_type_id(db, mid, "GenLeaf").unwrap();

    // Non-applied types are never raw.
    for ty in [
        Type::new_primitive(db, PrimitiveType::Int),
        Type::new_unit(db),
        Type::new_error(db),
        Type::new(db, TypeKind::Never, Nullability::NotNull),
        Type::new(db, TypeKind::Array(item), Nullability::NotNull),
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: box_tid,
                index: 0,
            },
            Nullability::NotNull,
        ),
        Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([item]),
                ret: item,
                suspend: false,
            },
            Nullability::NotNull,
        ),
        Type::new(
            db,
            TypeKind::Intersection(Box::new([bare(db, box_tid)])),
            Nullability::NotNull,
        ),
    ] {
        assert!(!is_raw_class_type(db, view, ty), "non-applied {ty:?}");
    }

    // Non-generic applied is not raw.
    assert!(!is_raw_class_type(db, view, bare(db, plain)));

    // Generic with args is not raw; generic without args is raw.
    let box_of_item = applied(
        db,
        box_tid,
        vec![TypeArg::Invariant(item)],
        None,
        Nullability::NotNull,
    );
    assert!(!is_raw_class_type(db, view, box_of_item));
    assert!(is_raw_class_type(db, view, bare(db, box_tid)));

    // Inner class with `outer: None` is NOT raw when it has no own type params.
    assert!(!is_raw_class_type(db, view, bare(db, mid)));
    assert!(!is_raw_class_type(db, view, bare(db, leaf)));
    // Generic inner class without its own args IS raw even if `outer` is None.
    assert!(is_raw_class_type(db, view, bare(db, gen_leaf)));

    // Inner of raw outer `Grand.Mid` is raw; inner of parameterized `Grand<Item>.Mid` is not.
    let raw_grand = bare(db, grand);
    let param_grand = applied(
        db,
        grand,
        vec![TypeArg::Invariant(item)],
        None,
        Nullability::NotNull,
    );
    let mid_of_raw = applied(db, mid, Vec::new(), Some(raw_grand), Nullability::NotNull);
    let mid_of_param = applied(db, mid, Vec::new(), Some(param_grand), Nullability::NotNull);
    assert!(is_raw_class_type(db, view, mid_of_raw));
    assert!(!is_raw_class_type(db, view, mid_of_param));

    // Doubly-nested: `Grand.Mid.Leaf` (raw grandparent) is raw; `Grand<Item>.Mid.Leaf` is not.
    let leaf_of_raw_grand = applied(db, leaf, Vec::new(), Some(mid_of_raw), Nullability::NotNull);
    let leaf_of_param_grand = applied(
        db,
        leaf,
        Vec::new(),
        Some(mid_of_param),
        Nullability::NotNull,
    );
    assert!(is_raw_class_type(db, view, leaf_of_raw_grand));
    assert!(!is_raw_class_type(db, view, leaf_of_param_grand));

    // Generic inner with parameterized outer: raw when own args empty, non-raw when own args given.
    let gen_leaf_no_args = applied(
        db,
        gen_leaf,
        Vec::new(),
        Some(mid_of_param),
        Nullability::NotNull,
    );
    let gen_leaf_with_args = applied(
        db,
        gen_leaf,
        vec![TypeArg::Invariant(item)],
        Some(mid_of_param),
        Nullability::NotNull,
    );
    assert!(is_raw_class_type(db, view, gen_leaf_no_args));
    assert!(!is_raw_class_type(db, view, gen_leaf_with_args));

    // Non-applied outer (`Error`) stops the walk and yields false.
    let mid_of_error = applied(
        db,
        mid,
        Vec::new(),
        Some(Type::new_error(db)),
        Nullability::NotNull,
    );
    assert!(!is_raw_class_type(db, view, mid_of_error));
}

#[test]
fn erased_enclosing_and_erased_class_type_cover_nesting_chains() {
    let (mut db, sf) = TestDb::single_java(
        "class Top {}\n\
         class PlainOuter {\n\
             class PlainInner {}\n\
             class GenMid<T> {\n\
                 class Deep {}\n\
             }\n\
         }\n\
         class GenOuter<A> {\n\
             static class StaticNested {}\n\
             class Inner {\n\
                 class DoublyNested {}\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));

    let top = resolve_type_id(db, "", "Top").unwrap();
    let plain_outer = resolve_type_id(db, "", "PlainOuter").unwrap();
    let plain_inner = declared_nested_type_id(db, plain_outer, "PlainInner").unwrap();
    let gen_mid = declared_nested_type_id(db, plain_outer, "GenMid").unwrap();
    let deep_in_gen_mid = declared_nested_type_id(db, gen_mid, "Deep").unwrap();

    let gen_outer = resolve_type_id(db, "", "GenOuter").unwrap();
    let static_nested = declared_nested_type_id(db, gen_outer, "StaticNested").unwrap();
    let inner = declared_nested_type_id(db, gen_outer, "Inner").unwrap();
    let doubly = declared_nested_type_id(db, inner, "DoublyNested").unwrap();

    assert_eq!(erased_enclosing(db, view, top), None);
    assert_eq!(erased_enclosing(db, view, static_nested), None);
    assert_eq!(erased_enclosing(db, view, plain_inner), None);
    assert_eq!(erased_enclosing(db, view, gen_mid), None);

    let erased_gen_outer = bare(db, gen_outer);
    assert_eq!(erased_enclosing(db, view, inner), Some(erased_gen_outer));

    // Doubly-nested inner inside generic outermost: chain of erased outers `GenOuter.Inner`.
    let erased_inner_with_outer = applied(
        db,
        inner,
        Vec::new(),
        Some(erased_gen_outer),
        Nullability::NotNull,
    );
    assert_eq!(
        erased_enclosing(db, view, doubly),
        Some(erased_inner_with_outer)
    );

    // Outermost is non-generic, middle is generic: chain stops at `GenMid` (outer: None).
    assert_eq!(
        erased_enclosing(db, view, deep_in_gen_mid),
        Some(bare(db, gen_mid))
    );

    // erased_class_type preserves nullability and attaches erased_enclosing.
    let erased_doubly_nullable = erased_class_type(db, view, doubly, Nullability::Nullable);
    assert_eq!(
        erased_doubly_nullable.nullability(db),
        Nullability::Nullable
    );
    assert_eq!(
        erased_doubly_nullable.kind(db),
        &TypeKind::Applied {
            base: doubly,
            args: Box::new([]),
            outer: Some(erased_inner_with_outer),
        }
    );
    let erased_top_unknown = erased_class_type(db, view, top, Nullability::Unknown);
    assert_eq!(erased_top_unknown.nullability(db), Nullability::Unknown);
    assert_eq!(
        erased_top_unknown.kind(db),
        &TypeKind::Applied {
            base: top,
            args: Box::new([]),
            outer: None,
        }
    );
}

#[test]
fn erased_enclosing_for_kotlin_inner_vs_plain_nested() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Outer<T> {\n\
             class Nested\n\
             inner class Inner\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let outer = resolve_type_id_in_view(db, view, "", "Outer").unwrap();
    let nested = declared_nested_type_id(db, outer, "Nested").unwrap();
    let inner = declared_nested_type_id(db, outer, "Inner").unwrap();

    assert_eq!(erased_enclosing(db, view, nested), None);
    assert_eq!(erased_enclosing(db, view, inner), Some(bare(db, outer)));
}

// ============================================================================
// object_type
// ============================================================================

#[test]
fn object_type_returns_java_lang_object_when_present_and_error_when_absent() {
    // Absent -> Error.
    let (mut empty_db, empty_sf) = TestDb::single_java("class Plain {}");
    empty_db.seal_workspace();
    let empty_view = ClassViewKey::of_file(empty_db.db(), empty_sf.file_id(empty_db.db()));
    assert_eq!(
        object_type(empty_db.db(), empty_view),
        Type::new_error(empty_db.db())
    );

    // Present -> Applied(java.lang.Object, [], None) NotNull.
    let (mut db, sf) = TestDb::single_java("package java.lang; public class Object {}");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let obj_tid = resolve_type_id_in_view(db, view, "java.lang", "Object").unwrap();
    assert_eq!(object_type(db, view), bare(db, obj_tid));
}

#[test]
fn is_generic_class_and_erased_enclosing_treat_nested_interfaces_enums_records_as_static() {
    let (mut db, sf) = TestDb::single_java(
        "class Outer<T> {\n\
             interface NestedIface {}\n\
             interface GenNestedIface<U> {}\n\
             enum NestedEnum { A }\n\
             record NestedRecord(int x) {}\n\
             @interface NestedAnno {}\n\
             class Level1 {\n\
                 class Level2<U> {\n\
                     class Level3 {}\n\
                 }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));

    let outer = resolve_type_id(db, "", "Outer").unwrap();
    let nested_iface = declared_nested_type_id(db, outer, "NestedIface").unwrap();
    let gen_nested_iface = declared_nested_type_id(db, outer, "GenNestedIface").unwrap();
    let nested_enum = declared_nested_type_id(db, outer, "NestedEnum").unwrap();
    let nested_record = declared_nested_type_id(db, outer, "NestedRecord").unwrap();
    let nested_anno = declared_nested_type_id(db, outer, "NestedAnno").unwrap();
    let level1 = declared_nested_type_id(db, outer, "Level1").unwrap();
    let level2 = declared_nested_type_id(db, level1, "Level2").unwrap();
    let level3 = declared_nested_type_id(db, level2, "Level3").unwrap();

    // Implicitly static nested declarations do NOT inherit Outer<T>'s genericity or enclosing type.
    for tid in [nested_iface, nested_enum, nested_record, nested_anno] {
        assert!(!is_generic_class(db, view, tid), "{tid:?}");
        assert_eq!(erased_enclosing(db, view, tid), None, "{tid:?}");
    }
    assert!(is_generic_class(db, view, gen_nested_iface));
    assert_eq!(erased_enclosing(db, view, gen_nested_iface), None);

    // 3-level inner nesting `Outer<T>.Level1.Level2<U>.Level3`.
    assert!(is_generic_class(db, view, level3));
    let erased_outer = bare(db, outer);
    let erased_l1 = applied(
        db,
        level1,
        Vec::new(),
        Some(erased_outer),
        Nullability::NotNull,
    );
    let erased_l2 = applied(
        db,
        level2,
        Vec::new(),
        Some(erased_l1),
        Nullability::NotNull,
    );
    assert_eq!(erased_enclosing(db, view, level3), Some(erased_l2));
}

#[test]
fn is_generic_class_and_erased_enclosing_for_bytecode_inner_vs_static_nested() {
    let mut db = TestDb::new();
    install_memory_classpath(
        db.db_mut(),
        &[
            (
                "lib/Outer",
                class_bytes_with_signature(
                    "lib/Outer",
                    "java/lang/Object",
                    "<T:Ljava/lang/Object;>Ljava/lang/Object;",
                ),
            ),
            (
                "lib/Outer$Inner",
                inner_class_bytes("lib/Outer$Inner", "lib/Outer", "Inner", 0x0001),
            ),
            (
                "lib/Outer$StaticNested",
                inner_class_bytes(
                    "lib/Outer$StaticNested",
                    "lib/Outer",
                    "StaticNested",
                    0x0009,
                ),
            ),
        ],
    );
    let (_, file) = db.add_java("class Use {}");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let outer = classpath_type_id(db, "lib", "Outer").unwrap();
    let inner = declared_nested_type_id(db, outer, "Inner").unwrap();
    let static_nested = declared_nested_type_id(db, outer, "StaticNested").unwrap();

    assert!(is_generic_class(db, view, outer));
    assert!(is_generic_class(db, view, inner));
    assert!(!is_generic_class(db, view, static_nested));

    assert_eq!(erased_enclosing(db, view, inner), Some(bare(db, outer)));
    assert_eq!(erased_enclosing(db, view, static_nested), None);
}

#[test]
fn is_raw_class_type_distinguishes_wildcard_args_multi_arity_and_nullability() {
    let (mut db, sf) = TestDb::single_java(
        "class Item {}\n\
         class Map<K, V> {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));

    let map = resolve_type_id(db, "", "Map").unwrap();

    // `Map<?, ?>` has args -> NOT raw; bare `Map` with any nullability IS raw.
    let map_wild = applied(
        db,
        map,
        vec![TypeArg::Star, TypeArg::Star],
        None,
        Nullability::Nullable,
    );
    assert!(!is_raw_class_type(db, view, map_wild));

    for nullability in [
        Nullability::NotNull,
        Nullability::Nullable,
        Nullability::Unknown,
    ] {
        let raw_map = applied(db, map, Vec::new(), None, nullability);
        assert!(is_raw_class_type(db, view, raw_map), "{nullability:?}");
    }
}

#[test]
fn object_type_reads_bytecode_java_lang_object_when_present_on_classpath() {
    let mut db = TestDb::new();
    install_memory_classpath(
        db.db_mut(),
        &[(
            "java/lang/Object",
            class_bytes("java/lang/Object", "java/lang/Object"),
        )],
    );
    let (_, file) = db.add_java("class Use {}");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);

    let obj_tid = classpath_type_id(db, "java.lang", "Object").unwrap();
    assert_eq!(object_type(db, view), bare(db, obj_tid));
}
