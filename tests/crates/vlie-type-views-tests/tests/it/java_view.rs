// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_type_views::java_view`.

use vlie_salsa::{Db, DeclOrigin, FqName, TestDb, TypeId};
use vlie_type_model::{
    InferVarFlavour, InferVarId, IntegerConstant, Nullability, PrimitiveType, Type, TypeArg,
    TypeKind,
};
use vlie_type_views::java_view::{kotlin_node_for_java, kotlin_type_for_java};

use crate::{applied, synthetic_id};

fn java_stdlib_db() -> TestDb {
    let mut db = TestDb::new();
    db.add_java(
        "package java.lang;\n\
         public class Object {}\n\
         public class String {}\n\
         public class Boolean {}\n\
         public class Byte {}\n\
         public class Short {}\n\
         public class Integer {}\n\
         public class Long {}\n\
         public class Float {}\n\
         public class Double {}\n\
         public class Character {}\n\
         public class Void {}",
    );
    db.add_java(
        "package java.util;\n\
         public interface List<E> {}\n\
         public interface Map<K, V> { public interface Entry<K, V> {} }",
    );
    db.add_kotlin(
        "package kotlin\n\
         object Unit\n\
         class Int\n\
         class String",
    );
    db.add_kotlin(
        "package kotlin.coroutines\n\
         interface Continuation<in T>",
    );
    db.add_kotlin(
        "package kotlin.jvm.functions\n\
         interface Function0<out R>\n\
         interface Function1<in P1, out R>\n\
         interface Function2<in P1, in P2, out R>\n\
         interface Function3<in P1, in P2, in P3, out R>\n\
         interface FunctionN<out R>",
    );
    db.seal_workspace();
    db
}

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
        other => panic!("expected Applied type, got {other:?}"),
    }
}

#[test]
fn kotlin_primitives_map_to_jvm_primitives_at_top_and_wrappers_when_nullable_or_reference() {
    let db = java_stdlib_db();
    let db = db.db();

    let cases = [
        ("Boolean", PrimitiveType::Boolean, "java.lang.Boolean"),
        ("Byte", PrimitiveType::Byte, "java.lang.Byte"),
        ("Short", PrimitiveType::Short, "java.lang.Short"),
        ("Int", PrimitiveType::Int, "java.lang.Integer"),
        ("Long", PrimitiveType::Long, "java.lang.Long"),
        ("Float", PrimitiveType::Float, "java.lang.Float"),
        ("Double", PrimitiveType::Double, "java.lang.Double"),
        ("Char", PrimitiveType::Char, "java.lang.Character"),
    ];

    for (kt_name, prim, wrapper) in cases {
        let id = synthetic_id(db, "kotlin", &[kt_name]);
        let non_null = applied(db, id, vec![], Nullability::NotNull);
        let unknown = applied(db, id, vec![], Nullability::Unknown);
        let nullable = applied(db, id, vec![], Nullability::Nullable);

        assert_eq!(
            kotlin_type_for_java(db, non_null),
            Type::new_primitive(db, prim),
            "top non-null {kt_name}"
        );
        assert_eq!(
            kotlin_type_for_java(db, unknown),
            Type::new_primitive(db, prim),
            "top unknown {kt_name}"
        );

        let boxed_null = kotlin_type_for_java(db, nullable);
        assert_eq!(fqn_str(db, boxed_null), wrapper, "top nullable {kt_name}");
        assert_eq!(boxed_null.nullability(db), Nullability::Nullable);

        let boxed_ref = kotlin_node_for_java(db, non_null, true);
        assert_eq!(fqn_str(db, boxed_ref), wrapper, "reference {kt_name}");
        assert_eq!(boxed_ref.nullability(db), Nullability::NotNull);

        // JVM primitive itself stays primitive at Top and boxes at Reference.
        let jvm_prim = Type::new_primitive(db, prim);
        assert_eq!(kotlin_type_for_java(db, jvm_prim), jvm_prim);
        assert_eq!(kotlin_node_for_java(db, jvm_prim, false), jvm_prim);
        assert_eq!(
            fqn_str(db, kotlin_node_for_java(db, jvm_prim, true)),
            wrapper
        );
    }
}

