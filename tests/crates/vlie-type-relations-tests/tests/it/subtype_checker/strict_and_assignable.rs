// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn undeclared_jvm_interfaces_and_array_interface_subtyping() {
    let mut db = new_db();
    let (_, kt_jvm_file) = db.add_kotlin("class UserClass");
    let (_, kt_js_file) = db.add_kotlin("class JsClass");
    let (_, java_file) = db.add_java("class JavaClass {}");
    db.seal_workspace();

    let js_id = CompilationId {
        module: ":js".into(),
        name: "main".into(),
    };
    let jvm_id = CompilationId {
        module: ":jvm".into(),
        name: "main".into(),
    };
    let compilations = FileCompilations::new(
        db.db(),
        BTreeMap::from([
            (kt_js_file, js_id.clone()),
            (kt_jvm_file, jvm_id.clone()),
            (java_file, jvm_id.clone()),
        ]),
        BTreeMap::from([
            (
                js_id,
                Compilation {
                    target_platform: TargetPlatform::Js,
                    ..Compilation::default()
                },
            ),
            (
                jvm_id,
                Compilation {
                    target_platform: TargetPlatform::Jvm,
                    ..Compilation::default()
                },
            ),
        ]),
    );
    db.db_mut().set_file_compilations(compilations);

    let db = db.db();
    let kt_jvm_view = ClassViewKey::of_file(db, kt_jvm_file);
    let kt_js_view = ClassViewKey::of_file(db, kt_js_file);
    let java_view = ClassViewKey::of_file(db, java_file);

    let kt_string = kotlin_builtin_type_id(db, "String").unwrap();
    let kt_int_array = kotlin_builtin_type_id(db, "IntArray").unwrap();
    let kt_array = kotlin_builtin_type_id(db, "Array").unwrap();
    let kt_bool_array = kotlin_builtin_type_id(db, "BooleanArray").unwrap();
    let user_class = workspace_type_index(db).lookup("", "UserClass")[0];

    // Kotlin JVM view reports Serializable for String, and Serializable + Cloneable for arrays.
    assert_eq!(
        undeclared_jvm_interfaces(db, kt_jvm_view, kt_string),
        &[("java.io", "Serializable")]
    );
    for arr_id in [kt_int_array, kt_array, kt_bool_array] {
        assert_eq!(
            undeclared_jvm_interfaces(db, kt_jvm_view, arr_id),
            &[
                ("java.io", "Serializable"),
                ("java.lang", "Cloneable"),
                ("kotlin", "Cloneable"),
            ]
        );
    }
    assert!(undeclared_jvm_interfaces(db, kt_jvm_view, user_class).is_empty());

    // Java view and non-JVM Kotlin view report none.
    assert!(undeclared_jvm_interfaces(db, java_view, kt_string).is_empty());
    assert!(undeclared_jvm_interfaces(db, java_view, kt_int_array).is_empty());
    assert!(undeclared_jvm_interfaces(db, kt_js_view, kt_string).is_empty());
    assert!(undeclared_jvm_interfaces(db, kt_js_view, kt_int_array).is_empty());

    // SubtypeChecker honors undeclared JVM interfaces for Kotlin builtins and JLS 4.10.3 for Java arrays.
    let serializable = applied_ty(db, make_type_id(db, "java.io", "Serializable"), &[]);
    let java_cloneable = applied_ty(db, make_type_id(db, "java.lang", "Cloneable"), &[]);
    let kt_cloneable = applied_ty(db, make_type_id(db, "kotlin", "Cloneable"), &[]);

    let mut kt_chk = SubtypeChecker::new(db, kt_jvm_view);
    assert!(kt_chk.is_subtype(applied_ty(db, kt_string, &[]), serializable));
    assert!(!kt_chk.is_subtype(applied_ty(db, kt_string, &[]), java_cloneable));
    assert!(kt_chk.is_subtype(applied_ty(db, kt_int_array, &[]), serializable));
    assert!(kt_chk.is_subtype(applied_ty(db, kt_int_array, &[]), java_cloneable));
    assert!(kt_chk.is_subtype(applied_ty(db, kt_int_array, &[]), kt_cloneable));

    let mut js_chk = SubtypeChecker::new(db, kt_js_view);
    assert!(!js_chk.is_subtype(applied_ty(db, kt_string, &[]), serializable));
    assert!(!js_chk.is_subtype(applied_ty(db, kt_int_array, &[]), serializable));

    // Java arrays are subtypes of Serializable and Cloneable (JLS 4.10.3).
    let int_arr = Type::new(db, TypeKind::Array(int_ty(db)), Nullability::NotNull);
    let str_arr = Type::new(
        db,
        TypeKind::Array(applied_ty(db, make_type_id(db, "java.lang", "String"), &[])),
        Nullability::NotNull,
    );
    let mut java_chk = SubtypeChecker::new(db, java_view);
    for arr in [int_arr, str_arr] {
        assert!(java_chk.is_subtype(arr, serializable));
        assert!(java_chk.is_subtype(arr, java_cloneable));
        assert!(java_chk.is_subtype(arr, object_ty(db)));
    }
}

