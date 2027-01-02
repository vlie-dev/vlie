// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edge-case and boundary unit tests for `vlie_type_views::kotlin_view`.

use std::collections::BTreeMap;

use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_salsa::{
    Compilation, CompilationId, DeclOrigin, FileCompilations, TargetPlatform, TestDb, WellKnownType,
};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};
use vlie_type_views::kotlin_view::{
    array_element, builtin, java_node_for_kotlin, java_type_for_kotlin, kotlin_class,
    mapped_java_member_class, primitive_of, top_class, type_graph_all, value_type,
    with_array_element,
};

use crate::{applied, synthetic_id};

#[test]
fn top_class_uses_declared_java_object_when_present_and_synthetic_when_absent() {
    let mut db = TestDb::new();
    let (_, obj_file) = db.add_java("package java.lang; public class Object {}");
    let (_, caller) = db.add_java("class Caller {}");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, caller);
    let top = top_class(db, view);
    let TypeKind::Applied { base, .. } = top.kind(db) else {
        panic!("expected Applied");
    };
    assert_eq!(base.origin(db), DeclOrigin::Source(obj_file));

    let (empty_db, empty_caller) = TestDb::single_java("class Solo {}");
    let empty_view = ClassViewKey::of_file(empty_db.db(), empty_caller.file_id(empty_db.db()));
    let fallback_top = top_class(empty_db.db(), empty_view);
    assert!(fallback_top.is_bare(empty_db.db(), WellKnownType::JavaLangObject));
    let TypeKind::Applied { base, .. } = fallback_top.kind(empty_db.db()) else {
        panic!("expected Applied");
    };
    assert_eq!(base.origin(empty_db.db()), DeclOrigin::Error);
}

#[test]
fn all_eight_primitives_and_primitive_arrays_map_cleanly_in_java_and_kotlin_views() {
    let (mut db, java_sf) = TestDb::single_java("class J {}");
    db.seal_workspace();
    let db = db.db();
    let java_view = ClassViewKey::of_file(db, java_sf.file_id(db));
    let kt_view = ClassViewKey::POOL;

    let expected_arrays = [
        (PrimitiveType::Boolean, "BooleanArray"),
        (PrimitiveType::Byte, "ByteArray"),
        (PrimitiveType::Short, "ShortArray"),
        (PrimitiveType::Int, "IntArray"),
        (PrimitiveType::Long, "LongArray"),
        (PrimitiveType::Float, "FloatArray"),
        (PrimitiveType::Double, "DoubleArray"),
        (PrimitiveType::Char, "CharArray"),
    ];
    for (prim, arr_name) in expected_arrays {
        assert_eq!(
            value_type(db, java_view, prim),
            Type::new_primitive(db, prim)
        );
        let kt_val = value_type(db, kt_view, prim);
        assert_eq!(primitive_of(db, kt_val), Some(prim));

        // Primitive with non-empty type args does not count as `primitive_of`.
        let TypeKind::Applied { base, .. } = kt_val.kind(db) else {
            panic!("expected Applied");
        };
        let parameterized = applied(
            db,
            *base,
            vec![TypeArg::Invariant(kt_val)],
            Nullability::NotNull,
        );
        assert_eq!(primitive_of(db, parameterized), None);

        // Primitive array in `java_type_for_kotlin` and `array_element`.
        for nullability in [
            Nullability::NotNull,
            Nullability::Nullable,
            Nullability::Unknown,
        ] {
            let j_arr = Type::new(
                db,
                TypeKind::Array(Type::new_primitive(db, prim)),
                nullability,
            );
            let k_arr = java_type_for_kotlin(db, kt_view, j_arr, |t| t).expect("primitive array");
            assert_eq!(k_arr.nullability(db), nullability);
            assert!(matches!(
                k_arr.kind(db),
                TypeKind::Applied { base, args, .. }
                    if base.fqn_ref(db).class_path[..] == [arr_name] && args.is_empty()
            ));
            assert_eq!(array_element(db, kt_view, k_arr), Some(kt_val));
        }
    }
}