#[test]
fn kotlin_unit_and_nothing_follow_jvm_position_and_nullability_rules() {
    let db = java_stdlib_db();
    let db = db.db();

    let unit_id = synthetic_id(db, "kotlin", &["Unit"]);
    let unit_nn = applied(db, unit_id, vec![], Nullability::NotNull);
    let unit_null = applied(db, unit_id, vec![], Nullability::Nullable);

    assert_eq!(kotlin_type_for_java(db, unit_nn), Type::new_unit(db));
    assert_eq!(kotlin_node_for_java(db, unit_nn, false), Type::new_unit(db));
    // Nullable or reference Unit stays `kotlin.Unit`.
    assert_eq!(kotlin_type_for_java(db, unit_null), unit_null);
    assert_eq!(kotlin_node_for_java(db, unit_nn, true), unit_nn);

    // `TypeKind::Unit` at Top stays void; at Reference becomes `kotlin.Unit`.
    let void_ty = Type::new_unit(db);
    assert_eq!(kotlin_type_for_java(db, void_ty), void_ty);
    let ref_unit = kotlin_node_for_java(db, void_ty, true);
    assert_eq!(fqn_str(db, ref_unit), "kotlin.Unit");
    assert_eq!(ref_unit.nullability(db), Nullability::NotNull);

    // `kotlin.Nothing` and `TypeKind::Never` both map to `java.lang.Void`.
    let nothing_id = synthetic_id(db, "kotlin", &["Nothing"]);
    for ty in [
        applied(db, nothing_id, vec![], Nullability::NotNull),
        applied(db, nothing_id, vec![], Nullability::Nullable),
        Type::new_never(db, Nullability::NotNull),
        Type::null_type(db),
    ] {
        let converted = kotlin_type_for_java(db, ty);
        assert_eq!(fqn_str(db, converted), "java.lang.Void");
        assert_eq!(converted.nullability(db), ty.nullability(db));
    }
}

#[test]
fn primitive_arrays_and_generic_kotlin_arrays_convert_to_jvm_arrays() {
    let db = java_stdlib_db();
    let db = db.db();

    for (name, prim) in [
        ("BooleanArray", PrimitiveType::Boolean),
        ("ByteArray", PrimitiveType::Byte),
        ("ShortArray", PrimitiveType::Short),
        ("IntArray", PrimitiveType::Int),
        ("LongArray", PrimitiveType::Long),
        ("FloatArray", PrimitiveType::Float),
        ("DoubleArray", PrimitiveType::Double),
        ("CharArray", PrimitiveType::Char),
    ] {
        let kt_arr = applied(
            db,
            synthetic_id(db, "kotlin", &[name]),
            vec![],
            Nullability::Nullable,
        );
        let jvm = kotlin_type_for_java(db, kt_arr);
        assert_eq!(jvm.nullability(db), Nullability::Nullable);
        assert_eq!(
            jvm.kind(db),
            &TypeKind::Array(Type::new_primitive(db, prim))
        );

        // Already a JVM primitive array -> returned unchanged.
        assert_eq!(kotlin_type_for_java(db, jvm), jvm);
    }

    // `kotlin.Array<Int>` and `kotlin.Array<out Int>` -> `java.lang.Integer[]`.
    let array_id = synthetic_id(db, "kotlin", &["Array"]);
    let kt_int = applied(
        db,
        synthetic_id(db, "kotlin", &["Int"]),
        vec![],
        Nullability::NotNull,
    );
    for arg in [TypeArg::Invariant(kt_int), TypeArg::Covariant(kt_int)] {
        let ty = applied(db, array_id, vec![arg], Nullability::NotNull);
        let jvm = kotlin_type_for_java(db, ty);
        let TypeKind::Array(elem) = jvm.kind(db) else {
            panic!("expected JVM array, got {:?}", jvm.kind(db));
        };
        assert_eq!(fqn_str(db, *elem), "java.lang.Integer");
    }

    // `kotlin.Array` with 0 or 2 args falls through unchanged.
    let zero_args = applied(db, array_id, vec![], Nullability::NotNull);
    assert_eq!(kotlin_type_for_java(db, zero_args), zero_args);

    // JVM reference array whose element doesn't change returns unchanged; one whose element changes rebuilds.
    let user_ty = applied(
        db,
        synthetic_id(db, "app", &["Node"]),
        vec![],
        Nullability::NotNull,
    );
    let user_arr = Type::new(db, TypeKind::Array(user_ty), Nullability::NotNull);
    assert_eq!(kotlin_type_for_java(db, user_arr), user_arr);

    let kt_str_arr = Type::new(
        db,
        TypeKind::Array(applied(
            db,
            synthetic_id(db, "kotlin", &["String"]),
            vec![],
            Nullability::NotNull,
        )),
        Nullability::Nullable,
    );
    let jvm_str_arr = kotlin_type_for_java(db, kt_str_arr);
    let TypeKind::Array(elem) = jvm_str_arr.kind(db) else {
        panic!("expected array");
    };
    assert_eq!(fqn_str(db, *elem), "java.lang.String");
    assert_eq!(jvm_str_arr.nullability(db), Nullability::Nullable);
}

