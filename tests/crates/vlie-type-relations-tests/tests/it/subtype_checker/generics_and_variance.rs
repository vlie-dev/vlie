// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn least_containing_argument_of_a_mutually_bounded_capture_names_whole_captures() {
    let (db, file) = mutual_db();
    let db = db.db();
    let one = MutualCaptures::at(db, file, CaptureSite::Expression(0));
    let other = MutualCaptures::at(db, file, CaptureSite::Expression(1));
    let upper = one.applied(
        "Shape",
        [TypeArg::Invariant(one.s), TypeArg::Invariant(one.p)],
    );
    let bounded = one.applied("Box", [TypeArg::Covariant(upper)]);
    let captured = one.applied("Box", [TypeArg::Invariant(one.s)]);
    let mut checker = SubtypeChecker::new(db, one.view);
    assert_eq!(checker.jls_lub(&[captured, bounded]), bounded);
    // Two captures of one wildcard share no more than wildcards, and no
    // placeholder of either is left behind.
    let lub = checker.jls_lub(&[captured, one.applied("Box", [TypeArg::Invariant(other.s)])]);
    assert!(!lub.mentions_type_param_where(db, &|_, _| true), "{lub:?}");
    assert!(
        matches!(lub.kind(db), TypeKind::Applied { args, .. } if matches!(args[..], [TypeArg::Covariant(_)])),
        "{lub:?}"
    );
}

#[test]
fn star_within_upper_bound_checks_every_intersection_component() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "interface I1
         interface I2
         class OpenBox<E>
         class OneBound<E : I1>
         class BothBounds<E> where E : I1, E : I2",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let lookup = |name: &str| {
        workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let i1 = applied_ty(db, lookup("I1"), &[]);
    let i2 = applied_ty(db, lookup("I2"), &[]);
    let both = Type::new(
        db,
        TypeKind::Intersection(Box::new([i1, i2])),
        Nullability::NotNull,
    );
    let open_box = lookup("OpenBox");
    let one_bound = lookup("OneBound");
    let both_bounds = lookup("BothBounds");

    let mut chk = SubtypeChecker::new(db, view);
    assert!(
        !chk.star_within_upper_bound(open_box, 0, both),
        "unbounded star does not satisfy I1 & I2"
    );
    assert!(
        !chk.star_within_upper_bound(one_bound, 0, both),
        "single-bound star (I1) does not satisfy I1 & I2"
    );
    assert!(
        chk.star_within_upper_bound(both_bounds, 0, both),
        "multi-bound star (I1, I2) satisfies I1 & I2"
    );
    assert!(
        chk.star_within_upper_bound(one_bound, 0, i1),
        "single-bound star (I1) satisfies I1"
    );
}

#[test]
fn kotlin_captured_intersection_nullability_respects_all_nullable_vs_mixed() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "interface I1
         interface I2
         class Box<E>",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let lookup = |name: &str| {
        workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let i1 = applied_ty(db, lookup("I1"), &[]);
    let i2 = applied_ty(db, lookup("I2"), &[]);
    let i1_n = Type::new(db, i1.kind(db).clone(), Nullability::Nullable);
    let i2_n = Type::new(db, i2.kind(db).clone(), Nullability::Nullable);
    let any = builtin(db, view, "Any");
    let any_n = Type::new(db, any.kind(db).clone(), Nullability::Nullable);
    let box_id = lookup("Box");

    let all_null = Type::new(
        db,
        TypeKind::Intersection(Box::new([i1_n, i2_n])),
        Nullability::Nullable,
    );
    let mixed = Type::new(
        db,
        TypeKind::Intersection(Box::new([i1_n, i2])),
        Nullability::NotNull,
    );
    let cap_all_null = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: all_null,
            lower: None,
            site: CaptureSite::Argument(0),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let cap_mixed = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: mixed,
            lower: None,
            site: CaptureSite::Argument(1),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );

    assert!(holds_null(db, view, all_null));
    assert!(holds_null(db, view, cap_all_null));
    assert!(!holds_null(db, view, mixed));
    assert!(!holds_null(db, view, cap_mixed));

    let mut chk = SubtypeChecker::new(db, view);
    assert!(!chk.is_subtype(cap_all_null, any));
    assert!(chk.is_subtype(cap_all_null, any_n));
    assert!(!chk.is_subtype(all_null, i1));
    assert!(chk.is_subtype(all_null, i1_n));
    assert!(chk.is_subtype(cap_mixed, any));
    assert!(chk.is_subtype(mixed, i1));
    assert!(chk.is_subtype(mixed, i2));

    let string_ty = builtin(db, view, "String");
    let string_n = Type::new(db, string_ty.kind(db).clone(), Nullability::Nullable);
    let kt_int_ty = builtin(db, view, "Int");
    let cap_string_n = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: string_n,
            lower: None,
            site: CaptureSite::Argument(2),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let dnn_cap = definitely_non_null(db, view, cap_string_n);
    assert!(!holds_null(db, view, dnn_cap));
    assert!(chk.is_subtype(dnn_cap, any));
    assert!(chk.is_subtype(dnn_cap, string_ty));
    assert!(!chk.is_subtype(dnn_cap, kt_int_ty));
}

