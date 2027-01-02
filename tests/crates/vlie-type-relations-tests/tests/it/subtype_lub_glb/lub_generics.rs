// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LUB tests for generic argument merging (lca), wildcards, raw types,
//! enclosing outers, variance, recursive F-bounds, type params, and captures.

use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view, workspace_type_index};
use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
use vlie_type_model::{CaptureSite, Nullability, Type, TypeArg, TypeKind};
use vlie_type_relations::SubtypeChecker;
use vlie_type_views::kotlin_view::{builtin, top_class};

use super::{applied, applied_outer, infer_var, nullable, unknown};

// ── LUB: generic argument merging (lca), wildcards, raw, outer, variance ─

#[test]
fn jls_lub_merges_wildcards_contravariance_platform_nullness_raw_and_enclosing_outers() {
    let mut db = TestDb::new();
    db.add_java(
        "package java.lang; public class Object {} public class String {} public class Integer {}",
    );
    let (_, java_file) = db.add_java(
        "class Animal {}\n\
         class Dog extends Animal {}\n\
         class Cat extends Animal {}\n\
         class Box<T> {}\n\
         class Outer<T> { class Inner {} }",
    );
    let (_, kt_file) = db.add_kotlin(
        "open class KAnimal\n\
         class KDog : KAnimal()\n\
         class KCat : KAnimal()\n\
         class Producer<out T>\n\
         class Consumer<in T>\n\
         class MutableBox<T>",
    );
    db.seal_workspace();
    let db = db.db();
    let java_view = ClassViewKey::of_file(db, java_file);
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let id = |name: &str| workspace_type_index(db).lookup("", name)[0];

    let animal = applied(db, id("Animal"), &[]);
    let dog = applied(db, id("Dog"), &[]);
    let cat = applied(db, id("Cat"), &[]);
    let string = applied(
        db,
        resolve_type_id_in_view(db, java_view, "java.lang", "String").unwrap(),
        &[],
    );
    let integer = applied(
        db,
        resolve_type_id_in_view(db, java_view, "java.lang", "Integer").unwrap(),
        &[],
    );
    let obj = top_class(db, java_view);
    let box_id = id("Box");
    let box_of = |arg| applied(db, box_id, &[arg]);

    let mut jchk = SubtypeChecker::new(db, java_view);

    // Invariant unrelated args whose LUB is Object collapse `? extends Object` -> `?`.
    assert_eq!(
        jchk.jls_lub(&[
            box_of(TypeArg::Invariant(string)),
            box_of(TypeArg::Invariant(integer))
        ]),
        box_of(TypeArg::Star)
    );

    // Nested `? extends Object` rewrites to `?` inside `lca` when merging `Box<Box<? extends Object>>` with `Box<Box<String>>`.
    let nested_ext_obj = box_of(TypeArg::Invariant(box_of(TypeArg::Covariant(obj))));
    let nested_str = box_of(TypeArg::Invariant(box_of(TypeArg::Invariant(string))));
    assert_eq!(
        jchk.jls_lub(&[nested_ext_obj, nested_str]),
        box_of(TypeArg::Covariant(box_of(TypeArg::Star)))
    );

    // Contravariant containment: `? super Dog` contains `? super Animal` and `Animal`.
    let box_sup_dog = box_of(TypeArg::Contravariant(dog));
    let box_sup_animal = box_of(TypeArg::Contravariant(animal));
    let box_animal = box_of(TypeArg::Invariant(animal));
    let box_cat = box_of(TypeArg::Invariant(cat));
    assert_eq!(jchk.jls_lub(&[box_sup_dog, box_sup_animal]), box_sup_dog);
    assert_eq!(jchk.jls_lub(&[box_sup_animal, box_sup_dog]), box_sup_dog);
    assert_eq!(jchk.jls_lub(&[box_sup_dog, box_animal]), box_sup_dog);
    assert_eq!(jchk.jls_lub(&[box_animal, box_sup_dog]), box_sup_dog);
    // Incomparable `? super Dog` and `Cat` fall back to `?`.
    assert_eq!(jchk.jls_lub(&[box_sup_dog, box_cat]), box_of(TypeArg::Star));

    // Star absorbs every other projection.
    for other in [box_animal, box_of(TypeArg::Covariant(dog)), box_sup_dog] {
        assert_eq!(
            jchk.jls_lub(&[box_of(TypeArg::Star), other]),
            box_of(TypeArg::Star)
        );
        assert_eq!(
            jchk.jls_lub(&[other, box_of(TypeArg::Star)]),
            box_of(TypeArg::Star)
        );
    }

    // Platform nullness preference in `lca`: `Box<String>` vs `Box<String!>` via
    // mutually subtypeable direct operands short-circuits to the supertype; verify
    // both orderings are subtypes of `Box<String!>`.
    let box_str_nn = box_of(TypeArg::Invariant(string));
    let box_str_unk = box_of(TypeArg::Invariant(unknown(db, string)));
    let lub_a = SubtypeChecker::new(db, java_view).jls_lub(&[box_str_nn, box_str_unk]);
    let lub_b = SubtypeChecker::new(db, java_view).jls_lub(&[box_str_unk, box_str_nn]);
    assert!(SubtypeChecker::new(db, java_view).is_subtype(lub_a, box_str_unk));
    assert!(SubtypeChecker::new(db, java_view).is_subtype(lub_b, box_str_unk));

    // Raw parameterization + parameterized -> raw (since `Box<Dog> <: raw Box` strictly).
    let raw_box = applied(db, box_id, &[]);
    assert_eq!(jchk.jls_lub(&[raw_box, box_animal]), raw_box);
    assert_eq!(jchk.jls_lub(&[box_animal, raw_box]), raw_box);

    // Enclosing outer types merge recursively (`Outer<Dog>.Inner` + `Outer<Cat>.Inner`
    // -> `Outer<? extends Animal>.Inner`), while an omitted outer erases the outer.
    let outer_id = id("Outer");
    let inner_id = TypeId::new(
        db,
        DeclOrigin::Source(java_file),
        FqName::from_segments("", &["Outer", "Inner"]),
    );
    let inner_dog = applied_outer(
        db,
        inner_id,
        &[],
        applied(db, outer_id, &[TypeArg::Invariant(dog)]),
    );
    let inner_cat = applied_outer(
        db,
        inner_id,
        &[],
        applied(db, outer_id, &[TypeArg::Invariant(cat)]),
    );
    let inner_animal = applied_outer(
        db,
        inner_id,
        &[],
        applied(db, outer_id, &[TypeArg::Covariant(animal)]),
    );
    let inner_no_outer = applied(db, inner_id, &[]);
    assert_eq!(jchk.jls_lub(&[inner_dog, inner_cat]), inner_animal);
    assert_eq!(jchk.jls_lub(&[inner_cat, inner_dog]), inner_animal);
    assert_eq!(jchk.jls_lub(&[inner_dog, inner_no_outer]), inner_no_outer);
    assert_eq!(jchk.jls_lub(&[inner_no_outer, inner_dog]), inner_no_outer);

    // Kotlin declaration-site variance (`out` and `in`) collapses merged projections
    // back to bare `Invariant` args, whereas invariant `MutableBox<T>` keeps `out`.
    let k_animal = applied(db, id("KAnimal"), &[]);
    let k_dog = applied(db, id("KDog"), &[]);
    let k_cat = applied(db, id("KCat"), &[]);
    let mut kchk = SubtypeChecker::new(db, kt_view);
    assert_eq!(
        kchk.common_supertype(
            applied(db, id("Producer"), &[TypeArg::Invariant(k_dog)]),
            applied(db, id("Producer"), &[TypeArg::Invariant(k_cat)]),
        ),
        applied(db, id("Producer"), &[TypeArg::Invariant(k_animal)])
    );
    assert_eq!(
        kchk.common_supertype(
            applied(db, id("Consumer"), &[TypeArg::Invariant(k_animal)]),
            applied(db, id("Consumer"), &[TypeArg::Invariant(k_dog)]),
        ),
        applied(db, id("Consumer"), &[TypeArg::Invariant(k_dog)])
    );
    assert_eq!(
        kchk.common_supertype(
            applied(db, id("MutableBox"), &[TypeArg::Invariant(k_dog)]),
            applied(db, id("MutableBox"), &[TypeArg::Invariant(k_cat)]),
        ),
        applied(db, id("MutableBox"), &[TypeArg::Covariant(k_animal)])
    );
}