#[test]
fn mapped_classes_nested_map_entry_outer_and_type_args_convert() {
    let db = java_stdlib_db();
    let db = db.db();

    let kt_list = synthetic_id(db, "kotlin.collections", &["List"]);
    let kt_entry = synthetic_id(db, "kotlin.collections", &["Map", "Entry"]);
    let kt_str = applied(
        db,
        synthetic_id(db, "kotlin", &["String"]),
        vec![],
        Nullability::NotNull,
    );
    let kt_int = applied(
        db,
        synthetic_id(db, "kotlin", &["Int"]),
        vec![],
        Nullability::NotNull,
    );

    let list_ty = applied(
        db,
        kt_list,
        vec![TypeArg::Covariant(kt_int)],
        Nullability::NotNull,
    );
    let jvm_list = kotlin_type_for_java(db, list_ty);
    assert_eq!(fqn_str(db, jvm_list), "java.util.List");
    let TypeKind::Applied { args, .. } = jvm_list.kind(db) else {
        panic!("expected Applied");
    };
    let [TypeArg::Covariant(arg)] = args.as_ref() else {
        panic!("expected covariant arg");
    };
    assert_eq!(fqn_str(db, *arg), "java.lang.Integer");

    // Nested `kotlin.collections.Map.Entry` resolves `java.util.Map.Entry`.
    let entry_ty = applied(
        db,
        kt_entry,
        vec![TypeArg::Contravariant(kt_str), TypeArg::Star],
        Nullability::NotNull,
    );
    let jvm_entry = kotlin_type_for_java(db, entry_ty);
    assert_eq!(fqn_str(db, jvm_entry), "java.util.Map.Entry");

    // Applied with enclosing `outer` converts the outer type too.
    let outer = applied(
        db,
        kt_list,
        vec![TypeArg::Invariant(kt_str)],
        Nullability::NotNull,
    );
    let inner_id = synthetic_id(db, "app", &["Holder", "Inner"]);
    let nested = Type::new(
        db,
        TypeKind::Applied {
            base: inner_id,
            args: Box::default(),
            outer: Some(outer),
        },
        Nullability::NotNull,
    );
    let jvm_nested = kotlin_type_for_java(db, nested);
    let TypeKind::Applied {
        outer: Some(jvm_outer),
        ..
    } = jvm_nested.kind(db)
    else {
        panic!("expected outer");
    };
    assert_eq!(fqn_str(db, *jvm_outer), "java.util.List");

    // Unmapped non-kotlin class with no changing args stays identical.
    let plain = applied(
        db,
        synthetic_id(db, "app", &["Plain"]),
        vec![],
        Nullability::NotNull,
    );
    assert_eq!(kotlin_type_for_java(db, plain), plain);
    let plain_with_arg = applied(
        db,
        synthetic_id(db, "app", &["Box"]),
        vec![TypeArg::Invariant(plain)],
        Nullability::NotNull,
    );
    assert_eq!(kotlin_type_for_java(db, plain_with_arg), plain_with_arg);
}