#[test]
fn strict_vs_lenient_raw_types_and_wildcard_containment() {
    let mut db = new_db();
    db.add_java(
        "class Animal {}\n\
         class Dog extends Animal {}\n\
         class Cat extends Animal {}\n\
         interface MyList<E> {}\n\
         class MyArrayList<E> implements MyList<E> {}\n\
         class BoundedList<E extends Animal> implements MyList<E> {}\n\
         class Box<T> {}",
    );
    let (_, java_file) = db.add_java("class Anchor {}");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let id = |name: &str| workspace_type_index(db).lookup("", name)[0];

    let animal = applied_ty(db, id("Animal"), &[]);
    let dog = applied_ty(db, id("Dog"), &[]);
    let cat = applied_ty(db, id("Cat"), &[]);

    let raw_list = applied_ty(db, id("MyList"), &[]);
    let raw_array_list = applied_ty(db, id("MyArrayList"), &[]);
    let list_animal = applied_ty(db, id("MyList"), &[TypeArg::Invariant(animal)]);
    let list_star = applied_ty(db, id("MyList"), &[TypeArg::Star]);
    let arr_dog = applied_ty(db, id("MyArrayList"), &[TypeArg::Invariant(dog)]);
    let arr_ext_dog = applied_ty(db, id("MyArrayList"), &[TypeArg::Covariant(dog)]);
    let arr_ext_animal = applied_ty(db, id("MyArrayList"), &[TypeArg::Covariant(animal)]);
    let arr_sup_animal = applied_ty(db, id("MyArrayList"), &[TypeArg::Contravariant(animal)]);
    let arr_sup_dog = applied_ty(db, id("MyArrayList"), &[TypeArg::Contravariant(dog)]);
    let list_ext_animal = applied_ty(db, id("MyList"), &[TypeArg::Covariant(animal)]);
    let list_sup_dog = applied_ty(db, id("MyList"), &[TypeArg::Contravariant(dog)]);
    let list_sup_animal = applied_ty(db, id("MyList"), &[TypeArg::Contravariant(animal)]);
    let bounded_star = applied_ty(db, id("BoundedList"), &[TypeArg::Star]);

    let mut lenient = SubtypeChecker::new(db, view);
    let mut strict = SubtypeChecker::new(db, view).strict();

    assert_eq!(lenient.view(), view);
    assert_eq!(strict.view(), view);

    // Raw -> parameterized: lenient accepts (unchecked conversion), strict rejects.
    assert!(lenient.is_subtype(raw_array_list, list_animal));
    assert!(!strict.is_subtype(raw_array_list, list_animal));
    assert!(lenient.is_subtype(raw_array_list, list_star));
    assert!(!strict.is_subtype(raw_array_list, list_star));
    assert!(lenient.is_subtype(raw_list, list_animal));
    assert!(!strict.is_subtype(raw_list, list_animal));

    // Parameterized -> raw and raw -> raw: accepted by both.
    assert!(strict.is_subtype(arr_dog, raw_list));
    assert!(strict.is_subtype(list_star, raw_list));
    assert!(strict.is_subtype(raw_array_list, raw_list));
    assert!(strict.is_subtype(raw_list, raw_list));

    // Strict containment (JLS 4.5.1 + 5.1.10).
    assert!(strict.is_subtype(arr_dog, list_ext_animal));
    assert!(strict.is_subtype(arr_ext_dog, list_ext_animal));
    assert!(!strict.is_subtype(arr_ext_animal, list_animal));
    assert!(!strict.is_subtype(list_star, list_animal));
    assert!(strict.is_subtype(arr_sup_animal, list_sup_dog));
    assert!(!strict.is_subtype(arr_sup_dog, list_sup_animal));
    assert!(!strict.is_subtype(arr_ext_dog, list_sup_dog));
    assert!(!strict.is_subtype(list_star, list_sup_dog));
    assert!(strict.is_subtype(arr_sup_animal, list_star));
    assert!(strict.is_subtype(
        arr_sup_animal,
        applied_ty(db, id("MyList"), &[TypeArg::Covariant(object_ty(db))])
    ));

    // Bounded star inherits declared bound (`BoundedList<?> <: MyList<? extends Animal>`).
    assert!(strict.is_subtype(bounded_star, list_ext_animal));
    assert!(!strict.is_subtype(
        bounded_star,
        applied_ty(db, id("MyList"), &[TypeArg::Covariant(dog)])
    ));
    assert!(!strict.is_subtype(
        applied_ty(db, id("MyArrayList"), &[TypeArg::Invariant(cat)]),
        applied_ty(db, id("MyList"), &[TypeArg::Invariant(dog)]),
    ));

    // Unknown arguments (Error / InferVar) are absorbed even in strict mode.
    let box_err = applied_ty(db, id("Box"), &[TypeArg::Invariant(error_ty(db))]);
    let box_inf = applied_ty(db, id("Box"), &[TypeArg::Invariant(postponed_ty(db, 3))]);
    let box_dog = applied_ty(db, id("Box"), &[TypeArg::Invariant(dog)]);
    assert!(strict.is_subtype(box_err, box_dog));
    assert!(strict.is_subtype(box_dog, box_err));
    assert!(strict.is_subtype(box_inf, box_dog));
    assert!(strict.is_subtype(box_dog, box_inf));
}

