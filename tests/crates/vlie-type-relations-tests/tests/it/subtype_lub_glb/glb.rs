// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! GLB (`glb.rs`) tests: `is_definitely_non_null` and `resolve_upper_glb`.

use vlie_declaration_index::{ClassViewKey, workspace_type_index};
use vlie_salsa::{TestDb, WellKnownType};
use vlie_type_hierarchy::kotlin_nullability::{definitely_non_null, holds_null, non_null};
use vlie_type_model::{Nullability, Type, TypeKind};
use vlie_type_relations::SubtypeChecker;
use vlie_type_relations::subtype_checker::glb::{is_definitely_non_null, resolve_upper_glb};
use vlie_type_views::kotlin_view::{builtin, top_class};

use super::{applied, func, make_id, nullable, permutations, unknown};

#[test]
fn is_definitely_non_null_recognizes_only_type_param_and_kotlin_any() {
    let mut db = TestDb::new();
    let (_, kt_file) = db.add_kotlin("interface I\nclass Box<T>");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let id = |name: &str| workspace_type_index(db).lookup("", name)[0];

    let box_id = id("Box");
    let t = Type::new(
        db,
        TypeKind::TypeParam {
            owner: box_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let any = builtin(db, view, "Any");
    let string = builtin(db, view, "String");
    let iface = applied(db, id("I"), &[]);
    let java_obj = applied(db, make_id(db, "java.lang", "Object"), &[]);

    // Exact `T & kotlin.Any` (constructed via helper or directly) returns true.
    let dnn = definitely_non_null(db, view, t);
    assert!(is_definitely_non_null(db, dnn));
    let manual_dnn = Type::new(
        db,
        TypeKind::Intersection(Box::new([t, any])),
        Nullability::NotNull,
    );
    assert!(is_definitely_non_null(db, manual_dnn));

    // Reversed order `Any & T` is NOT recognized as definitely non-null.
    let reversed = Type::new(
        db,
        TypeKind::Intersection(Box::new([any, t])),
        Nullability::NotNull,
    );
    assert!(!is_definitely_non_null(db, reversed));

    // Non-TypeParam first part (`String & Any`) is false.
    let str_any = Type::new(
        db,
        TypeKind::Intersection(Box::new([string, any])),
        Nullability::NotNull,
    );
    assert!(!is_definitely_non_null(db, str_any));

    // Non-Any second part (`T & I`, `T & java.lang.Object`) is false.
    let t_iface = Type::new(
        db,
        TypeKind::Intersection(Box::new([t, iface])),
        Nullability::NotNull,
    );
    assert!(!is_definitely_non_null(db, t_iface));
    let t_obj = Type::new(
        db,
        TypeKind::Intersection(Box::new([t, java_obj])),
        Nullability::NotNull,
    );
    assert!(!is_definitely_non_null(db, t_obj));

    // Three-part intersection `T & Any & I` is false.
    let three = Type::new(
        db,
        TypeKind::Intersection(Box::new([t, any, iface])),
        Nullability::NotNull,
    );
    assert!(!is_definitely_non_null(db, three));

    // Non-intersection types are false.
    for non_inter in [t, any, string, iface, Type::new_error(db)] {
        assert!(!is_definitely_non_null(db, non_inter));
    }
}

#[test]
fn resolve_upper_glb_empty_singleton_duplicates_and_subtype_collapse() {
    let mut db = TestDb::new();
    let (_, kt_file) = db.add_kotlin(
        "open class Animal\n\
         open class Mammal : Animal()\n\
         class Dog : Mammal()\n\
         interface Pet\n\
         class PetDog : Dog(), Pet",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let id = |name: &str| workspace_type_index(db).lookup("", name)[0];

    let animal = applied(db, id("Animal"), &[]);
    let mammal = applied(db, id("Mammal"), &[]);
    let dog = applied(db, id("Dog"), &[]);
    let pet = applied(db, id("Pet"), &[]);
    let pet_dog = applied(db, id("PetDog"), &[]);

    // Empty returns Error.
    assert_eq!(resolve_upper_glb(db, view, &[]), Type::new_error(db));

    // Single element returns itself verbatim (including nullable and Error).
    for single in [animal, nullable(db, dog), Type::new_error(db)] {
        assert_eq!(resolve_upper_glb(db, view, &[single]), single);
    }

    // Duplicates collapse to one type.
    assert_eq!(resolve_upper_glb(db, view, &[dog, dog, dog]), dog);

    // Subtype chain collapses to the most specific type regardless of order.
    for order in permutations(&[animal, mammal, dog]) {
        assert_eq!(resolve_upper_glb(db, view, &order), dog, "order {order:?}");
    }

    // `PetDog` is a subtype of both `Dog` and `Pet` and `Animal`.
    for order in permutations(&[animal, pet, pet_dog, dog]) {
        assert_eq!(
            resolve_upper_glb(db, view, &order),
            pet_dog,
            "order {order:?}"
        );
    }

    // `Never` (bottom) absorbs every upper bound in a non-null meet.
    let never = Type::new_never(db, Nullability::NotNull);
    assert_eq!(resolve_upper_glb(db, view, &[animal, never]), never);
    assert_eq!(resolve_upper_glb(db, view, &[never, animal]), never);

    // `Any` (top) is redundant against any non-null bound.
    let any = builtin(db, view, "Any");
    assert_eq!(resolve_upper_glb(db, view, &[any, dog]), dog);
    assert_eq!(resolve_upper_glb(db, view, &[dog, any]), dog);
}

#[test]
fn resolve_upper_glb_is_order_independent_for_unrelated_bounds_and_nested_intersections() {
    let mut db = TestDb::new();
    let (_, kt_file) = db.add_kotlin(
        "interface I1\n\
         interface I2\n\
         interface I3\n\
         interface I4\n\
         interface Sub1 : I1",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let id = |name: &str| workspace_type_index(db).lookup("", name)[0];

    let i1 = applied(db, id("I1"), &[]);
    let i2 = applied(db, id("I2"), &[]);
    let i3 = applied(db, id("I3"), &[]);
    let i4 = applied(db, id("I4"), &[]);
    let sub1 = applied(db, id("Sub1"), &[]);

    // 2, 3, and 4 incomparable interfaces produce one canonical intersection in every order.
    let two = [i1, i2];
    let expected_two = resolve_upper_glb(db, view, &two);
    assert!(matches!(expected_two.kind(db), TypeKind::Intersection(parts) if parts.len() == 2));
    assert_eq!(resolve_upper_glb(db, view, &[i2, i1]), expected_two);

    let three = [i1, i2, i3];
    let expected_three = resolve_upper_glb(db, view, &three);
    assert!(matches!(expected_three.kind(db), TypeKind::Intersection(parts) if parts.len() == 3));
    for order in permutations(&three) {
        assert_eq!(resolve_upper_glb(db, view, &order), expected_three);
    }

    let four = [i1, i2, i3, i4];
    let expected_four = resolve_upper_glb(db, view, &four);
    assert!(matches!(expected_four.kind(db), TypeKind::Intersection(parts) if parts.len() == 4));
    for order in permutations(&four) {
        assert_eq!(resolve_upper_glb(db, view, &order), expected_four);
    }

    // Nested intersections flatten cleanly and redundant supertypes are dropped.
    let nested_12 = Type::new(
        db,
        TypeKind::Intersection(Box::new([i1, i2])),
        Nullability::NotNull,
    );
    let nested_23 = Type::new(
        db,
        TypeKind::Intersection(Box::new([i2, i3])),
        Nullability::NotNull,
    );
    assert_eq!(
        resolve_upper_glb(db, view, &[nested_12, nested_23]),
        expected_three
    );
    assert_eq!(
        resolve_upper_glb(db, view, &[nested_23, nested_12]),
        expected_three
    );

    // `Sub1` eliminates `I1` inside a flattened nested intersection.
    let with_sub = resolve_upper_glb(db, view, &[nested_12, sub1]);
    assert_eq!(with_sub, resolve_upper_glb(db, view, &[sub1, i2]));

    // Nullable outer intersection lifts nullability onto its components:
    // `(I1 & I2)?` met with `I3?` yields `(I1? & I2? & I3?)?`.
    let nested_null = Type::new(
        db,
        TypeKind::Intersection(Box::new([i1, i2])),
        Nullability::Nullable,
    );
    let met_null = resolve_upper_glb(db, view, &[nested_null, nullable(db, i3)]);
    assert_eq!(met_null.nullability(db), Nullability::Nullable);
    let TypeKind::Intersection(parts) = met_null.kind(db) else {
        panic!("expected intersection, got {met_null:?}");
    };
    assert_eq!(parts.len(), 3);
    assert!(
        parts
            .iter()
            .all(|p| p.nullability(db) == Nullability::Nullable)
    );

    // Unknown outer intersection lifts `NotNull` components to `Unknown` while
    // preserving `Nullable` components when met with another `Nullable` bound.
    let nested_unk = Type::new(
        db,
        TypeKind::Intersection(Box::new([i1, nullable(db, i2)])),
        Nullability::Unknown,
    );
    let met_unk = resolve_upper_glb(db, view, &[nested_unk, nullable(db, i3)]);
    assert_eq!(met_unk.nullability(db), Nullability::Unknown);
    let TypeKind::Intersection(unk_parts) = met_unk.kind(db) else {
        panic!("expected intersection, got {met_unk:?}");
    };
    assert_eq!(unk_parts.len(), 3);
    assert!(
        unk_parts
            .iter()
            .all(|p| p.nullability(db) == Nullability::Unknown)
    );
}

#[test]
fn resolve_upper_glb_meet_nullability_lattice_and_definitely_non_null_preservation() {
    let mut db = TestDb::new();
    let (_, kt_file) = db.add_kotlin(
        "interface I1\n\
         interface I2\n\
         open class Animal\n\
         class Dog : Animal()\n\
         class Holder<T, U, B : Dog, C : Animal>",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let id = |name: &str| workspace_type_index(db).lookup("", name)[0];

    let i1 = applied(db, id("I1"), &[]);
    let i2 = applied(db, id("I2"), &[]);
    let i1_null = nullable(db, i1);
    let i2_null = nullable(db, i2);
    let i1_unk = unknown(db, i1);
    let i2_unk = unknown(db, i2);
    let animal = applied(db, id("Animal"), &[]);
    let dog = applied(db, id("Dog"), &[]);

    let holder_id = id("Holder");
    let tp = |index| {
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: holder_id,
                index,
            },
            Nullability::NotNull,
        )
    };
    let (t, u, b_dog, c_animal) = (tp(0), tp(1), tp(2), tp(3));

    // 1. All Nullable -> Nullable intersection of Nullable components.
    let all_null = resolve_upper_glb(db, view, &[i1_null, i2_null]);
    assert_eq!(all_null.nullability(db), Nullability::Nullable);
    assert_eq!(all_null, resolve_upper_glb(db, view, &[i2_null, i1_null]));
    let mut chk = SubtypeChecker::new(db, view);
    assert!(chk.is_subtype(all_null, i1_null));
    assert!(chk.is_subtype(all_null, i2_null));
    assert!(!chk.is_subtype(all_null, i1));

    // 2. Platform (`Unknown`) + `Nullable` -> `Unknown` intersection with `Nullable` tightened to `Unknown`.
    let unk_null = resolve_upper_glb(db, view, &[i1_unk, i2_null]);
    assert_eq!(unk_null.nullability(db), Nullability::Unknown);
    assert_eq!(unk_null, resolve_upper_glb(db, view, &[i2_null, i1_unk]));
    let TypeKind::Intersection(parts) = unk_null.kind(db) else {
        panic!("expected intersection, got {unk_null:?}");
    };
    assert_eq!(parts.as_ref(), &[i1_unk, i2_unk]);

    // 3. `NotNull` + `Nullable` -> `NotNull` intersection with `Nullable` tightened to `NotNull`.
    let nn_null = resolve_upper_glb(db, view, &[i1_null, i2]);
    assert_eq!(nn_null.nullability(db), Nullability::NotNull);
    assert_eq!(nn_null, resolve_upper_glb(db, view, &[i2, i1_null]));
    assert!(chk.is_subtype(nn_null, i1));
    assert!(chk.is_subtype(nn_null, i2));

    // 4. `NotNull` + `Unknown` -> `NotNull` intersection with `Unknown` tightened to `NotNull`.
    let nn_unk = resolve_upper_glb(db, view, &[i1_unk, i2]);
    assert_eq!(nn_unk.nullability(db), Nullability::NotNull);
    assert_eq!(nn_unk, resolve_upper_glb(db, view, &[i2, i1_unk]));
    assert_eq!(nn_unk, nn_null);

    // 5. Same class with `NotNull` + `Nullable` collapses to `NotNull` (`I1`).
    assert_eq!(resolve_upper_glb(db, view, &[i1, i1_null]), i1);
    assert_eq!(resolve_upper_glb(db, view, &[i1_null, i1]), i1);
    assert_eq!(resolve_upper_glb(db, view, &[i1_unk, i1_null]), i1_unk);

    // 6. Two unbounded Kotlin type params `[T, U]` produce `UnboundedNotNull`:
    // top-level `NotNull`, components stay raw `T` and `U` (NOT `T & Any`),
    // and distinct rigid variables do NOT collapse into each other.
    assert!(holds_null(db, view, t));
    assert!(holds_null(db, view, u));
    let t_and_u = resolve_upper_glb(db, view, &[t, u]);
    assert_eq!(t_and_u, resolve_upper_glb(db, view, &[u, t]));
    assert_eq!(t_and_u.nullability(db), Nullability::NotNull);
    let TypeKind::Intersection(tu_parts) = t_and_u.kind(db) else {
        panic!("expected T & U intersection, got {t_and_u:?}");
    };
    assert_eq!(tu_parts.len(), 2);
    assert!(tu_parts.contains(&t));
    assert!(tu_parts.contains(&u));
    assert!(!tu_parts.iter().any(|p| is_definitely_non_null(db, *p)));

    // 7. Unbounded `T` met with a definitely non-null class `I1` tightens `T`
    // to `T & Any` and preserves `T & Any` intact.
    let t_dnn = non_null(db, view, t);
    assert!(is_definitely_non_null(db, t_dnn));
    let t_and_i1 = resolve_upper_glb(db, view, &[t, i1]);
    assert_eq!(t_and_i1, resolve_upper_glb(db, view, &[i1, t]));
    assert_eq!(t_and_i1.nullability(db), Nullability::NotNull);
    let TypeKind::Intersection(ti_parts) = t_and_i1.kind(db) else {
        panic!("expected (T & Any) & I1 intersection, got {t_and_i1:?}");
    };
    assert_eq!(ti_parts.len(), 2);
    assert!(ti_parts.contains(&i1));
    assert!(ti_parts.contains(&t_dnn));

    // Passing `T & Any` explicitly into `resolve_upper_glb` keeps `T & Any`
    // intact instead of flattening `Any` out.
    let explicit_dnn = resolve_upper_glb(db, view, &[t_dnn, i1]);
    assert_eq!(explicit_dnn, t_and_i1);

    // 8. Unbounded `T` met with `I1?` stays `UnboundedNotNull` (`NotNull` top,
    // without turning `T` into `T & Any`).
    let t_and_i1_null = resolve_upper_glb(db, view, &[t, i1_null]);
    assert_eq!(t_and_i1_null.nullability(db), Nullability::NotNull);
    let TypeKind::Intersection(tn_parts) = t_and_i1_null.kind(db) else {
        panic!("expected T & I1? intersection, got {t_and_i1_null:?}");
    };
    assert_eq!(tn_parts.len(), 2);
    assert!(tn_parts.contains(&t));
    assert!(tn_parts.contains(&i1_null));

    // 9. Bounded rigid type variable `[B : Dog, Animal]` collapses to `B` (since `B <: Animal`),
    // while `[C : Animal, Dog]` keeps both `C` and `Dog` (neither is subtype of the other).
    assert_eq!(resolve_upper_glb(db, view, &[b_dog, animal]), b_dog);
    assert_eq!(resolve_upper_glb(db, view, &[animal, b_dog]), b_dog);
    let c_and_dog = resolve_upper_glb(db, view, &[c_animal, dog]);
    assert_eq!(c_and_dog, resolve_upper_glb(db, view, &[dog, c_animal]));
    let TypeKind::Intersection(cd_parts) = c_and_dog.kind(db) else {
        panic!("expected C & Dog intersection, got {c_and_dog:?}");
    };
    assert_eq!(cd_parts.len(), 2);
    assert!(cd_parts.contains(&c_animal));
    assert!(cd_parts.contains(&dog));
}

#[test]
fn resolve_upper_glb_arrays_functions_flexible_and_java_view() {
    let mut db = TestDb::new();
    let (_, kt_file) = db.add_kotlin(
        "open class Animal\n\
         class Dog : Animal()\n\
         interface I1\n\
         interface I2",
    );
    let (_, java_file) = db.add_java(
        "class JAnimal {}\n\
         class JDog extends JAnimal {}\n\
         interface JI1 {}\n\
         interface JI2 {}",
    );
    db.seal_workspace();
    let db = db.db();
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let java_view = ClassViewKey::of_file(db, java_file);
    let id = |name: &str| workspace_type_index(db).lookup("", name)[0];

    let animal = applied(db, id("Animal"), &[]);
    let dog = applied(db, id("Dog"), &[]);
    let i1 = applied(db, id("I1"), &[]);
    let i2 = applied(db, id("I2"), &[]);

    // Covariant arrays collapse in GLB (`Animal[]` & `Dog[]` -> `Dog[]`).
    let arr_animal = Type::new(db, TypeKind::Array(animal), Nullability::NotNull);
    let arr_dog = Type::new(db, TypeKind::Array(dog), Nullability::NotNull);
    assert_eq!(
        resolve_upper_glb(db, kt_view, &[arr_animal, arr_dog]),
        arr_dog
    );
    assert_eq!(
        resolve_upper_glb(db, kt_view, &[arr_dog, arr_animal]),
        arr_dog
    );

    // Function types related by subtyping collapse to the more specific function.
    let fn_general = func(db, None, &[dog], animal, false);
    let fn_specific = func(db, None, &[animal], dog, false);
    assert_eq!(
        resolve_upper_glb(db, kt_view, &[fn_general, fn_specific]),
        fn_specific
    );
    assert_eq!(
        resolve_upper_glb(db, kt_view, &[fn_specific, fn_general]),
        fn_specific
    );

    // Unrelated function types form a canonical intersection.
    let fn_a = func(db, None, &[i1], i1, false);
    let fn_b = func(db, None, &[i2], i2, false);
    let fn_glb = resolve_upper_glb(db, kt_view, &[fn_a, fn_b]);
    assert_eq!(fn_glb, resolve_upper_glb(db, kt_view, &[fn_b, fn_a]));
    assert!(matches!(fn_glb.kind(db), TypeKind::Intersection(parts) if parts.len() == 2));

    // Flexible upper bound met with a narrower non-null bound collapses to the narrower bound.
    let flex_animal = Type::new(
        db,
        TypeKind::Flexible {
            lower: animal,
            upper: nullable(db, animal),
        },
        Nullability::Unknown,
    );
    assert_eq!(resolve_upper_glb(db, kt_view, &[flex_animal, dog]), dog);
    assert_eq!(resolve_upper_glb(db, kt_view, &[dog, flex_animal]), dog);

    // Java view also resolves GLBs deterministically and collapses subtypes.
    let j_animal = applied(db, id("JAnimal"), &[]);
    let j_dog = applied(db, id("JDog"), &[]);
    let ji1 = applied(db, id("JI1"), &[]);
    let ji2 = applied(db, id("JI2"), &[]);
    assert_eq!(resolve_upper_glb(db, java_view, &[j_animal, j_dog]), j_dog);
    assert_eq!(
        resolve_upper_glb(db, java_view, &[ji1, ji2]),
        resolve_upper_glb(db, java_view, &[ji2, ji1])
    );

    // Verify `java.lang.Object` is bare top in Java view and collapses in GLB.
    let j_obj = top_class(db, java_view);
    assert!(j_obj.is_bare(db, WellKnownType::JavaLangObject));
    assert_eq!(resolve_upper_glb(db, java_view, &[j_obj, ji1]), ji1);
    assert_eq!(resolve_upper_glb(db, java_view, &[ji1, j_obj]), ji1);
}
