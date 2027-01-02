// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LUB tests for compilation-view ordering, identity/bottom/nullability,
//! primitives, arrays, and function types.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use vlie_declaration_index::{
    ClassViewKey, kotlin_builtin_type_id, resolve_type_id_in_view, type_decl, type_decl_in,
    workspace_type_index,
};
use vlie_declaration_types::DeclKind;
use vlie_salsa::{FileCompilations, TestDb};
use vlie_test_mocks::classpath::{
    ACC_ABSTRACT, ACC_INTERFACE, ACC_PUBLIC, ClassFileBuilder, ClassSpec, MemoryClasspathReader,
};
use vlie_type_hierarchy::supertypes::erased_class_type;
use vlie_type_model::{IntegerConstant, Nullability, PrimitiveType, Type, TypeKind};
use vlie_type_relations::SubtypeChecker;
use vlie_type_relations::subtype_checker::glb::resolve_upper_glb;
use vlie_type_views::kotlin_view::{builtin, top_class, unit_type, value_type};

use super::{applied, func, infer_var, nullable, permutations, reading, unknown};

// ── Migrated from restored/supertypes.rs ──────────────────────────────

/// Migrated from `tests/crates/vlie-inference-tests/tests/restored/supertypes.rs`:
/// intersection part ordering in `jls_lub` reads class-vs-interface kind from
/// the compilation view rather than the pool's first archive.
#[test]
fn jls_lub_orders_intersection_parts_in_the_compilation_view() {
    let reader = Arc::new(MemoryClasspathReader::new());
    let first_path = Path::new("/vlie-memory-classpath/lub-kind-first");
    let second_path = Path::new("/vlie-memory-classpath/lub-kind-second");
    let iface_flags = ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT;
    reader.add_class(
        first_path,
        "lib/A",
        ClassFileBuilder::build(&ClassSpec::new("lib/A").access(iface_flags)),
    );
    reader.add_class(
        first_path,
        "lib/Z",
        ClassFileBuilder::build(&ClassSpec::new("lib/Z").access(iface_flags)),
    );
    reader.add_class(
        second_path,
        "lib/Z",
        ClassFileBuilder::build(&ClassSpec::new("lib/Z")),
    );
    let (id, compilation) = reading(":lub", &[second_path, first_path]);
    let mut db = TestDb::new();
    let _cp = reader.install_on(db.db_mut(), &[first_path, second_path]);
    let (_, file) = db.add_java(
        "package p; class One extends lib.Z implements lib.A {} \
         class Two extends lib.Z implements lib.A {}",
    );
    db.seal_workspace();
    let input = FileCompilations::new(
        db.db(),
        BTreeMap::from([(file, id.clone())]),
        BTreeMap::from([(id, compilation)]),
    );
    db.db_mut().set_file_compilations(input);
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let class = |package, name| {
        let base = resolve_type_id_in_view(db, view, package, name).unwrap();
        erased_class_type(db, view, base, Nullability::NotNull)
    };
    let (a, z) = (class("lib", "A"), class("lib", "Z"));
    let TypeKind::Applied { base, .. } = z.kind(db) else {
        panic!("expected a class");
    };
    assert_eq!(type_decl(db, *base).kind(db), DeclKind::Interface);
    assert_eq!(type_decl_in(db, view, *base).kind(db), DeclKind::Class);
    let mut checker = SubtypeChecker::new(db, view);
    let operands = [class("p", "One"), class("p", "Two")];
    let lub = checker.jls_lub(&operands);
    assert_eq!(lub.kind(db), &TypeKind::Intersection(Box::new([z, a])));
}

// ── LUB: identity, transparent operands, bottom & nullability ─────────