#[test]
fn function_types_convert_to_jvm_function_n_and_suspend_continuation() {
    let db = java_stdlib_db();
    let db = db.db();

    let kt_int = applied(
        db,
        synthetic_id(db, "kotlin", &["Int"]),
        vec![],
        Nullability::NotNull,
    );
    let kt_str = applied(
        db,
        synthetic_id(db, "kotlin", &["String"]),
        vec![],
        Nullability::NotNull,
    );

    // Non-suspend with receiver + 1 param -> Function2<Integer, String, String>.
    let fn_ty = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(kt_int),
            params: Box::new([kt_str]),
            ret: kt_str,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let jvm_fn = kotlin_type_for_java(db, fn_ty);
    assert_eq!(fqn_str(db, jvm_fn), "kotlin.jvm.functions.Function2");
    let TypeKind::Applied { args, .. } = jvm_fn.kind(db) else {
        panic!("expected Applied");
    };
    assert_eq!(args.len(), 3);
    assert_eq!(fqn_str(db, args[0].inner().unwrap()), "java.lang.Integer");
    assert_eq!(fqn_str(db, args[1].inner().unwrap()), "java.lang.String");
    assert_eq!(fqn_str(db, args[2].inner().unwrap()), "java.lang.String");

    // Suspend 1-param -> Function2<Integer, Continuation<? super String>, Object!>.
    let suspend_fn = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([kt_int]),
            ret: kt_str,
            suspend: true,
        },
        Nullability::Nullable,
    );
    let jvm_suspend = kotlin_type_for_java(db, suspend_fn);
    assert_eq!(fqn_str(db, jvm_suspend), "kotlin.jvm.functions.Function2");
    assert_eq!(jvm_suspend.nullability(db), Nullability::Nullable);
    let TypeKind::Applied { args, .. } = jvm_suspend.kind(db) else {
        panic!("expected Applied");
    };
    assert_eq!(args.len(), 3);
    assert_eq!(fqn_str(db, args[0].inner().unwrap()), "java.lang.Integer");
    let cont = args[1].inner().unwrap();
    assert_eq!(fqn_str(db, cont), "kotlin.coroutines.Continuation");
    let TypeKind::Applied {
        args: cont_args, ..
    } = cont.kind(db)
    else {
        panic!("expected Continuation args");
    };
    let [TypeArg::Contravariant(cont_ret)] = cont_args.as_ref() else {
        panic!("expected contravariant Continuation arg");
    };
    assert_eq!(fqn_str(db, *cont_ret), "java.lang.String");
    assert_eq!(fqn_str(db, args[2].inner().unwrap()), "java.lang.Object");

    // Arity >= 23 non-suspend -> FunctionN<R>, suspend -> FunctionN<Object!>.
    let many_params: Box<[Type<'_>]> = vec![kt_int; 23].into_boxed_slice();
    let big_fn = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: many_params.clone(),
            ret: kt_str,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let jvm_big = kotlin_type_for_java(db, big_fn);
    assert_eq!(fqn_str(db, jvm_big), "kotlin.jvm.functions.FunctionN");
    let TypeKind::Applied { args, .. } = jvm_big.kind(db) else {
        panic!("expected Applied");
    };
    assert_eq!(args.len(), 1);
    assert_eq!(fqn_str(db, args[0].inner().unwrap()), "java.lang.String");

    let big_suspend = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: many_params,
            ret: kt_str,
            suspend: true,
        },
        Nullability::NotNull,
    );
    let jvm_big_s = kotlin_type_for_java(db, big_suspend);
    assert_eq!(fqn_str(db, jvm_big_s), "kotlin.jvm.functions.FunctionN");
    let TypeKind::Applied { args, .. } = jvm_big_s.kind(db) else {
        panic!("expected Applied");
    };
    assert_eq!(fqn_str(db, args[0].inner().unwrap()), "java.lang.Object");

    // Without Continuation/Function classes on classpath, function type stays unchanged.
    let empty_db = TestDb::new();
    let empty_db = empty_db.db();
    let fallback_fn = Type::new(
        empty_db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: Type::new_unit(empty_db),
            suspend: true,
        },
        Nullability::NotNull,
    );
    assert_eq!(kotlin_type_for_java(empty_db, fallback_fn), fallback_fn);
}