#[test]
fn flexible_platform_and_kotlin_override_parameter_matching() {
    let mut db = new_db();
    let (_, kt_file) = db.add_kotlin("class Sample");
    db.seal_workspace();
    let db = db.db();
    let kt_view = ClassViewKey::of_file(db, kt_file);

    let kt_str = builtin(db, kt_view, "String");
    let kt_str_unknown = unknown_ty(kt_str, db);
    let kt_str_null = nullable_ty(kt_str, db);
    let kt_any = builtin(db, kt_view, "Any");

    let mut plain = SubtypeChecker::new(db, kt_view);
    let mut flex = SubtypeChecker::new(db, kt_view).with_flexible_platform();

    // Plain subtyping rejects `String! <: String` and `String! <: Any`.
    assert!(!plain.is_subtype(kt_str_unknown, kt_str));
    assert!(!plain.is_subtype(kt_str_unknown, kt_any));
    // `with_flexible_platform` accepts platform-to-non-null, still rejecting `Nullable`.
    assert!(flex.is_subtype(kt_str_unknown, kt_str));
    assert!(flex.is_subtype(kt_str_unknown, kt_any));
    assert!(!flex.is_subtype(kt_str_null, kt_str));
    assert!(!flex.is_subtype(kt_str_null, kt_any));

    // `kotlin_override_parameter_matches` canonicalizes Java primitives, boxed
    // platform wrappers, and arrays into Kotlin types before invariant comparison.
    let kt_int = value_type(db, kt_view, PrimitiveType::Int);
    let kt_int_null = nullable_ty(kt_int, db);
    let kt_long = value_type(db, kt_view, PrimitiveType::Long);
    let java_int = int_ty(db);
    let java_integer_platform = unknown_ty(
        applied_ty(db, make_type_id(db, "java.lang", "Integer"), &[]),
        db,
    );
    let java_string_platform = unknown_ty(
        applied_ty(db, make_type_id(db, "java.lang", "String"), &[]),
        db,
    );
    let java_int_array = unknown_ty(
        Type::new(db, TypeKind::Array(java_int), Nullability::Unknown),
        db,
    );
    let kt_int_array = builtin(db, kt_view, "IntArray");

    assert!(plain.kotlin_override_parameter_matches(kt_int, java_int));
    assert!(!plain.kotlin_override_parameter_matches(kt_int_null, java_int));
    assert!(!plain.kotlin_override_parameter_matches(kt_long, java_int));
    assert!(plain.kotlin_override_parameter_matches(kt_int, java_integer_platform));
    assert!(plain.kotlin_override_parameter_matches(kt_int_null, java_integer_platform));
    assert!(plain.kotlin_override_parameter_matches(kt_str, java_string_platform));
    assert!(plain.kotlin_override_parameter_matches(kt_str_null, java_string_platform));
    assert!(!plain.kotlin_override_parameter_matches(kt_int, java_string_platform));
    assert!(plain.kotlin_override_parameter_matches(kt_int_array, java_int_array));
    assert!(plain.kotlin_override_parameter_matches(nullable_ty(kt_int_array, db), java_int_array));
}