#[test]
fn java_type_and_node_for_kotlin_handle_args_outers_and_collections() {
    let db = TestDb::new();
    let db = db.db();
    let view = ClassViewKey::POOL;

    let j_int = Type::new_primitive(db, PrimitiveType::Int);
    let k_int = builtin(db, view, "Int");

    // `java_type_for_kotlin` transforms all 4 `TypeArg` variants through `element`.
    let comparable = applied(
        db,
        synthetic_id(db, "java.lang", &["Comparable"]),
        vec![
            TypeArg::Invariant(j_int),
            TypeArg::Covariant(j_int),
            TypeArg::Contravariant(j_int),
            TypeArg::Star,
        ],
        Nullability::NotNull,
    );
    let mapped = java_type_for_kotlin(db, view, comparable, |t| if t == j_int { k_int } else { t })
        .expect("Comparable mapped");
    let TypeKind::Applied { base, args, .. } = mapped.kind(db) else {
        panic!("expected Applied");
    };
    assert_eq!(base.fqn_ref(db).class_path[..], ["Comparable"]);
    assert_eq!(
        args.as_ref(),
        [
            TypeArg::Invariant(k_int),
            TypeArg::Covariant(k_int),
            TypeArg::Contravariant(k_int),
            TypeArg::Star,
        ]
    );

    // `Applied` with `outer: Some(...)` or nested `java.lang.String.Inner` returns None from `java_type_for_kotlin`.
    let with_outer = Type::new(
        db,
        TypeKind::Applied {
            base: synthetic_id(db, "java.lang", &["String"]),
            args: Box::default(),
            outer: Some(k_int),
        },
        Nullability::NotNull,
    );
    assert_eq!(java_type_for_kotlin(db, view, with_outer, |t| t), None);
    let nested_java = applied(
        db,
        synthetic_id(db, "java.lang", &["String", "Inner"]),
        vec![],
        Nullability::NotNull,
    );
    assert_eq!(java_type_for_kotlin(db, view, nested_java, |t| t), None);

    // `java_node_for_kotlin` maps Java collections to Kotlin mutable interfaces and unmapped java.io.File to itself.
    let collections = [
        ("java.lang", &["Iterable"][..], "MutableIterable"),
        ("java.util", &["Collection"], "MutableCollection"),
        ("java.util", &["List"], "MutableList"),
        ("java.util", &["Set"], "MutableSet"),
        ("java.util", &["Map"], "MutableMap"),
        ("java.util", &["Iterator"], "MutableIterator"),
        ("java.util", &["ListIterator"], "MutableListIterator"),
    ];
    for (pkg, path, expected_kt) in collections {
        let j_col = applied(
            db,
            synthetic_id(db, pkg, path),
            vec![],
            Nullability::Nullable,
        );
        let mapped_col = java_node_for_kotlin(db, view, j_col);
        assert_eq!(mapped_col.nullability(db), Nullability::Nullable);
        assert!(matches!(
            mapped_col.kind(db),
            TypeKind::Applied { base, .. }
                if base.fqn_ref(db).class_path[..] == [expected_kt]
        ));
    }

    let j_file = applied(
        db,
        synthetic_id(db, "java.io", &["File"]),
        vec![],
        Nullability::NotNull,
    );
    assert_eq!(java_node_for_kotlin(db, view, j_file), j_file);
}