#[test]
fn common_supertype_identity_and_transparent_operands() {
    let mut db = TestDb::new();
    let (_, java_file) = db.add_java("class Alpha {} class Beta extends Alpha {}");
    let (_, kt_file) = db.add_kotlin("open class KtBase\nclass KtSub : KtBase()");
    db.seal_workspace();
    let db = db.db();
    let java_view = ClassViewKey::of_file(db, java_file);
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let id = |name: &str| workspace_type_index(db).lookup("", name)[0];

    let alpha = applied(db, id("Alpha"), &[]);
    let beta = applied(db, id("Beta"), &[]);
    let kt_base = applied(db, id("KtBase"), &[]);
    let kt_sub = applied(db, id("KtSub"), &[]);
    let err = Type::new_error(db);
    let iv0 = infer_var(db, 0);
    let iv1 = infer_var(db, 1);
    let never = Type::new_never(db, Nullability::NotNull);
    let never_null = Type::new_never(db, Nullability::Nullable);
    let kt_nothing = applied(db, kotlin_builtin_type_id(db, "Nothing").unwrap(), &[]);
    let kt_nothing_null = nullable(db, kt_nothing);
    let prim_int = Type::new_primitive(db, PrimitiveType::Int);
    let void_ty = Type::new_unit(db);

    let mut jchk = SubtypeChecker::new(db, java_view);
    let mut kchk = SubtypeChecker::new(db, kt_view);

    // Identity across kinds.
    for ty in [
        alpha,
        nullable(db, alpha),
        prim_int,
        void_ty,
        err,
        never,
        never_null,
        iv0,
    ] {
        assert_eq!(jchk.common_supertype(ty, ty), ty);
    }

    // Subtype pairs collapse to the supertype in both orders.
    assert_eq!(jchk.common_supertype(beta, alpha), alpha);
    assert_eq!(jchk.common_supertype(alpha, beta), alpha);
    assert_eq!(kchk.common_supertype(kt_sub, kt_base), kt_base);
    assert_eq!(kchk.common_supertype(kt_base, kt_sub), kt_base);

    // Error and InferVar are transparent on both sides.
    for transparent in [err, iv0, never] {
        assert_eq!(jchk.common_supertype(transparent, alpha), alpha);
        assert_eq!(jchk.common_supertype(alpha, transparent), alpha);
        assert_eq!(kchk.common_supertype(transparent, kt_base), kt_base);
        assert_eq!(kchk.common_supertype(kt_base, transparent), kt_base);
    }
    assert_eq!(kchk.common_supertype(kt_nothing, kt_base), kt_base);
    assert_eq!(kchk.common_supertype(kt_base, kt_nothing), kt_base);
    assert_eq!(jchk.common_supertype(iv0, iv1), iv1);

    // Nullable bottom (`Never?` / `Nothing?`) marks reference results nullable,
    // materializes `IntegerLiteral` to `Int?`/`UInt?`, and never attaches
    // `Nullable` to canonically `NotNull` kinds (`Primitive`, `Unit`, `Error`).
    for bottom_null in [never_null, kt_nothing_null] {
        assert_eq!(
            jchk.common_supertype(bottom_null, alpha),
            nullable(db, alpha)
        );
        assert_eq!(
            jchk.common_supertype(alpha, bottom_null),
            nullable(db, alpha)
        );
        assert_eq!(jchk.common_supertype(bottom_null, prim_int), prim_int);
        assert_eq!(jchk.common_supertype(prim_int, bottom_null), prim_int);
        assert_eq!(jchk.common_supertype(bottom_null, void_ty), void_ty);
        assert_eq!(jchk.common_supertype(void_ty, bottom_null), void_ty);
        assert_eq!(
            kchk.common_supertype(bottom_null, kt_base),
            nullable(db, kt_base)
        );
        assert_eq!(
            kchk.common_supertype(kt_base, bottom_null),
            nullable(db, kt_base)
        );
    }

    // Unsigned literal joined with `null` materializes `UInt?`.
    let lit_u = Type::new(
        db,
        TypeKind::IntegerLiteral(IntegerConstant {
            value: Some(42),
            unsigned: true,
        }),
        Nullability::NotNull,
    );
    let uint_null = nullable(db, builtin(db, kt_view, "UInt"));
    assert_eq!(kchk.common_supertype(never_null, lit_u), uint_null);
    assert_eq!(kchk.common_supertype(lit_u, never_null), uint_null);

    // Non-null + Unknown nullability prefers Unknown via `supertype_of_all`,
    // and Unknown + Nullable prefers Nullable.
    let alpha_unk = unknown(db, alpha);
    let alpha_null = nullable(db, alpha);
    assert_eq!(jchk.common_supertype(alpha, alpha_unk), alpha_unk);
    assert_eq!(jchk.common_supertype(alpha_unk, alpha), alpha_unk);
    assert_eq!(jchk.common_supertype(alpha_unk, alpha_null), alpha_null);
    assert_eq!(jchk.common_supertype(alpha_null, alpha_unk), alpha_null);
}