#[test]
fn is_subtype_or_primitive_widening_combines_subtyping_and_jls_5_1_2() {
    let mut db = new_db();
    let (_, java_file) = db.add_java("class Base {} class Sub extends Base {}");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let base = applied_ty(db, workspace_type_index(db).lookup("", "Base")[0], &[]);
    let sub = applied_ty(db, workspace_type_index(db).lookup("", "Sub")[0], &[]);
    let integer_ty = applied_ty(db, make_type_id(db, "java.lang", "Integer"), &[]);

    let mut chk = SubtypeChecker::new(db, view);
    // Reference subtyping passes through.
    assert!(chk.is_subtype_or_primitive_widening(sub, base));
    assert!(!chk.is_subtype_or_primitive_widening(base, sub));

    // Primitive widening holds without boxing.
    assert!(chk.is_subtype_or_primitive_widening(
        byte_ty(db),
        Type::new_primitive(db, PrimitiveType::Double)
    ));
    assert!(chk.is_subtype_or_primitive_widening(
        char_ty(db),
        Type::new_primitive(db, PrimitiveType::Long)
    ));
    assert!(!chk.is_subtype_or_primitive_widening(byte_ty(db), char_ty(db)));
    assert!(!chk.is_subtype_or_primitive_widening(
        Type::new_primitive(db, PrimitiveType::Double),
        int_ty(db)
    ));
    assert!(!chk.is_subtype_or_primitive_widening(
        Type::new_primitive(db, PrimitiveType::Boolean),
        int_ty(db)
    ));

    // Boxing and unboxing are NOT included in `is_subtype_or_primitive_widening`.
    assert!(!chk.is_subtype_or_primitive_widening(int_ty(db), integer_ty));
    assert!(!chk.is_subtype_or_primitive_widening(integer_ty, int_ty(db)));
    assert!(!chk.is_subtype_or_primitive_widening(int_ty(db), object_ty(db)));
}

