// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn rule_8b_captured_types_and_intersections() {
    let mut db = new_db();
    let (_, java_file) = db.add_java(
        "class Animal {}\n\
         class Dog extends Animal {}\n\
         interface A {}\n\
         interface B {}\n\
         class Box<T> {}",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let id = |name: &str| workspace_type_index(db).lookup("", name)[0];
    let animal = applied_ty(db, id("Animal"), &[]);
    let dog = applied_ty(db, id("Dog"), &[]);
    let a = applied_ty(db, id("A"), &[]);
    let b = applied_ty(db, id("B"), &[]);
    let box_id = id("Box");
    let ab = Type::new(
        db,
        TypeKind::Intersection(Box::new([a, b])),
        Nullability::NotNull,
    );

    let cap_ext_dog = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: dog,
            lower: None,
            site: CaptureSite::Expression(0),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let cap_sup_animal = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: object_ty(db),
            lower: Some(animal),
            site: CaptureSite::Expression(1),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let cap_sup_dog = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: object_ty(db),
            lower: Some(dog),
            site: CaptureSite::Expression(2),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let cap_ext_ab = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: ab,
            lower: None,
            site: CaptureSite::Expression(3),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );

    let mut chk = SubtypeChecker::new(db, view);
    // Upper bound direction.
    assert!(chk.is_subtype(cap_ext_dog, dog));
    assert!(chk.is_subtype(cap_ext_dog, animal));
    assert!(!chk.is_subtype(dog, cap_ext_dog));

    // Lower bound direction.
    assert!(chk.is_subtype(dog, cap_sup_animal));
    assert!(chk.is_subtype(animal, cap_sup_animal));
    assert!(!chk.is_subtype(animal, cap_sup_dog));

    // Capture-to-capture via upper <: lower.
    assert!(chk.is_subtype(cap_ext_dog, cap_sup_animal));
    assert!(chk.is_subtype(cap_ext_dog, cap_sup_dog));
    assert!(!chk.is_subtype(cap_sup_animal, cap_ext_dog));

    // Capture <: Intersection and Intersection <: Capture.
    assert!(chk.is_subtype(cap_ext_ab, ab));
    assert!(chk.is_subtype(cap_ext_ab, a));
    assert!(chk.is_subtype(cap_ext_ab, b));

    let inter_with_cap = Type::new(
        db,
        TypeKind::Intersection(Box::new([cap_ext_dog, a])),
        Nullability::NotNull,
    );
    assert!(chk.is_subtype(inter_with_cap, cap_ext_dog));
    assert!(chk.is_subtype(inter_with_cap, cap_sup_animal));
    assert!(!chk.is_subtype(ab, cap_ext_dog));
}

