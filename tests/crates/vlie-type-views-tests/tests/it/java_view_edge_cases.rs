// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edge-case and boundary unit tests for `vlie_type_views::java_view`.

use vlie_salsa::{Db, TestDb};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};
use vlie_type_views::java_view::{kotlin_node_for_java, kotlin_type_for_java};

use crate::{applied, synthetic_id};

fn fqn_str(db: &dyn Db, ty: Type<'_>) -> String {
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => {
            let fqn = base.fqn_ref(db);
            if fqn.package.is_empty() {
                fqn.class_path.join(".")
            } else {
                format!("{}.{}", fqn.package, fqn.class_path.join("."))
            }
        }
        other => panic!("expected Applied, got {other:?}"),
    }
}

#[test]
fn kotlin_node_for_java_is_shallow_and_preserves_unconverted_children() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {} public class Integer {}");
    db.add_java("package java.util; public interface List<E> {}");
    db.seal_workspace();
    let db = db.db();

    let kt_int = applied(
        db,
        synthetic_id(db, "kotlin", &["Int"]),
        vec![],
        Nullability::NotNull,
    );
    let kt_list = applied(
        db,
        synthetic_id(db, "kotlin.collections", &["List"]),
        vec![TypeArg::Invariant(kt_int)],
        Nullability::NotNull,
    );

    // Shallow conversion maps outer `kotlin.collections.List` -> `java.util.List`,
    // while leaving inner argument `kotlin.Int` unconverted.
    let shallow = kotlin_node_for_java(db, kt_list, false);
    assert_eq!(fqn_str(db, shallow), "java.util.List");
    let TypeKind::Applied { args, .. } = shallow.kind(db) else {
        panic!("expected Applied");
    };
    assert_eq!(args.as_ref(), [TypeArg::Invariant(kt_int)]);

    // Shallow conversion of `kotlin.Array<kotlin.Int>` turns the array into `TypeKind::Array`,
    // keeping element as `kotlin.Int` rather than recursively boxing to `java.lang.Integer`.
    let kt_arr = applied(
        db,
        synthetic_id(db, "kotlin", &["Array"]),
        vec![TypeArg::Invariant(kt_int)],
        Nullability::Nullable,
    );
    let shallow_arr = kotlin_node_for_java(db, kt_arr, false);
    assert_eq!(shallow_arr.kind(db), &TypeKind::Array(kt_int));
    assert_eq!(shallow_arr.nullability(db), Nullability::Nullable);

    // Shallow conversion with `reference = true` boxes `kotlin.Int` directly.
    let boxed = kotlin_node_for_java(db, kt_int, true);
    assert_eq!(fqn_str(db, boxed), "java.lang.Integer");
}

#[test]
fn missing_jdk_classes_fall_back_gracefully_without_panicking() {
    let db = TestDb::new();
    let db = db.db();

    // Nullable `kotlin.Int?` without `java.lang.Integer` on classpath falls back to original type.
    let kt_int_null = applied(
        db,
        synthetic_id(db, "kotlin", &["Int"]),
        vec![],
        Nullability::Nullable,
    );
    assert_eq!(kotlin_type_for_java(db, kt_int_null), kt_int_null);

    // `kotlin.Nothing` and `TypeKind::Never` without `java.lang.Void` fall back to themselves.
    let kt_nothing = applied(
        db,
        synthetic_id(db, "kotlin", &["Nothing"]),
        vec![],
        Nullability::NotNull,
    );
    assert_eq!(kotlin_type_for_java(db, kt_nothing), kt_nothing);
    let never = Type::new_never(db, Nullability::NotNull);
    assert_eq!(kotlin_type_for_java(db, never), never);

    // Reference `TypeKind::Primitive(Int)` without `java.lang.Integer` stays primitive.
    let int = Type::new_primitive(db, PrimitiveType::Int);
    assert_eq!(kotlin_node_for_java(db, int, true), int);

    // Reference `TypeKind::Unit` without `kotlin.Unit` stays `TypeKind::Unit`.
    let unit = Type::new_unit(db);
    assert_eq!(kotlin_node_for_java(db, unit, true), unit);

    // Mapped `kotlin.String` without `java.lang.String` keeps `kotlin.String`.
    let kt_str = applied(
        db,
        synthetic_id(db, "kotlin", &["String"]),
        vec![],
        Nullability::NotNull,
    );
    assert_eq!(kotlin_type_for_java(db, kt_str), kt_str);

    // Unmapped `kotlin.Result` keeps itself.
    let kt_result = applied(
        db,
        synthetic_id(db, "kotlin", &["Result"]),
        vec![TypeArg::Invariant(kt_str)],
        Nullability::NotNull,
    );
    assert_eq!(kotlin_type_for_java(db, kt_result), kt_result);

    // Default-package class with empty package hits `fqn.package.is_empty()` safely.
    let top_level = applied(
        db,
        synthetic_id(db, "", &["TopLevel"]),
        vec![],
        Nullability::NotNull,
    );
    assert_eq!(kotlin_type_for_java(db, top_level), top_level);
}