// ── LUB: recursive F-bounds, MAX_MERGE_DEPTH, TypeParams, Captures ────

#[test]
fn jls_lub_recursive_f_bounds_and_growing_hierarchy_termination() {
    let mut db = TestDb::new();
    db.add_java(
        "package java.lang;\n\
         public class Object {}\n\
         public abstract class Number {}\n\
         public interface Comparable<T> {}\n\
         public final class Integer extends Number implements Comparable<Integer> {}\n\
         public final class Double extends Number implements Comparable<Double> {}",
    );
    let (_, java_file) = db.add_java(
        "interface I<X> {}\n\
         class GrowA<T> implements I<GrowA<GrowA<T>>> {}\n\
         class GrowB<T> implements I<GrowB<GrowB<T>>> {}\n\
         class Seed {}",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let java_id = |name: &str| resolve_type_id_in_view(db, view, "java.lang", name).unwrap();
    let ws_id = |name: &str| workspace_type_index(db).lookup("", name)[0];

    let number = applied(db, java_id("Number"), &[]);
    let comparable_id = java_id("Comparable");
    let integer = applied(db, java_id("Integer"), &[]);
    let double = applied(db, java_id("Double"), &[]);

    // `lub(Integer, Double)` = `Number & Comparable<? extends Number & Comparable<?>>`.
    let inner = Type::new(
        db,
        TypeKind::Intersection(Box::new([
            number,
            applied(db, comparable_id, &[TypeArg::Star]),
        ])),
        Nullability::NotNull,
    );
    let expected = Type::new(
        db,
        TypeKind::Intersection(Box::new([
            number,
            applied(db, comparable_id, &[TypeArg::Covariant(inner)]),
        ])),
        Nullability::NotNull,
    );
    let ab = SubtypeChecker::new(db, view).jls_lub(&[integer, double]);
    let ba = SubtypeChecker::new(db, view).jls_lub(&[double, integer]);
    assert_eq!(ab, expected, "lub(Integer, Double) = {ab:?}");
    assert_eq!(ba, expected, "lub(Double, Integer) = {ba:?}");

    // Growing non-repeating hierarchy (`GrowA<Seed>` vs `GrowB<Seed>`) must
    // terminate via `MAX_MERGE_DEPTH` without stack overflow and yield `I<...>`.
    let seed = applied(db, ws_id("Seed"), &[]);
    let ga = applied(db, ws_id("GrowA"), &[TypeArg::Invariant(seed)]);
    let gb = applied(db, ws_id("GrowB"), &[TypeArg::Invariant(seed)]);
    let growing_ab = SubtypeChecker::new(db, view).jls_lub(&[ga, gb]);
    let growing_ba = SubtypeChecker::new(db, view).jls_lub(&[gb, ga]);
    assert_eq!(growing_ab, growing_ba);
    let i_id = ws_id("I");
    assert!(
        matches!(growing_ab.kind(db), TypeKind::Applied { base, args, .. } if *base == i_id && args.len() == 1),
        "expected I<...>, got {growing_ab:?}"
    );
}

#[test]
fn jls_lub_type_params_captures_intersections_and_edge_cases() {
    let mut db = TestDb::new();
    db.add_java("package java.io; public interface Serializable {}");
    db.add_java("package java.lang; public class Object {} public class String {}");
    let (_, java_file) = db.add_java(
        "interface A {}\n\
         interface B {}\n\
         interface C {}\n\
         class Animal {}\n\
         class Dog extends Animal {}\n\
         class Cat extends Animal {}\n\
         class Box<T> {}\n\
         class Chain<T, U extends T, V extends T> {}\n\
         class MultiBound<X extends A & B, Y extends A & B> {}\n\
         class UnrelatedVars<P extends Animal, Q extends Animal> {}",
    );
    let (_, kt_file) = db.add_kotlin("class UserSer : java.io.Serializable");
    db.seal_workspace();
    let db = db.db();
    let java_view = ClassViewKey::of_file(db, java_file);
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let id = |name: &str| workspace_type_index(db).lookup("", name)[0];

    let a = applied(db, id("A"), &[]);
    let b = applied(db, id("B"), &[]);
    let c = applied(db, id("C"), &[]);
    let animal = applied(db, id("Animal"), &[]);
    let dog = applied(db, id("Dog"), &[]);
    let cat = applied(db, id("Cat"), &[]);
    let string = applied(
        db,
        resolve_type_id_in_view(db, java_view, "java.lang", "String").unwrap(),
        &[],
    );
    let box_id = id("Box");
    let mut jchk = SubtypeChecker::new(db, java_view);

    // 0 operands -> Error; 1 operand -> itself; transparent-only operands follow
    // deterministic priority: nullable bottom > non-null bottom > infer_var > error.
    let err = Type::new_error(db);
    let never = Type::new_never(db, Nullability::NotNull);
    let never_null = Type::new_never(db, Nullability::Nullable);
    let iv = infer_var(db, 4);
    assert_eq!(jchk.jls_lub(&[]), err);
    assert_eq!(jchk.jls_lub(&[dog]), dog);
    assert_eq!(jchk.jls_lub(&[err, never]), never);
    assert_eq!(jchk.jls_lub(&[never, err]), never);
    assert_eq!(jchk.jls_lub(&[never, never_null, err]), never_null);
    assert_eq!(jchk.jls_lub(&[never_null, never, iv]), never_null);
    assert_eq!(jchk.jls_lub(&[err, iv]), iv);
    assert_eq!(jchk.jls_lub(&[iv, err]), iv);

    // Shared type-variable chain: `U extends T` and `V extends T` -> `T`
    // (preserving nullable if either operand is nullable).
    let chain_id = id("Chain");
    let tp = |owner, index| {
        Type::new(
            db,
            TypeKind::TypeParam { owner, index },
            Nullability::NotNull,
        )
    };
    let (t, u, v) = (tp(chain_id, 0), tp(chain_id, 1), tp(chain_id, 2));
    assert_eq!(jchk.jls_lub(&[u, v]), t);
    assert_eq!(jchk.jls_lub(&[v, u]), t);
    assert_eq!(jchk.jls_lub(&[nullable(db, u), v]), nullable(db, t));

    // Two captures with upper bound `T` join at `T`.
    let cap_t1 = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: t,
            lower: None,
            site: CaptureSite::Expression(10),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let cap_t2 = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: t,
            lower: None,
            site: CaptureSite::Expression(11),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    assert_eq!(jchk.jls_lub(&[cap_t1, cap_t2]), t);
    assert_eq!(
        jchk.jls_lub(&[cap_t1, nullable(db, cap_t2)]),
        nullable(db, t)
    );

    // Distinct captures with common lower bound `? super String` keep `? super String`
    // inside `Box<CAP1>` and `Box<CAP2>`.
    let cap_sup1 = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: top_class(db, java_view),
            lower: Some(string),
            site: CaptureSite::Expression(20),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let cap_sup2 = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: top_class(db, java_view),
            lower: Some(string),
            site: CaptureSite::Expression(21),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    assert_eq!(
        jchk.jls_lub(&[
            applied(db, box_id, &[TypeArg::Invariant(cap_sup1)]),
            applied(db, box_id, &[TypeArg::Invariant(cap_sup2)]),
        ]),
        applied(db, box_id, &[TypeArg::Contravariant(string)])
    );

    // Distinct captures with upper bounds `Dog` and `Cat` merge to `Box<? extends Animal>`.
    let cap_dog = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: dog,
            lower: None,
            site: CaptureSite::Expression(22),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let cap_cat = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: cat,
            lower: None,
            site: CaptureSite::Expression(23),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    assert_eq!(
        jchk.jls_lub(&[
            applied(db, box_id, &[TypeArg::Invariant(cap_dog)]),
            applied(db, box_id, &[TypeArg::Invariant(cap_cat)]),
        ]),
        applied(db, box_id, &[TypeArg::Covariant(animal)])
    );

    // Multi-bounded unrelated type parameters (`X extends A & B`, `Y extends A & B`) -> `A & B`.
    let mb_id = id("MultiBound");
    let (x, y) = (tp(mb_id, 0), tp(mb_id, 1));
    let expected_ab = Type::new(
        db,
        TypeKind::Intersection(Box::new([a, b])),
        Nullability::NotNull,
    );
    assert_eq!(
        jchk.jls_lub(&[x, y]).with_nullability_stripped(db),
        expected_ab.with_nullability_stripped(db)
    );
    assert_eq!(
        jchk.jls_lub(&[y, x]).with_nullability_stripped(db),
        expected_ab.with_nullability_stripped(db)
    );

    // Unrelated type parameters sharing bound `Animal` -> `Animal`.
    let uv_id = id("UnrelatedVars");
    assert_eq!(
        jchk.jls_lub(&[tp(uv_id, 0), tp(uv_id, 1)])
            .with_nullability_stripped(db),
        animal.with_nullability_stripped(db)
    );

    // Intersections as operands: `(A & B)` and `(B & C)` -> `B`.
    let ab = Type::new(
        db,
        TypeKind::Intersection(Box::new([a, b])),
        Nullability::NotNull,
    );
    let bc = Type::new(
        db,
        TypeKind::Intersection(Box::new([b, c])),
        Nullability::NotNull,
    );
    assert_eq!(jchk.jls_lub(&[ab, bc]), b);
    assert_eq!(jchk.jls_lub(&[bc, ab]), b);

    // Kotlin JVM view injects `java.io.Serializable` for `kotlin.String` in `jls_lub`.
    let kt_string = builtin(db, kt_view, "String");
    let user_ser = applied(db, id("UserSer"), &[]);
    let java_ser = applied(
        db,
        resolve_type_id_in_view(db, kt_view, "java.io", "Serializable").unwrap(),
        &[],
    );
    let mut kchk = SubtypeChecker::new(db, kt_view);
    assert_eq!(kchk.jls_lub(&[kt_string, user_ser]), java_ser);
    assert_eq!(kchk.jls_lub(&[user_ser, kt_string]), java_ser);

    // Memo caches top-level operand sets independently of order, duplicates, and transparents.
    let mut memo_chk = SubtypeChecker::new(db, java_view);
    assert!(memo_chk.lub_memo.is_empty());
    let first = memo_chk.jls_lub(&[dog, cat]);
    assert_eq!(first, animal);
    assert_eq!(memo_chk.lub_memo.len(), 1);
    assert_eq!(memo_chk.jls_lub(&[cat, dog, err, never, cat]), animal);
    assert_eq!(memo_chk.lub_memo.len(), 1);
    assert_eq!(
        memo_chk.jls_lub(&[dog, cat, never_null]),
        nullable(db, animal)
    );
    assert_eq!(memo_chk.lub_memo.len(), 1);
    let _ = memo_chk.jls_lub(&[ab, bc]);
    assert_eq!(memo_chk.lub_memo.len(), 2);
}