#[test]
fn rigid_type_params_intersections_and_java_vs_kotlin_function_to_type_param() {
    let mut db = new_db();
    let (_, java_file) = db.add_java(
        "interface A {}\n\
         interface B {}\n\
         interface C {}\n\
         class Pair<T extends A & B, U> {}\n\
         class Box<X> {}",
    );
    let (_, kt_file) = db.add_kotlin("class KtBox<T>");
    db.seal_workspace();
    let db = db.db();
    let java_view = ClassViewKey::of_file(db, java_file);
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let id = |name: &str| workspace_type_index(db).lookup("", name)[0];

    let a = applied_ty(db, id("A"), &[]);
    let b = applied_ty(db, id("B"), &[]);
    let c = applied_ty(db, id("C"), &[]);
    let ab = Type::new(
        db,
        TypeKind::Intersection(Box::new([a, b])),
        Nullability::NotNull,
    );
    let ac = Type::new(
        db,
        TypeKind::Intersection(Box::new([a, c])),
        Nullability::NotNull,
    );

    let pair_id = id("Pair");
    let box_id = id("Box");
    let t_ab = Type::new(
        db,
        TypeKind::TypeParam {
            owner: pair_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let u_unbound = Type::new(
        db,
        TypeKind::TypeParam {
            owner: pair_id,
            index: 1,
        },
        Nullability::NotNull,
    );

    // TypeParam <: Intersection checks every component.
    let mut chk = SubtypeChecker::new(db, java_view);
    assert!(chk.is_subtype(t_ab, ab));
    assert!(!chk.is_subtype(t_ab, ac));

    // Intersection <: Intersection decomposes right-hand side first.
    let ba = Type::new(
        db,
        TypeKind::Intersection(Box::new([b, a])),
        Nullability::NotNull,
    );
    assert!(chk.is_subtype(ab, ba));
    assert!(chk.is_subtype(ba, ab));
    assert!(!chk.is_subtype(ab, ac));

    // Rigid variable rejects arbitrary concrete subtype and distinct rigid variable.
    let rigid_set = FxHashSet::from_iter([pair_id]);
    let mut rigid_chk = SubtypeChecker::with_rigid(db, java_view, rigid_set.clone());
    assert!(!rigid_chk.is_subtype(a, u_unbound));
    assert!(rigid_chk.is_subtype(u_unbound, u_unbound));
    let inter_with_u = Type::new(
        db,
        TypeKind::Intersection(Box::new([u_unbound, a])),
        Nullability::NotNull,
    );
    assert!(rigid_chk.is_subtype(inter_with_u, u_unbound));
    // `with_rigid` (non-distinct) allows `Box<T> <: Box<U>`, whereas `with_distinct_rigid` rejects it.
    let box_t = applied_ty(db, box_id, &[TypeArg::Invariant(t_ab)]);
    let box_u = applied_ty(db, box_id, &[TypeArg::Invariant(u_unbound)]);
    assert!(rigid_chk.is_subtype(box_t, box_u));
    let mut distinct_chk = SubtypeChecker::with_distinct_rigid(db, java_view, rigid_set);
    assert!(!distinct_chk.is_subtype(box_t, box_u));

    // Platform variable `T!` matches its definitely non-null `T & Any` inside invariant position.
    let kt_box_id = id("KtBox");
    let kt_t = Type::new(
        db,
        TypeKind::TypeParam {
            owner: kt_box_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let kt_t_unknown = unknown_ty(kt_t, db);
    let kt_t_dnn = definitely_non_null(db, kt_view, kt_t);
    let mut kt_distinct =
        SubtypeChecker::with_distinct_rigid(db, kt_view, FxHashSet::from_iter([kt_box_id]));
    assert!(kt_distinct.is_subtype(
        applied_ty(db, kt_box_id, &[TypeArg::Invariant(kt_t_dnn)]),
        applied_ty(db, kt_box_id, &[TypeArg::Invariant(kt_t_unknown)]),
    ));
    assert!(kt_distinct.is_subtype(
        applied_ty(db, kt_box_id, &[TypeArg::Invariant(kt_t_unknown)]),
        applied_ty(db, kt_box_id, &[TypeArg::Invariant(kt_t_dnn)]),
    ));

    // Java lambda (`TypeKind::Function`) is NOT a subtype of bare `TypeParam` in Java view,
    // while a Kotlin function type IS a subtype of an unbounded `TypeParam` in Kotlin view.
    let fn_ty = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: unit_ty(db),
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert!(!chk.is_subtype(fn_ty, u_unbound));
    let mut kt_lenient = SubtypeChecker::new(db, kt_view);
    assert!(kt_lenient.is_subtype(fn_ty, kt_t));
}

#[test]
fn flexible_both_sides_warning_enhancement_and_expanding_depth_guard() {
    let mut db = new_db();
    let (_, java_file) = db.add_java(
        "class Animal {}\n\
         class Dog extends Animal {}\n\
         class Cat extends Animal {}\n\
         interface Contra<T> {}\n\
         class Expand<T> implements Contra<Expand<Expand<T>>> {}",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let id = |name: &str| workspace_type_index(db).lookup("", name)[0];

    let animal = applied_ty(db, id("Animal"), &[]);
    let dog = applied_ty(db, id("Dog"), &[]);
    let cat = applied_ty(db, id("Cat"), &[]);

    let flex_dog_animal = Type::new(
        db,
        TypeKind::Flexible {
            lower: dog,
            upper: animal,
        },
        Nullability::Unknown,
    );
    let flex_cat_animal = Type::new(
        db,
        TypeKind::Flexible {
            lower: cat,
            upper: animal,
        },
        Nullability::Unknown,
    );
    let flex_dog_dog = Type::new(
        db,
        TypeKind::Flexible {
            lower: dog,
            upper: dog,
        },
        Nullability::NotNull,
    );

    let mut chk = SubtypeChecker::new(db, view);
    // Flexible(L1, U1) <: Flexible(L2, U2) iff L1 <: U2.
    assert!(chk.is_subtype(flex_dog_animal, flex_cat_animal));
    assert!(chk.is_subtype(flex_cat_animal, flex_dog_animal));
    assert!(chk.is_subtype(flex_dog_animal, flex_dog_dog));
    assert!(!chk.is_subtype(flex_cat_animal, flex_dog_dog));

    // WarningEnhancement preserves base subtyping semantics.
    let enhanced_dog = dog.with_warning_enhancement(
        db,
        nullable_ty(dog, db),
        WarningEnhancementOrigin::JavaAnnotation,
    );
    assert!(chk.is_subtype(enhanced_dog, animal));
    assert!(chk.is_subtype(enhanced_dog, dog));
    assert!(chk.is_subtype(dog, enhanced_dog));
    assert!(!chk.is_subtype(animal, enhanced_dog));

    // Expanding contravariant check terminates via MAX_SUBTYPE_DEPTH without
    // overflowing the stack.
    let expand_id = id("Expand");
    let contra_id = id("Contra");
    let expand_dog = applied_ty(db, expand_id, &[TypeArg::Invariant(dog)]);
    let contra_expand_dog = applied_ty(db, contra_id, &[TypeArg::Contravariant(expand_dog)]);
    let _ = chk.is_subtype(expand_dog, contra_expand_dog);
    assert!(chk.is_subtype(dog, animal));
}

#[test]
fn sam_descriptor_adaptation_and_unbounded_wildcard_parameter() {
    let mut db = new_db();
    db.add_java(
        "package java.lang;\n\
         public class Object {}\n\
         public class Number {}\n\
         public class Integer extends Number {}\n\
         public class String {}\n\
         public interface Comparable<T> {}",
    );
    let (_, java_file) = db.add_java(
        "interface List<E> {}\n\
         interface Unbounded<T> { T call(T x); }\n\
         interface Bounded<M extends Number> { M call(M x); }\n\
         interface SelfBounded<T extends Comparable<T>> { T call(T x); }\n\
         interface PartialBound<T extends List<Missing>> { T call(T x); }\n\
         class Outer<O> { interface InnerSam<I> { O map(I x); } }",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let id = |name: &str| workspace_type_index(db).lookup("", name)[0];
    let java_cls = |name: &str| {
        applied_ty(
            db,
            resolve_type_id_in_view(db, view, "java.lang", name).unwrap(),
            &[],
        )
    };
    let object = java_cls("Object");
    let number = java_cls("Number");
    let integer = java_cls("Integer");
    let string = java_cls("String");
    let list_id = id("List");
    let unbounded_id = id("Unbounded");
    let bounded_id = id("Bounded");
    let self_bounded_id = id("SelfBounded");
    let partial_bound_id = id("PartialBound");
    let outer_id = id("Outer");
    let inner_sam_id = TypeId::new(
        db,
        DeclOrigin::Source(java_file),
        FqName::from_segments("", &["Outer", "InnerSam"]),
    );

    // `unbounded_wildcard_parameter`: concrete bound -> bound; unbounded or
    // type-param-referencing bound -> top class; partial bound preserved.
    assert_eq!(
        unbounded_wildcard_parameter(db, view, unbounded_id, 0),
        object
    );
    assert_eq!(
        unbounded_wildcard_parameter(db, view, bounded_id, 0).with_nullability_stripped(db),
        number.with_nullability_stripped(db)
    );
    assert_eq!(
        unbounded_wildcard_parameter(db, view, self_bounded_id, 0).with_nullability_stripped(db),
        object.with_nullability_stripped(db)
    );
    let partial = unbounded_wildcard_parameter(db, view, partial_bound_id, 0);
    assert!(matches!(
        partial.kind(db),
        TypeKind::Applied { base, args, .. }
            if *base == list_id && matches!(args.as_ref(), [TypeArg::Invariant(e)] if matches!(e.kind(db), TypeKind::Error))
    ));

    // Parameterized adaptation substitutes owner type parameters and enclosing outer.
    let tp_t = Type::new(
        db,
        TypeKind::TypeParam {
            owner: unbounded_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let param_adapt =
        SamDescriptorAdaptation::new(db, view, unbounded_id, &[TypeArg::Invariant(string)], None)
            .unwrap();
    assert!(!param_adapt.is_raw());
    assert_eq!(param_adapt.adapt(db, view, tp_t), string);

    // Star wildcard adaptation substitutes declared bound (`Number`) for `Bounded<?>`.
    let tp_m = Type::new(
        db,
        TypeKind::TypeParam {
            owner: bounded_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let star_adapt =
        SamDescriptorAdaptation::new(db, view, bounded_id, &[TypeArg::Star], None).unwrap();
    assert!(!star_adapt.is_raw());
    assert_eq!(
        star_adapt
            .adapt(db, view, tp_m)
            .with_nullability_stripped(db),
        number.with_nullability_stripped(db)
    );

    // Enclosing outer adaptation on `Outer<String>.InnerSam<Integer>`.
    let outer_str = applied_ty(db, outer_id, &[TypeArg::Invariant(string)]);
    let tp_o = Type::new(
        db,
        TypeKind::TypeParam {
            owner: outer_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let tp_i = Type::new(
        db,
        TypeKind::TypeParam {
            owner: inner_sam_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let inner_adapt = SamDescriptorAdaptation::new(
        db,
        view,
        inner_sam_id,
        &[TypeArg::Invariant(integer)],
        Some(outer_str),
    )
    .unwrap();
    assert!(!inner_adapt.is_raw());
    assert_eq!(inner_adapt.adapt(db, view, tp_o), string);
    assert_eq!(inner_adapt.adapt(db, view, tp_i), integer);

    // Raw adaptation erases Applied args, Arrays, TypeParams, Captures, Intersections, and Flexibles.
    let raw_adapt = SamDescriptorAdaptation::new(db, view, bounded_id, &[], None).unwrap();
    assert!(raw_adapt.is_raw());
    assert_eq!(raw_adapt.adapt(db, view, tp_m), number);
    assert_eq!(raw_adapt.adapt(db, view, tp_t), object);
    let list_of_m = applied_ty(db, list_id, &[TypeArg::Invariant(tp_m)]);
    assert_eq!(
        raw_adapt.adapt(db, view, list_of_m),
        applied_ty(db, list_id, &[])
    );
    let arr_of_m = Type::new(db, TypeKind::Array(tp_m), Nullability::NotNull);
    assert_eq!(
        raw_adapt.adapt(db, view, arr_of_m),
        Type::new(db, TypeKind::Array(number), Nullability::NotNull)
    );
    let inter = Type::new(
        db,
        TypeKind::Intersection(Box::new([list_of_m, string])),
        Nullability::NotNull,
    );
    assert_eq!(
        raw_adapt.adapt(db, view, inter),
        applied_ty(db, list_id, &[])
    );
    let cap = Type::new(
        db,
        TypeKind::Captured {
            owner: list_id,
            index: 0,
            upper: list_of_m,
            lower: None,
            site: CaptureSite::Expression(0),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    assert_eq!(raw_adapt.adapt(db, view, cap), applied_ty(db, list_id, &[]));
    let flex = Type::new(
        db,
        TypeKind::Flexible {
            lower: list_of_m,
            upper: nullable_ty(list_of_m, db),
        },
        Nullability::Unknown,
    );
    assert_eq!(
        raw_adapt.adapt(db, view, flex),
        applied_ty(db, list_id, &[])
    );
    assert_eq!(raw_adapt.adapt(db, view, int_ty(db)), int_ty(db));
}