#[test]
fn function_arity_boundary_with_receiver_and_suspend() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {} public class Integer {}");
    db.add_kotlin("package kotlin.coroutines\ninterface Continuation<in T>");
    db.add_kotlin(
        "package kotlin.jvm.functions\n\
         interface Function3<P1, P2, P3, R>\n\
         interface Function22<P1, P2, P3, P4, P5, P6, P7, P8, P9, P10, P11, P12, P13, P14, P15, P16, P17, P18, P19, P20, P21, P22, R>\n\
         interface FunctionN<R>",
    );
    db.seal_workspace();
    let db = db.db();

    let kt_int = applied(
        db,
        synthetic_id(db, "kotlin", &["Int"]),
        vec![],
        Nullability::NotNull,
    );

    // receiver (1) + 1 param + suspend (1) = arity 3 -> Function3<Integer, Integer, Continuation<? super Integer>, Object!>.
    let arity3 = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(kt_int),
            params: Box::new([kt_int]),
            ret: kt_int,
            suspend: true,
        },
        Nullability::NotNull,
    );
    let jvm3 = kotlin_type_for_java(db, arity3);
    assert_eq!(fqn_str(db, jvm3), "kotlin.jvm.functions.Function3");
    let TypeKind::Applied { args, .. } = jvm3.kind(db) else {
        panic!("expected Applied");
    };
    assert_eq!(args.len(), 4);

    // receiver (1) + 20 params + suspend (1) = arity 22 -> Function22 (below 23 threshold).
    let arity22 = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(kt_int),
            params: vec![kt_int; 20].into_boxed_slice(),
            ret: kt_int,
            suspend: true,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        fqn_str(db, kotlin_type_for_java(db, arity22)),
        "kotlin.jvm.functions.Function22"
    );

    // receiver (1) + 21 params + suspend (1) = arity 23 -> FunctionN<Object!>.
    let arity23 = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(kt_int),
            params: vec![kt_int; 21].into_boxed_slice(),
            ret: kt_int,
            suspend: true,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        fqn_str(db, kotlin_type_for_java(db, arity23)),
        "kotlin.jvm.functions.FunctionN"
    );
}

#[test]
fn applied_change_tracking_and_diamond_dag_memoization() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    db.seal_workspace();
    let db = db.db();

    let pair_id = synthetic_id(db, "app", &["Pair"]);
    let kt_str = applied(
        db,
        synthetic_id(db, "kotlin", &["String"]),
        vec![],
        Nullability::NotNull,
    );
    let plain = applied(
        db,
        synthetic_id(db, "app", &["Plain"]),
        vec![],
        Nullability::NotNull,
    );

    // Applied with outer unchanged and args unchanged returns exact same Type.
    let unchanged = Type::new(
        db,
        TypeKind::Applied {
            base: pair_id,
            args: Box::new([TypeArg::Star]),
            outer: Some(plain),
        },
        Nullability::NotNull,
    );
    assert_eq!(kotlin_type_for_java(db, unchanged), unchanged);

    // Applied with outer unchanged and one arg changing rebuilds with converted arg.
    let arg_changed = Type::new(
        db,
        TypeKind::Applied {
            base: pair_id,
            args: Box::new([TypeArg::Star, TypeArg::Contravariant(kt_str)]),
            outer: Some(plain),
        },
        Nullability::NotNull,
    );
    let converted = kotlin_type_for_java(db, arg_changed);
    let TypeKind::Applied { args, outer, .. } = converted.kind(db) else {
        panic!("expected Applied");
    };
    assert_eq!(*outer, Some(plain));
    let TypeArg::Contravariant(inner) = args[1] else {
        panic!("expected Contravariant");
    };
    assert_eq!(fqn_str(db, inner), "java.lang.String");

    // 40-level diamond DAG finishes in linear time due to memoization.
    let mut node = kt_str;
    for _ in 0..40 {
        node = applied(
            db,
            pair_id,
            vec![TypeArg::Invariant(node), TypeArg::Invariant(node)],
            Nullability::NotNull,
        );
    }
    let converted_dag = kotlin_type_for_java(db, node);
    let mut cursor = converted_dag;
    for _ in 0..40 {
        let TypeKind::Applied { args, .. } = cursor.kind(db) else {
            panic!("expected Pair");
        };
        assert_eq!(args[0], args[1]);
        cursor = args[0].inner().unwrap();
    }
    assert_eq!(fqn_str(db, cursor), "java.lang.String");
}