#[test]
fn is_assignable_covers_java_null_boxing_unboxing_captures_type_params_and_kotlin_coercions() {
    let mut db = new_db();
    db.add_java("package java.io;\npublic interface Serializable {}\n");
    db.add_java(
        "package java.lang;\n\
         public class Object {}\n\
         public abstract class Number implements java.io.Serializable {}\n\
         public interface Comparable<T> {}\n\
         public final class Integer extends Number implements Comparable<Integer> {}\n\
         public final class Double extends Number implements Comparable<Double> {}\n\
         public final class Boolean implements java.io.Serializable, Comparable<Boolean> {}\n\
         public final class String implements java.io.Serializable, Comparable<String> {}",
    );
    let (_, java_file) = db.add_java(
        "class Box<T> {}\n\
         class Holder<T extends Integer, U extends T> {}\n\
         class Unbound<X> {}",
    );
    let (_, kt_file) = db.add_kotlin(
        "fun interface IntOp { fun apply(x: Int): String }\n\
         class FnHolder<F : (Int) -> String>",
    );
    db.seal_workspace();
    let db = db.db();
    let java_view = ClassViewKey::of_file(db, java_file);
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let java_cls = |pkg: &str, name: &str| {
        applied_ty(
            db,
            resolve_type_id_in_view(db, java_view, pkg, name).unwrap(),
            &[],
        )
    };
    let integer_ty = java_cls("java.lang", "Integer");
    let number_ty = java_cls("java.lang", "Number");
    let ser_ty = java_cls("java.io", "Serializable");
    let string_ty = java_cls("java.lang", "String");
    let comp_id = resolve_type_id_in_view(db, java_view, "java.lang", "Comparable").unwrap();
    let comp_int = applied_ty(db, comp_id, &[TypeArg::Invariant(integer_ty)]);
    let num_and_ser = Type::new(
        db,
        TypeKind::Intersection(Box::new([number_ty, ser_ty])),
        Nullability::NotNull,
    );

    let mut jchk = SubtypeChecker::new(db, java_view);

    // Java null literal (`Never + Unknown`) assigns to every reference type
    // (even NotNull), and NEVER to primitives or void.
    let java_null = Type::new_never(db, Nullability::Unknown);
    assert!(jchk.is_subtype(java_null, string_ty));
    assert!(jchk.is_subtype(java_null, nullable_ty(string_ty, db)));
    assert!(!jchk.is_subtype(java_null, int_ty(db)));
    assert!(!jchk.is_subtype(java_null, unit_ty(db)));
    assert!(!jchk.is_assignable(java_null, int_ty(db)));
    assert!(!jchk.is_assignable(java_null, Type::new_primitive(db, PrimitiveType::Boolean)));

    // Boxing + widening reference conversion to Number, Comparable<Integer>,
    // Serializable, and intersection Number & Serializable.
    assert!(jchk.is_assignable(int_ty(db), number_ty));
    assert!(jchk.is_assignable(int_ty(db), ser_ty));
    assert!(jchk.is_assignable(int_ty(db), comp_int));
    assert!(jchk.is_assignable(int_ty(db), num_and_ser));
    assert!(!jchk.is_assignable(Type::new_primitive(db, PrimitiveType::Boolean), number_ty));
    assert!(jchk.is_assignable(Type::new_primitive(db, PrimitiveType::Boolean), ser_ty));

    // Boxing into a Captured lower bound (`? super Integer`) and unboxing from
    // a Captured upper bound (`? extends Integer`).
    let box_id = workspace_type_index(db).lookup("", "Box")[0];
    let cap_super_int = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: object_ty(db),
            lower: Some(integer_ty),
            site: CaptureSite::Argument(0),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let cap_extends_int = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: integer_ty,
            lower: None,
            site: CaptureSite::Argument(1),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    assert!(jchk.is_assignable(int_ty(db), cap_super_int));
    assert!(jchk.is_assignable(cap_extends_int, int_ty(db)));
    assert!(jchk.is_assignable(
        cap_extends_int,
        Type::new_primitive(db, PrimitiveType::Long)
    ));
    assert!(!jchk.is_assignable(
        cap_extends_int,
        Type::new_primitive(db, PrimitiveType::Short)
    ));

    // Unboxing from bounded and transitively bounded TypeParam (`U extends T extends Integer`).
    let holder_id = workspace_type_index(db).lookup("", "Holder")[0];
    let t_int = Type::new(
        db,
        TypeKind::TypeParam {
            owner: holder_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let u_int = Type::new(
        db,
        TypeKind::TypeParam {
            owner: holder_id,
            index: 1,
        },
        Nullability::NotNull,
    );
    for tp in [t_int, u_int] {
        assert!(jchk.is_assignable(tp, int_ty(db)));
        assert!(jchk.is_assignable(tp, Type::new_primitive(db, PrimitiveType::Long)));
        assert!(!jchk.is_assignable(tp, Type::new_primitive(db, PrimitiveType::Short)));
    }

    // Raw coercion in `is_assignable` works even when checker is strict.
    let raw_box = applied_ty(db, box_id, &[]);
    let box_str = applied_ty(db, box_id, &[TypeArg::Invariant(string_ty)]);
    let mut strict_jchk = SubtypeChecker::new(db, java_view).strict();
    assert!(strict_jchk.is_assignable(box_str, raw_box));

    // Kotlin nested platform coercion on function return types and SAM conversion
    // from nominal `Function1` / bounded `TypeParam`.
    let kt_int = value_type(db, kt_view, PrimitiveType::Int);
    let kt_str = builtin(db, kt_view, "String");
    let fn_platform_ret = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([kt_int]),
            ret: unknown_ty(kt_str, db),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let fn_non_null_ret = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([kt_int]),
            ret: kt_str,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let int_op = applied_ty(db, workspace_type_index(db).lookup("", "IntOp")[0], &[]);
    let fn1_id = kotlin_builtin_type_id_in_view(db, kt_view, "Function1").unwrap();
    let fn1_ty = applied_ty(
        db,
        fn1_id,
        &[TypeArg::Invariant(kt_int), TypeArg::Invariant(kt_str)],
    );
    let fn_holder_id = workspace_type_index(db).lookup("", "FnHolder")[0];
    let fn_tp = Type::new(
        db,
        TypeKind::TypeParam {
            owner: fn_holder_id,
            index: 0,
        },
        Nullability::NotNull,
    );

    let mut kchk = SubtypeChecker::new(db, kt_view).with_sam_rule(SamRule::Kotlin);
    assert!(!kchk.is_subtype(fn_platform_ret, fn_non_null_ret));
    assert!(kchk.is_assignable(fn_platform_ret, fn_non_null_ret));
    assert!(kchk.is_assignable(fn1_ty, int_op));
    assert!(kchk.is_assignable(fn_tp, int_op));
}