// ── LUB: primitives in Java vs Kotlin ─────────────────────────────────

#[test]
fn common_supertype_primitives_java_widening_vs_kotlin_no_widening() {
    use PrimitiveType::*;
    let mut db = TestDb::new();
    let (_, java_file) = db.add_java("class Probe {}");
    let (_, kt_file) = db.add_kotlin("class KtProbe");
    db.seal_workspace();
    let db = db.db();
    let java_view = ClassViewKey::of_file(db, java_file);
    let kt_view = ClassViewKey::of_file(db, kt_file);

    let java_obj = top_class(db, java_view);
    let kt_any = top_class(db, kt_view);
    let mut jchk = SubtypeChecker::new(db, java_view);
    let mut kchk = SubtypeChecker::new(db, kt_view);

    let prim = |p| Type::new_primitive(db, p);

    // Java numeric widening pairs (JLS Table 15.25-B), verified in both orders.
    let widened_cases = [
        (Byte, Short, Short),
        (Byte, Char, Int),
        (Short, Char, Int),
        (Byte, Int, Int),
        (Short, Int, Int),
        (Char, Int, Int),
        (Int, Long, Long),
        (Char, Long, Long),
        (Int, Float, Float),
        (Long, Float, Float),
        (Float, Double, Double),
        (Byte, Double, Double),
        (Char, Double, Double),
    ];
    for (a, b, expected) in widened_cases {
        assert_eq!(
            jchk.common_supertype(prim(a), prim(b)),
            prim(expected),
            "Java lub({a:?}, {b:?})"
        );
        assert_eq!(
            jchk.common_supertype(prim(b), prim(a)),
            prim(expected),
            "Java lub({b:?}, {a:?})"
        );
        // Kotlin performs no implicit primitive widening.
        assert_eq!(
            kchk.common_supertype(prim(a), prim(b)),
            kt_any,
            "Kotlin lub({a:?}, {b:?})"
        );
        assert_eq!(
            kchk.common_supertype(prim(b), prim(a)),
            kt_any,
            "Kotlin lub({b:?}, {a:?})"
        );
    }

    // Boolean + numeric primitive -> Object in Java, Any in Kotlin; boolean + boolean -> boolean.
    assert_eq!(
        jchk.common_supertype(prim(Boolean), prim(Boolean)),
        prim(Boolean)
    );
    for numeric in [Byte, Short, Char, Int, Long, Float, Double] {
        assert_eq!(
            jchk.common_supertype(prim(Boolean), prim(numeric)),
            java_obj
        );
        assert_eq!(
            jchk.common_supertype(prim(numeric), prim(Boolean)),
            java_obj
        );
        assert_eq!(kchk.common_supertype(prim(Boolean), prim(numeric)), kt_any);
    }

    // Kotlin modeled number classes (`kotlin.Int` + `kotlin.Long`) share
    // `kotlin.Number` and `kotlin.Comparable<...>`.
    let kt_int = value_type(db, kt_view, Int);
    let kt_long = value_type(db, kt_view, Long);
    let kt_number = builtin(db, kt_view, "Number");
    let kt_num_lub = kchk.common_supertype(kt_int, kt_long);
    assert_eq!(kt_num_lub, kchk.common_supertype(kt_long, kt_int));
    assert!(kchk.is_subtype(kt_num_lub, kt_number));
    assert!(kchk.is_subtype(kt_int, kt_num_lub));
    assert!(kchk.is_subtype(kt_long, kt_num_lub));
}

// ── LUB: arrays (reference, nested, primitive, array interfaces) ──────