#[test]
fn array_element_and_with_array_element_edge_cases() {
    let db = TestDb::new();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let str_ty = builtin(db, view, "String");
    let int_ty = builtin(db, view, "Int");

    // `TypeKind::Array` direct unwrap and replacement.
    let jvm_arr = Type::new(db, TypeKind::Array(str_ty), Nullability::Nullable);
    assert_eq!(array_element(db, view, jvm_arr), Some(str_ty));
    let replaced_jvm = with_array_element(db, jvm_arr, int_ty);
    assert_eq!(replaced_jvm.kind(db), &TypeKind::Array(int_ty));
    assert_eq!(replaced_jvm.nullability(db), Nullability::Nullable);

    // Flexible chain within MAX_UNWRAP (32) unwraps; deeper chain (>32) stops at Flexible -> None.
    let mut flex_ok = jvm_arr;
    for _ in 0..5 {
        flex_ok = Type::new(
            db,
            TypeKind::Flexible {
                lower: flex_ok,
                upper: flex_ok,
            },
            Nullability::Unknown,
        );
    }
    assert_eq!(array_element(db, view, flex_ok), Some(str_ty));

    let mut flex_too_deep = jvm_arr;
    for _ in 0..40 {
        flex_too_deep = Type::new(
            db,
            TypeKind::Flexible {
                lower: flex_too_deep,
                upper: flex_too_deep,
            },
            Nullability::Unknown,
        );
    }
    assert_eq!(array_element(db, view, flex_too_deep), None);

    // Nested class under `kotlin` package and unknown `*Array` name return None.
    assert_eq!(
        array_element(
            db,
            view,
            applied(
                db,
                synthetic_id(db, "kotlin", &["Array", "Inner"]),
                vec![],
                Nullability::NotNull,
            )
        ),
        None
    );
    assert_eq!(
        array_element(
            db,
            view,
            applied(
                db,
                synthetic_id(db, "kotlin", &["FooArray"]),
                vec![],
                Nullability::NotNull,
            )
        ),
        None
    );
    assert_eq!(array_element(db, view, Type::new_error(db)), None);

    // `with_array_element` leaves 2-arg Applied untouched and preserves `outer` on 1-arg Applied.
    let two_arg = kotlin_class(
        db,
        view,
        "Array",
        Box::new([TypeArg::Invariant(str_ty), TypeArg::Invariant(int_ty)]),
    )
    .unwrap();
    assert_eq!(with_array_element(db, two_arg, int_ty), two_arg);

    let outer_id = synthetic_id(db, "app", &["Outer"]);
    let outer_ty = applied(db, outer_id, vec![], Nullability::NotNull);
    let inner_arr = Type::new(
        db,
        TypeKind::Applied {
            base: synthetic_id(db, "kotlin", &["Array"]),
            args: Box::new([TypeArg::Invariant(str_ty)]),
            outer: Some(outer_ty),
        },
        Nullability::NotNull,
    );
    let replaced_inner = with_array_element(db, inner_arr, int_ty);
    let TypeKind::Applied { outer, args, .. } = replaced_inner.kind(db) else {
        panic!("expected Applied");
    };
    assert_eq!(*outer, Some(outer_ty));
    assert_eq!(args.as_ref(), [TypeArg::Invariant(int_ty)]);
}

#[test]
fn mapped_java_member_class_supports_android_and_rejects_js_and_native() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    let (_, android_sf) = db.add_kotlin("fun a() = 1");
    let (_, js_sf) = db.add_kotlin("fun j() = 1");
    let (_, native_sf) = db.add_kotlin("fun n() = 1");
    db.seal_workspace();

    let cid = |name: &str| CompilationId {
        module: "m".into(),
        name: name.into(),
    };
    let compilations = FileCompilations::new(
        db.db(),
        BTreeMap::from([
            (android_sf, cid("android")),
            (js_sf, cid("js")),
            (native_sf, cid("native")),
        ]),
        BTreeMap::from([
            (
                cid("android"),
                Compilation {
                    target_platform: TargetPlatform::Android,
                    ..Compilation::default()
                },
            ),
            (
                cid("js"),
                Compilation {
                    target_platform: TargetPlatform::Js,
                    ..Compilation::default()
                },
            ),
            (
                cid("native"),
                Compilation {
                    target_platform: TargetPlatform::Native,
                    ..Compilation::default()
                },
            ),
        ]),
    );
    db.db_mut().set_file_compilations(compilations);
    let db = db.db();

    let kt_str = synthetic_id(db, "kotlin", &["String"]);
    let android_view = ClassViewKey::of_file(db, android_sf);
    let js_view = ClassViewKey::of_file(db, js_sf);
    let native_view = ClassViewKey::of_file(db, native_sf);

    assert_eq!(
        mapped_java_member_class(db, android_view, kt_str),
        resolve_type_id_in_view(db, android_view, "java.lang", "String")
    );
    assert_eq!(mapped_java_member_class(db, js_view, kt_str), None);
    assert_eq!(mapped_java_member_class(db, native_view, kt_str), None);
}

#[test]
fn type_graph_all_short_circuits_immediately_when_predicate_returns_false() {
    let db = TestDb::new();
    let db = db.db();
    let a = applied(
        db,
        synthetic_id(db, "p", &["A"]),
        vec![],
        Nullability::NotNull,
    );
    let b = applied(
        db,
        synthetic_id(db, "p", &["B"]),
        vec![],
        Nullability::NotNull,
    );
    let inter = Type::new(
        db,
        TypeKind::Intersection(Box::new([a, b])),
        Nullability::NotNull,
    );

    let mut visited = Vec::new();
    let result = type_graph_all(db, inter, |ty, _| {
        visited.push(ty);
        false
    });
    assert!(!result);
    assert_eq!(visited, vec![inter]);
}