#[test]
fn intersection_flexible_and_leaf_kinds_preserve_identity_or_convert_parts() {
    let db = java_stdlib_db();
    let db = db.db();

    let plain_a = applied(
        db,
        synthetic_id(db, "app", &["A"]),
        vec![],
        Nullability::NotNull,
    );
    let plain_b = applied(
        db,
        synthetic_id(db, "app", &["B"]),
        vec![],
        Nullability::NotNull,
    );
    let unchanged_inter = Type::new(
        db,
        TypeKind::Intersection(Box::new([plain_a, plain_b])),
        Nullability::NotNull,
    );
    assert_eq!(kotlin_type_for_java(db, unchanged_inter), unchanged_inter);

    let kt_str = applied(
        db,
        synthetic_id(db, "kotlin", &["String"]),
        vec![],
        Nullability::NotNull,
    );
    let changing_inter = Type::new(
        db,
        TypeKind::Intersection(Box::new([plain_a, kt_str])),
        Nullability::Nullable,
    );
    let converted_inter = kotlin_type_for_java(db, changing_inter);
    assert_eq!(converted_inter.nullability(db), Nullability::Nullable);
    let TypeKind::Intersection(parts) = converted_inter.kind(db) else {
        panic!("expected intersection");
    };
    assert_eq!(parts[0], plain_a);
    assert_eq!(fqn_str(db, parts[1]), "java.lang.String");

    // Nested flexible unwraps all flexible layers and keeps outer nullability.
    let inner_flex = Type::new(
        db,
        TypeKind::Flexible {
            lower: kt_str,
            upper: kt_str.or_null(db),
        },
        Nullability::Unknown,
    );
    let outer_flex = Type::new(
        db,
        TypeKind::Flexible {
            lower: inner_flex,
            upper: kt_str.or_null(db),
        },
        Nullability::Nullable,
    );
    let unwrapped = kotlin_type_for_java(db, outer_flex);
    assert_eq!(fqn_str(db, unwrapped), "java.lang.String");
    assert_eq!(unwrapped.nullability(db), Nullability::Nullable);

    // Leaf kinds pass through untouched.
    let leaves = [
        Type::new_error(db),
        Type::new(
            db,
            TypeKind::IntegerLiteral(IntegerConstant {
                value: Some(1),
                unsigned: false,
            }),
            Nullability::NotNull,
        ),
        Type::new(
            db,
            TypeKind::InferVar {
                id: InferVarId::new(0),
                flavour: InferVarFlavour::Invocation,
            },
            Nullability::NotNull,
        ),
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: synthetic_id(db, "app", &["A"]),
                index: 0,
            },
            Nullability::NotNull,
        ),
    ];
    for leaf in leaves {
        assert_eq!(kotlin_type_for_java(db, leaf), leaf);
    }
}

#[test]
fn flexible_java_reference_array_maps_to_jvm_array() {
    let db = TestDb::new();
    let db = db.db();
    let array_id = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("kotlin", &["Array"]),
    );
    let string_id = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("kotlin", &["String"]),
    );
    let elem = Type::new(
        db,
        TypeKind::Applied {
            base: string_id,
            args: Box::default(),
            outer: None,
        },
        Nullability::Unknown,
    );
    let lower = Type::new(
        db,
        TypeKind::Applied {
            base: array_id,
            args: Box::new([TypeArg::Invariant(elem)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let upper = Type::new(
        db,
        TypeKind::Applied {
            base: array_id,
            args: Box::new([TypeArg::Covariant(elem)]),
            outer: None,
        },
        Nullability::Nullable,
    );
    let flexible = Type::new(
        db,
        TypeKind::Flexible { lower, upper },
        Nullability::Unknown,
    );
    let jvm = kotlin_type_for_java(db, flexible);
    assert_eq!(jvm.nullability(db), Nullability::Unknown);
    assert!(matches!(jvm.kind(db), TypeKind::Array(_)));
}

#[test]
fn kotlin_star_and_contravariant_arrays_map_to_object_array() {
    let db = TestDb::new();
    let db = db.db();
    let array_id = synthetic_id(db, "kotlin", &["Array"]);
    let string_ty = applied(
        db,
        synthetic_id(db, "kotlin", &["String"]),
        vec![],
        Nullability::NotNull,
    );
    for arg in [TypeArg::Star, TypeArg::Contravariant(string_ty)] {
        let kt_array = applied(db, array_id, vec![arg], Nullability::NotNull);
        let jvm = kotlin_type_for_java(db, kt_array);
        let TypeKind::Array(elem) = jvm.kind(db) else {
            panic!("expected JVM array, got {:?}", jvm.kind(db));
        };
        assert_eq!(fqn_str(db, *elem), "java.lang.Object");
        assert_eq!(elem.nullability(db), Nullability::Nullable);
    }
}

#[test]
fn deep_nested_conversion_is_stack_safe() {
    let db = TestDb::new();
    let db = db.db();
    let array_id = synthetic_id(db, "kotlin", &["Array"]);
    let mut ty = applied(
        db,
        synthetic_id(db, "kotlin", &["Int"]),
        vec![],
        Nullability::NotNull,
    );
    const DEPTH: usize = 5_000;
    for _ in 0..DEPTH {
        ty = applied(
            db,
            array_id,
            vec![TypeArg::Invariant(ty)],
            Nullability::NotNull,
        );
    }
    let mut jvm = kotlin_type_for_java(db, ty);
    let mut dims = 0usize;
    while let TypeKind::Array(inner) = jvm.kind(db) {
        dims += 1;
        jvm = *inner;
    }
    assert_eq!(dims, DEPTH);
}