#[test]
fn common_supertype_is_commutative_and_merges_distinct_applied_ancestors() {
    let mut db = new_db();
    let (_, java_file) = db.add_java(
        r#"
        class Animal {}
        class Dog extends Animal {}
        class Cat extends Animal {}
        interface MyIterable<E> {}
        interface MyCollection<E> extends MyIterable<E> {}
        interface MyQueue<E> extends MyCollection<E> {}
        interface MyList<E> extends MyCollection<E> {}
        interface Marker {}
        class QueueImpl<E> implements MyQueue<E>, Marker {}
        class ListImpl<E> implements MyList<E>, Marker {}
        "#,
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let index = workspace_type_index(db);
    let id = |name: &str| index.lookup("", name).first().copied().unwrap();
    let class = |name: &str| applied_ty(db, id(name), &[]);
    let of =
        |generic: &str, arg: &str| applied_ty(db, id(generic), &[TypeArg::Invariant(class(arg))]);

    let q_dog = of("QueueImpl", "Dog");
    let l_cat = of("ListImpl", "Cat");
    let ab = SubtypeChecker::new(db, view).common_supertype(q_dog, l_cat);
    let ba = SubtypeChecker::new(db, view).common_supertype(l_cat, q_dog);
    assert_eq!(ab, ba, "common_supertype must be commutative");

    let expected = Type::new(
        db,
        TypeKind::Intersection(Box::new([
            applied_ty(db, id("Marker"), &[]),
            applied_ty(
                db,
                id("MyCollection"),
                &[TypeArg::Covariant(class("Animal"))],
            ),
        ])),
        Nullability::NotNull,
    );
    assert_eq!(
        ab, expected,
        "distinct Applied bases must merge shared generic ancestors' arguments"
    );

    let q_dog2 = of("QueueImpl", "Dog");
    let l_dog = of("ListImpl", "Dog");
    assert_eq!(
        SubtypeChecker::new(db, view).common_supertype(q_dog2, l_dog),
        SubtypeChecker::new(db, view).common_supertype(l_dog, q_dog2),
        "identical arguments on distinct Applied bases must stay commutative"
    );
}

#[test]
fn common_supertype_nested_rigid_projections_null_literal_and_mixed_fallback() {
    let mut db = new_db();
    let (_, kt_file) = db.add_kotlin(
        r#"
        open class Animal
        class Dog : Animal()
        class Cat : Animal()
        class Box<T>
        class Holder<T, U>
        "#,
    );
    db.seal_workspace();
    let db = db.db();
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let index = workspace_type_index(db);
    let id = |name: &str| index.lookup("", name).first().copied().unwrap();
    let class = |name: &str| applied_ty(db, id(name), &[]);

    let kt_any_nullable = nullable_ty(top_class(db, kt_view), db);
    let holder = id("Holder");
    let box_id = id("Box");
    let t = Type::new(
        db,
        TypeKind::TypeParam {
            owner: holder,
            index: 0,
        },
        Nullability::NotNull,
    );
    let u = Type::new(
        db,
        TypeKind::TypeParam {
            owner: holder,
            index: 1,
        },
        Nullability::NotNull,
    );

    let box_out_t = applied_ty(db, box_id, &[TypeArg::Covariant(t)]);
    let box_out_u = applied_ty(db, box_id, &[TypeArg::Covariant(u)]);
    let ab = SubtypeChecker::new(db, kt_view).common_supertype(box_out_t, box_out_u);
    let ba = SubtypeChecker::new(db, kt_view).common_supertype(box_out_u, box_out_t);
    let expected_box = applied_ty(db, box_id, &[TypeArg::Covariant(kt_any_nullable)]);
    assert_eq!(ab, expected_box);
    assert_eq!(ba, expected_box);

    let lit = Type::new(
        db,
        TypeKind::IntegerLiteral(IntegerConstant {
            value: Some(1),
            unsigned: false,
        }),
        Nullability::NotNull,
    );
    let int_nullable = nullable_ty(value_type(db, kt_view, PrimitiveType::Int), db);
    assert_eq!(
        SubtypeChecker::new(db, kt_view).common_supertype(never_nullable(db), lit),
        int_nullable
    );
    assert_eq!(
        SubtypeChecker::new(db, kt_view).common_supertype(lit, never_nullable(db)),
        int_nullable
    );

    assert_eq!(
        SubtypeChecker::new(db, kt_view).common_supertype(lit, t),
        kt_any_nullable
    );
    assert_eq!(
        SubtypeChecker::new(db, kt_view).common_supertype(t, lit),
        kt_any_nullable
    );

    assert_eq!(
        SubtypeChecker::new(db, kt_view).common_supertype(t, unit_ty(db)),
        kt_any_nullable
    );
    assert_eq!(
        SubtypeChecker::new(db, kt_view).common_supertype(unit_ty(db), t),
        kt_any_nullable
    );

    let fn_dog = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([int_ty(db)]),
            ret: class("Dog"),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let fn_cat = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([int_ty(db)]),
            ret: class("Cat"),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let fn_animal = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([int_ty(db)]),
            ret: class("Animal"),
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        SubtypeChecker::new(db, kt_view).common_supertype(fn_dog, fn_cat),
        fn_animal
    );
    assert_eq!(
        SubtypeChecker::new(db, kt_view).common_supertype(fn_cat, fn_dog),
        fn_animal
    );
}