#[test]
fn common_supertype_and_jls_lub_arrays() {
    let mut db = TestDb::new();
    db.add_java("package java.io; public interface Serializable {}");
    db.add_java("package java.lang; public interface Cloneable {} public class Object {}");
    let (_, java_file) = db.add_java(
        "class Animal {}\n\
         class Dog extends Animal {}\n\
         class Cat extends Animal {}\n\
         class Bird extends Animal {}",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let id = |name: &str| workspace_type_index(db).lookup("", name)[0];

    let animal = applied(db, id("Animal"), &[]);
    let dog = applied(db, id("Dog"), &[]);
    let cat = applied(db, id("Cat"), &[]);
    let bird = applied(db, id("Bird"), &[]);
    let arr = |elem, null| Type::new(db, TypeKind::Array(elem), null);

    let dog_arr = arr(dog, Nullability::NotNull);
    let cat_arr = arr(cat, Nullability::NotNull);
    let bird_arr = arr(bird, Nullability::NotNull);
    let animal_arr = arr(animal, Nullability::NotNull);

    let mut chk = SubtypeChecker::new(db, view);

    // Covariant reference array LUB.
    assert_eq!(chk.common_supertype(dog_arr, cat_arr), animal_arr);
    assert_eq!(chk.common_supertype(cat_arr, dog_arr), animal_arr);

    // Nullability propagation on reference arrays: Nullable > Unknown > NotNull.
    let cat_arr_unk = arr(cat, Nullability::Unknown);
    let cat_arr_null = arr(cat, Nullability::Nullable);
    assert_eq!(
        chk.common_supertype(dog_arr, cat_arr_unk),
        arr(animal, Nullability::Unknown)
    );
    assert_eq!(
        chk.common_supertype(dog_arr, cat_arr_null),
        arr(animal, Nullability::Nullable)
    );
    assert_eq!(
        chk.common_supertype(cat_arr_unk, arr(dog, Nullability::Nullable)),
        arr(animal, Nullability::Nullable)
    );

    // Multi-operand order independence for reference arrays.
    let three = [dog_arr, cat_arr, bird_arr];
    for order in permutations(&three) {
        assert_eq!(SubtypeChecker::new(db, view).jls_lub(&order), animal_arr);
    }

    // Nested 2D reference arrays merge recursively.
    let dog_2d = arr(dog_arr, Nullability::NotNull);
    let cat_2d = arr(cat_arr, Nullability::NotNull);
    let animal_2d = arr(animal_arr, Nullability::NotNull);
    assert_eq!(chk.common_supertype(dog_2d, cat_2d), animal_2d);
    assert_eq!(chk.common_supertype(cat_2d, dog_2d), animal_2d);

    // Primitive arrays: identical stays itself; distinct primitive arrays or
    // mixed primitive/reference arrays fall back to Object.
    let int_arr = arr(
        Type::new_primitive(db, PrimitiveType::Int),
        Nullability::NotNull,
    );
    let long_arr = arr(
        Type::new_primitive(db, PrimitiveType::Long),
        Nullability::NotNull,
    );
    let obj = top_class(db, view);
    assert_eq!(chk.common_supertype(int_arr, int_arr), int_arr);
    assert_eq!(chk.common_supertype(int_arr, long_arr), obj);
    assert_eq!(chk.common_supertype(int_arr, dog_arr), obj);
    assert_eq!(chk.jls_lub(&[int_arr, long_arr]), obj);

    // Array + Cloneable / Serializable collapses to the interface via subtyping.
    let ser = applied(
        db,
        resolve_type_id_in_view(db, view, "java.io", "Serializable").unwrap(),
        &[],
    );
    let cloneable = applied(
        db,
        resolve_type_id_in_view(db, view, "java.lang", "Cloneable").unwrap(),
        &[],
    );
    assert_eq!(chk.common_supertype(dog_arr, ser), ser);
    assert_eq!(chk.common_supertype(ser, dog_arr), ser);
    assert_eq!(chk.common_supertype(int_arr, cloneable), cloneable);
    assert_eq!(chk.common_supertype(cloneable, int_arr), cloneable);
}

// ── LUB: function types (Java & Kotlin) ───────────────────────────────

#[test]
fn common_supertype_and_jls_lub_function_types() {
    let mut db = TestDb::new();
    let (_, java_file) = db.add_java(
        "class Animal {}\n\
         class Dog extends Animal {}\n\
         class Cat extends Animal {}\n\
         interface I1 {}\n\
         interface I2 {}",
    );
    let (_, kt_file) = db.add_kotlin(
        "open class KAnimal\n\
         class KDog : KAnimal()\n\
         class KCat : KAnimal()\n\
         interface KI1\n\
         interface KI2",
    );
    db.seal_workspace();
    let db = db.db();
    let java_view = ClassViewKey::of_file(db, java_file);
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let id = |name: &str| workspace_type_index(db).lookup("", name)[0];

    let animal = applied(db, id("Animal"), &[]);
    let dog = applied(db, id("Dog"), &[]);
    let cat = applied(db, id("Cat"), &[]);
    let i1 = applied(db, id("I1"), &[]);
    let i2 = applied(db, id("I2"), &[]);

    let k_animal = applied(db, id("KAnimal"), &[]);
    let k_dog = applied(db, id("KDog"), &[]);
    let k_cat = applied(db, id("KCat"), &[]);
    let ki1 = applied(db, id("KI1"), &[]);
    let ki2 = applied(db, id("KI2"), &[]);
    let kt_unit = unit_type(db, kt_view);

    let mut jchk = SubtypeChecker::new(db, java_view);
    let mut kchk = SubtypeChecker::new(db, kt_view);

    // Contravariant params via subtype relation + covariant return via LUB.
    let f1 = func(db, None, &[animal], dog, false);
    let f2 = func(db, None, &[dog], cat, false);
    let expected = func(db, None, &[dog], animal, false);
    assert_eq!(jchk.common_supertype(f1, f2), expected);
    assert_eq!(jchk.common_supertype(f2, f1), expected);

    // Unrelated parameter interfaces: Kotlin forms GLB intersection `KI1 & KI2`,
    // whereas Java falls back to `java.lang.Object`.
    let kf1 = func(db, None, &[ki1], k_dog, false);
    let kf2 = func(db, None, &[ki2], k_cat, false);
    let k_param_glb = resolve_upper_glb(db, kt_view, &[ki1, ki2]);
    let expected_kfn = func(db, None, &[k_param_glb], k_animal, false);
    assert_eq!(kchk.common_supertype(kf1, kf2), expected_kfn);
    assert_eq!(kchk.common_supertype(kf2, kf1), expected_kfn);

    let jf1 = func(db, None, &[i1], dog, false);
    let jf2 = func(db, None, &[i2], cat, false);
    assert_eq!(jchk.common_supertype(jf1, jf2), top_class(db, java_view));

    // Extension receiver preserved when all operands have receivers, and flattened
    // into regular params when mixed with a non-receiver function of equal total arity.
    let ext1 = func(db, Some(k_animal), &[ki1], k_dog, false);
    let ext2 = func(db, Some(k_dog), &[ki1], k_cat, false);
    assert_eq!(
        kchk.common_supertype(ext1, ext2),
        func(db, Some(k_dog), &[ki1], k_animal, false)
    );
    let plain2 = func(db, None, &[k_dog, ki1], k_cat, false);
    assert_eq!(
        kchk.common_supertype(ext1, plain2),
        func(db, None, &[k_dog, ki1], k_animal, false)
    );
    assert_eq!(
        kchk.common_supertype(plain2, ext1),
        func(db, None, &[k_dog, ki1], k_animal, false)
    );

    // Kotlin normalizes raw `TypeKind::Unit` return types to `kotlin.Unit`.
    let fn_void = func(db, None, &[k_animal], Type::new_unit(db), false);
    let fn_kt_unit = func(db, None, &[k_dog], kt_unit, false);
    assert_eq!(
        kchk.common_supertype(fn_void, fn_kt_unit),
        func(db, None, &[k_dog], kt_unit, false)
    );

    // Nullable function LUB preserves nullable.
    let kf1_null = nullable(db, kf1);
    assert_eq!(
        kchk.common_supertype(kf1_null, kf2),
        nullable(db, expected_kfn)
    );

    // Differing arity or differing `suspend` flag cannot share a function LUB.
    let fn_0 = func(db, None, &[], k_dog, false);
    let fn_1 = func(db, None, &[k_dog], k_dog, false);
    let fn_1_susp = func(db, None, &[k_dog], k_dog, true);
    let kt_any = top_class(db, kt_view);
    assert_eq!(kchk.common_supertype(fn_0, fn_1), kt_any);
    assert_eq!(kchk.common_supertype(fn_1, fn_1_susp), kt_any);
    assert_eq!(
        kchk.common_supertype(nullable(db, fn_0), fn_1),
        nullable(db, kt_any)
    );

    // Multi-operand `jls_lub` over 3 function types.
    let f3 = func(db, None, &[k_animal], k_dog, false);
    let f4 = func(db, None, &[k_dog], k_cat, false);
    let f5 = func(db, None, &[k_dog], k_animal, false);
    for order in permutations(&[f3, f4, f5]) {
        assert_eq!(
            SubtypeChecker::new(db, kt_view).jls_lub(&order),
            func(db, None, &[k_dog], k_animal, false)
        );
    }
}