#[test]
fn functional_shape_cyclic_interface_hierarchy_is_unknown() {
    let mut db = new_db();
    let (_, java_file) = db.add_java(
        r#"
        interface A extends B { void f(); }
        interface B extends A {}
        "#,
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let index = workspace_type_index(db);
    let a = index.lookup("", "A").first().copied().unwrap();
    assert_eq!(functional_shape(db, view, a, SamRule::Java), None);
    assert_eq!(
        functional::sam_target(db, view, a, SamRule::Java),
        functional::SamTarget::Unknown
    );
}

#[test]
fn kotlin_view_function_type_does_not_sam_convert_to_mismatched_function_class() {
    let mut db = new_db();
    let (_, kt_file) = db.add_kotlin("class Probe");
    db.seal_workspace();
    let db = db.db();
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let fn1 = kotlin_builtin_type_id_in_view(db, kt_view, "Function1")
        .expect("Function1 builtin resolves");
    let string_ty = applied_ty(
        db,
        kotlin_builtin_type_id_in_view(db, kt_view, "String").unwrap(),
        &[],
    );
    let int_kt = applied_ty(
        db,
        kotlin_builtin_type_id_in_view(db, kt_view, "Int").unwrap(),
        &[],
    );
    let src = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([string_ty]),
            ret: int_kt,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let target = applied_ty(
        db,
        fn1,
        &[TypeArg::Invariant(int_kt), TypeArg::Invariant(string_ty)],
    );
    let mut chk = SubtypeChecker::new(db, kt_view);
    assert!(!chk.is_assignable(src, target));
}

#[test]
fn common_supertype_kotlin_rules_tops_no_widening_and_rigid_type_variables() {
    let mut db = new_db();
    let (_, kt_file) = db.add_kotlin(
        r#"
        open class Animal
        class Dog : Animal()
        class Alpha
        class Beta
        class Box<T, U, V : Any, W : Animal, Z : T>
        class Holder<out T>
        "#,
    );
    let (_, java_file) = db.add_java("class JavaProbe {}");
    db.seal_workspace();
    let db = db.db();
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let java_view = ClassViewKey::of_file(db, java_file);
    let index = workspace_type_index(db);
    let id = |name: &str| index.lookup("", name).first().copied().unwrap();
    let class = |name: &str| applied_ty(db, id(name), &[]);

    let kt_any = top_class(db, kt_view);
    let kt_any_nullable = nullable_ty(kt_any, db);
    let alpha = class("Alpha");
    let beta = class("Beta");
    let alpha_nullable = nullable_ty(alpha, db);

    let mut kt_chk = SubtypeChecker::new(db, kt_view);
    assert_eq!(kt_chk.common_supertype(alpha, beta), kt_any);
    assert_eq!(kt_chk.common_supertype(beta, alpha), kt_any);
    assert_eq!(
        kt_chk.common_supertype(alpha_nullable, beta),
        kt_any_nullable
    );
    assert_eq!(
        kt_chk.common_supertype(beta, alpha_nullable),
        kt_any_nullable
    );
    assert_eq!(
        kt_chk.common_supertype(never_nullable(db), alpha),
        alpha_nullable
    );
    assert_eq!(
        kt_chk.common_supertype(alpha, never_nullable(db)),
        alpha_nullable
    );

    let holder = |element| applied_ty(db, id("Holder"), &[TypeArg::Invariant(element)]);
    let nothing = kotlin_builtin_type_id_in_view(db, kt_view, "Nothing").unwrap();
    for bottom in [
        never_nullable(db),
        nullable_ty(applied_ty(db, nothing, &[]), db),
    ] {
        assert!(!kt_chk.is_subtype(holder(alpha), holder(bottom)));
        for (a, b) in [(alpha, bottom), (bottom, alpha)] {
            assert_eq!(
                kt_chk.common_supertype(holder(a), holder(b)),
                holder(alpha_nullable),
                "{bottom:?}"
            );
        }
    }

    let long_prim = Type::new_primitive(db, PrimitiveType::Long);
    assert_ne!(kt_chk.common_supertype(int_ty(db), long_prim), long_prim);
    assert_eq!(kt_chk.common_supertype(int_ty(db), long_prim), kt_any);
    let mut java_chk = SubtypeChecker::new(db, java_view);
    assert_eq!(java_chk.common_supertype(int_ty(db), long_prim), long_prim);
    let java_obj = top_class(db, java_view);
    assert_eq!(java_chk.common_supertype(alpha, beta), java_obj);

    let box_id = id("Box");
    let tp = |idx: u16| {
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: box_id,
                index: idx,
            },
            Nullability::NotNull,
        )
    };
    let (t, u, v, w, z) = (tp(0), tp(1), tp(2), tp(3), tp(4));
    assert_eq!(kt_chk.common_supertype(t, alpha), kt_any_nullable);
    assert_eq!(kt_chk.common_supertype(alpha, t), kt_any_nullable);
    assert_eq!(kt_chk.common_supertype(t, u), kt_any_nullable);
    assert_eq!(kt_chk.common_supertype(u, t), kt_any_nullable);
    assert_eq!(kt_chk.common_supertype(v, alpha), kt_any);
    assert_eq!(kt_chk.common_supertype(alpha, v), kt_any);
    assert_eq!(kt_chk.common_supertype(w, class("Dog")), class("Animal"));
    assert_eq!(kt_chk.common_supertype(class("Dog"), w), class("Animal"));
    assert_eq!(kt_chk.common_supertype(t, z), t);
    assert_eq!(kt_chk.common_supertype(z, t), t);
    assert_eq!(
        kt_chk.common_supertype(nullable_ty(t, db), z),
        nullable_ty(t, db)
    );
    assert_eq!(
        kt_chk.common_supertype(z, nullable_ty(t, db)),
        nullable_ty(t, db)
    );
}

#[test]
fn jls_lub_never_attaches_nullable_to_error_and_is_order_independent() {
    let db = new_db();
    let db = db.db();
    let err = error_ty(db);
    let null_never = never_nullable(db);
    let nothing = applied_ty(db, make_type_id(db, "kotlin", "Nothing"), &[]);
    let null_nothing = nullable_ty(nothing, db);

    for bottom in [null_never, null_nothing] {
        let ab = SubtypeChecker::new(db, ClassViewKey::POOL).jls_lub(&[err, bottom]);
        let ba = SubtypeChecker::new(db, ClassViewKey::POOL).jls_lub(&[bottom, err]);
        assert_eq!(ab, bottom);
        assert_eq!(ba, bottom);
        assert_ne!(ab.kind(db), &TypeKind::Error);
    }
    let only_err = SubtypeChecker::new(db, ClassViewKey::POOL).jls_lub(&[err, err]);
    assert_eq!(only_err, err);
    assert_eq!(only_err.nullability(db), Nullability::NotNull);
}

#[test]
fn star_within_upper_bound_expands_alias_flexible_and_rejects_non_class_targets() {
    let mut db = new_db();
    let (file, kt_file) = db.add_kotlin(
        "class OpenBox<E>\n\
         class FnBox<F : () -> Unit>\n\
         typealias StrAlias = String",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let lookup = |name: &str| {
        workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let open_box = lookup("OpenBox");
    let fn_box = lookup("FnBox");
    let string = builtin(db, view, "String");
    let unit = unit_type(db, view);
    let fn_unit = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: unit,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let imports = file_import_map(db, file);
    let alias_string =
        resolve_type_ref_impl(db, &imports, &TypeRef::named([], Name::new("StrAlias")));
    assert_eq!(alias_string, string);
    let flex_string = Type::new(
        db,
        TypeKind::Flexible {
            lower: string,
            upper: nullable_ty(string, db),
        },
        Nullability::NotNull,
    );
    let arr_string = Type::new(db, TypeKind::Array(string), Nullability::NotNull);

    let mut chk = SubtypeChecker::new(db, view);
    assert!(!chk.star_within_upper_bound(open_box, 0, alias_string));
    assert!(!chk.star_within_upper_bound(open_box, 0, flex_string));
    assert!(!chk.star_within_upper_bound(open_box, 0, arr_string));
    assert!(!chk.star_within_upper_bound(open_box, 0, fn_unit));
    assert!(!chk.star_within_upper_bound(open_box, 0, int_ty(db)));
    assert!(!chk.star_within_upper_bound(open_box, 0, unit_ty(db)));
    assert!(chk.star_within_upper_bound(fn_box, 0, fn_unit));
}

#[test]
fn contravariant_vs_covariant_requires_nullable_kotlin_any() {
    let mut db = new_db();
    let (_, kt_file) = db.add_kotlin("class Box<T>\nclass NonNullBox<T : Any>");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let lookup = |name: &str| {
        workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let box_id = lookup("Box");
    let non_null_box_id = lookup("NonNullBox");
    let string = builtin(db, view, "String");
    let any = builtin(db, view, "Any");
    let any_nullable = nullable_ty(any, db);

    let mut chk = SubtypeChecker::new(db, view);
    let in_str = applied_ty(db, box_id, &[TypeArg::Contravariant(string)]);
    let out_any = applied_ty(db, box_id, &[TypeArg::Covariant(any)]);
    let out_any_n = applied_ty(db, box_id, &[TypeArg::Covariant(any_nullable)]);
    assert!(!chk.is_subtype(in_str, out_any));
    assert!(chk.is_subtype(in_str, out_any_n));

    let nn_in_str = applied_ty(db, non_null_box_id, &[TypeArg::Contravariant(string)]);
    let nn_out_any = applied_ty(db, non_null_box_id, &[TypeArg::Covariant(any)]);
    assert!(chk.is_subtype(nn_in_str, nn_out_any));
}
