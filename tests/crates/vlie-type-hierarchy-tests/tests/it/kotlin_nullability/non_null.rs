// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for non_null narrowing, intersections, flexible types, and depth caps.

use super::*;

#[test]
fn non_null_fast_path_and_concrete_nullability_narrowing() {
    let (mut db, file) = TestDb::single_kotlin("class Item\n");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let item = applied(
        db,
        resolve_in(db, view, "", "Item"),
        vec![],
        Nullability::NotNull,
    );
    let string = builtin(db, view, "String");
    let func_nn = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: item,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let arr_nn = Type::new(db, TypeKind::Array(item), Nullability::NotNull);

    // Fast path: already-NotNull concrete types without warnings return unchanged.
    for ty in [
        item,
        string,
        value_type(db, view, PrimitiveType::Int),
        Type::new_primitive(db, PrimitiveType::Long),
        Type::new_unit(db),
        Type::new_error(db),
        Type::new_never(db, Nullability::NotNull),
        func_nn,
        arr_nn,
    ] {
        assert_eq!(non_null(db, view, ty), ty);
    }

    // Nullable and platform concrete types narrow to NotNull.
    assert_eq!(non_null(db, view, item.or_null(db)), item);
    assert_eq!(
        non_null(
            db,
            view,
            item.with_top_nullability(db, Nullability::Unknown)
        ),
        item
    );
    assert_eq!(non_null(db, view, string.or_null(db)), string);
    assert_eq!(
        non_null(db, view, Type::null_type(db)),
        Type::new_never(db, Nullability::NotNull)
    );
    assert_eq!(
        non_null(db, view, Type::java_null_type(db)),
        Type::new_never(db, Nullability::NotNull)
    );
    assert_eq!(non_null(db, view, func_nn.or_null(db)), func_nn);
    assert_eq!(non_null(db, view, arr_nn.or_null(db)), arr_nn);
}

#[test]
fn non_null_handles_kotlin_and_java_type_parameters_and_captures() {
    let mut db = TestDb::new();
    let (_, kt_file) = db.add_file_at(
        "p/Params.kt",
        "package p\n\
         interface Marker\n\
         class Unbounded<T>\n\
         class NullableBound<T : Marker?>\n\
         class NonNullAny<T : Any>\n\
         class NonNullMarker<T : Marker>\n\
         class Mixed<T> where T : Any?, T : Marker\n\
         class AllNullable<T> where T : Any?, T : Marker?\n\
         class ChainUnbounded<T, U : T>\n\
         class ChainNonNull<T : Any, U : T>\n",
        Language::Kotlin,
    );
    let (_, java_file) = db.add_file_at("p/J.java", "package p; class J<T> {}", Language::Java);
    db.seal_workspace();
    let db = db.db();

    let kt_view = ClassViewKey::of_file(db, kt_file);
    let java_view = ClassViewKey::of_file(db, java_file);
    let any = top_class(db, kt_view);

    // Kotlin type params whose bounds hold null become `T & Any`; Java view leaves them plain `T`.
    for (name, index) in [
        ("Unbounded", 0u16),
        ("NullableBound", 0u16),
        ("AllNullable", 0u16),
        ("ChainUnbounded", 1u16),
    ] {
        let owner = resolve_in(db, kt_view, "p", name);
        let t_nn = tp(db, owner, index, Nullability::NotNull);
        let t_q = tp(db, owner, index, Nullability::Nullable);
        let t_u = tp(db, owner, index, Nullability::Unknown);
        let expected = inter(db, vec![t_nn, any], Nullability::NotNull);

        for input in [t_nn, t_q, t_u] {
            let narrowed = non_null(db, kt_view, input);
            assert_eq!(narrowed, expected, "{name} param {index}");
            assert_eq!(non_null(db, kt_view, narrowed), narrowed);
        }
        assert_eq!(non_null(db, java_view, t_q), t_nn);
        assert_eq!(non_null(db, java_view, t_nn), t_nn);
    }

    // Kotlin type params with any non-null bound stay plain `T` (not wrapped in intersection).
    for (name, index) in [
        ("NonNullAny", 0u16),
        ("NonNullMarker", 0u16),
        ("Mixed", 0u16),
        ("ChainNonNull", 1u16),
    ] {
        let owner = resolve_in(db, kt_view, "p", name);
        let t_nn = tp(db, owner, index, Nullability::NotNull);
        assert_eq!(non_null(db, kt_view, t_nn), t_nn, "{name}");
        assert_eq!(
            non_null(db, kt_view, tp(db, owner, index, Nullability::Nullable)),
            t_nn,
            "{name}?"
        );
    }

    // Captured variables: nullable upper -> `CAP & Any`, non-null upper -> `CAP`.
    let owner = resolve_in(db, kt_view, "p", "Unbounded");
    let cap_q = cap(db, owner, any.or_null(db), None, 1, Nullability::Nullable);
    let cap_nn = cap_q.with_top_nullability(db, Nullability::NotNull);
    assert_eq!(
        non_null(db, kt_view, cap_q),
        inter(db, vec![cap_nn, any], Nullability::NotNull)
    );
    assert_eq!(non_null(db, java_view, cap_q), cap_nn);

    let cap_bound_q = cap(db, owner, any, None, 2, Nullability::Nullable);
    assert_eq!(
        non_null(db, kt_view, cap_bound_q),
        cap_bound_q.with_top_nullability(db, Nullability::NotNull)
    );
}

#[test]
fn non_null_intersection_refines_components_in_kotlin_view_but_not_java_view() {
    let mut db = TestDb::new();
    let (_, kt_file) = db.add_file_at(
        "p/Inter.kt",
        "package p\ninterface A\ninterface B\nclass Box<T>\n",
        Language::Kotlin,
    );
    let (_, java_file) = db.add_file_at("p/Jv.java", "package p; class Jv {}", Language::Java);
    db.seal_workspace();
    let db = db.db();

    let kt_view = ClassViewKey::of_file(db, kt_file);
    let java_view = ClassViewKey::of_file(db, java_file);
    let a = applied(
        db,
        resolve_in(db, kt_view, "p", "A"),
        vec![],
        Nullability::NotNull,
    );
    let b = applied(
        db,
        resolve_in(db, kt_view, "p", "B"),
        vec![],
        Nullability::NotNull,
    );
    let a_q = a.or_null(db);
    let b_q = b.or_null(db);
    let t_q = tp(
        db,
        resolve_in(db, kt_view, "p", "Box"),
        0,
        Nullability::Nullable,
    );
    let t_dnn = definitely_non_null(db, kt_view, t_q);

    // Kotlin view refines every component and outer nullability idempotently.
    let outer_q = inter(db, vec![a_q, b_q], Nullability::Nullable);
    let kt_refined = non_null(db, kt_view, outer_q);
    assert_eq!(kt_refined, inter(db, vec![a, b], Nullability::NotNull));
    assert_eq!(non_null(db, kt_view, kt_refined), kt_refined);

    let partial = inter(db, vec![a, b_q], Nullability::NotNull);
    assert_eq!(non_null(db, kt_view, partial), kt_refined);

    // Nested intersection containing Nothing? and unbounded T?.
    let nested = inter(
        db,
        vec![
            inter(db, vec![t_q, Type::null_type(db)], Nullability::Nullable),
            b_q,
        ],
        Nullability::Nullable,
    );
    let expected_nested = inter(
        db,
        vec![
            inter(
                db,
                vec![t_dnn, Type::new_never(db, Nullability::NotNull)],
                Nullability::NotNull,
            ),
            b,
        ],
        Nullability::NotNull,
    );
    assert_eq!(non_null(db, kt_view, nested), expected_nested);
    assert_eq!(non_null(db, kt_view, expected_nested), expected_nested);

    assert_eq!(
        non_null(db, kt_view, inter(db, vec![], Nullability::Nullable)),
        inter(db, vec![], Nullability::NotNull)
    );

    // Java view only updates outer nullability, leaving component nullability untouched.
    let java_refined = non_null(db, java_view, outer_q);
    assert_eq!(java_refined.nullability(db), Nullability::NotNull);
    assert!(matches!(
        java_refined.kind(db),
        TypeKind::Intersection(parts) if parts.as_ref() == [a_q, b_q]
    ));
    assert_eq!(non_null(db, java_view, partial), partial);
}

#[test]
fn non_null_flexible_collapses_equal_bounds_and_preserves_distinct_bounds() {
    let mut db = TestDb::new();
    let (_, kt_file) = db.add_file_at(
        "p/Col.kt",
        "package p\n\
         interface ReadOnly<out E>\n\
         interface Mutable<E> : ReadOnly<E>\n\
         class Box<T, U : Any>\n",
        Language::Kotlin,
    );
    let (_, java_file) = db.add_file_at("p/Jv.java", "package p; class Jv {}", Language::Java);
    db.seal_workspace();
    let db = db.db();

    let kt_view = ClassViewKey::of_file(db, kt_file);
    let java_view = ClassViewKey::of_file(db, java_file);
    let string = builtin(db, kt_view, "String");
    let string_q = string.or_null(db);
    let box_owner = resolve_in(db, kt_view, "p", "Box");
    let t = tp(db, box_owner, 0, Nullability::NotNull);
    let u = tp(db, box_owner, 1, Nullability::NotNull);

    // Equal after `non_null`: `String..String?` collapses to `String`.
    for outer_null in [
        Nullability::Unknown,
        Nullability::Nullable,
        Nullability::NotNull,
    ] {
        let fl = flex(db, string, string_q, outer_null);
        assert_eq!(non_null(db, kt_view, fl), string);
        assert_eq!(non_null(db, java_view, fl), string);
    }
    assert_eq!(
        non_null(
            db,
            kt_view,
            flex(db, string_q, string_q, Nullability::Nullable)
        ),
        string
    );

    // `T..T?` collapses to `T & Any` in Kotlin view and `T` in Java view; `U..U?` to `U`.
    let flex_t = flex(db, t, t.or_null(db), Nullability::Unknown);
    assert_eq!(
        non_null(db, kt_view, flex_t),
        definitely_non_null(db, kt_view, t)
    );
    assert_eq!(non_null(db, java_view, flex_t), t);
    assert_eq!(
        non_null(
            db,
            kt_view,
            flex(db, u, u.or_null(db), Nullability::Unknown)
        ),
        u
    );

    // Distinct after `non_null`: `Mutable<String>..ReadOnly<String>?` stays Flexible.
    let mut_str = applied(
        db,
        resolve_in(db, kt_view, "p", "Mutable"),
        vec![TypeArg::Invariant(string)],
        Nullability::NotNull,
    );
    let ro_str = applied(
        db,
        resolve_in(db, kt_view, "p", "ReadOnly"),
        vec![TypeArg::Invariant(string)],
        Nullability::NotNull,
    );

    for outer_null in [Nullability::Unknown, Nullability::Nullable] {
        let narrowed = non_null(
            db,
            kt_view,
            flex(db, mut_str, ro_str.or_null(db), outer_null),
        );
        assert_eq!(narrowed, flex(db, mut_str, ro_str, Nullability::NotNull));
        assert_eq!(non_null(db, kt_view, narrowed), narrowed);
    }

    assert_eq!(
        non_null(
            db,
            kt_view,
            flex(db, t, ro_str.or_null(db), Nullability::Unknown)
        ),
        flex(
            db,
            definitely_non_null(db, kt_view, t),
            ro_str,
            Nullability::NotNull
        )
    );
}

#[test]
fn non_null_preserves_distinct_warning_enhancement_and_drops_redundant_one() {
    let (mut db, file) = TestDb::single_kotlin(
        "interface ReadOnly<out E>\n\
         interface Mutable<E> : ReadOnly<E>\n\
         interface Marker\n\
         class Box<T>\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));

    let string = builtin(db, view, "String");
    let string_q = string.or_null(db);
    let string_u = string.with_top_nullability(db, Nullability::Unknown);
    let ro_str = applied(
        db,
        resolve_in(db, view, "", "ReadOnly"),
        vec![TypeArg::Invariant(string)],
        Nullability::NotNull,
    );
    let mut_str = applied(
        db,
        resolve_in(db, view, "", "Mutable"),
        vec![TypeArg::Invariant(string)],
        Nullability::NotNull,
    );
    let marker = applied(
        db,
        resolve_in(db, view, "", "Marker"),
        vec![],
        Nullability::NotNull,
    );
    let box_owner = resolve_in(db, view, "", "Box");
    let t_u = tp(db, box_owner, 0, Nullability::Unknown);
    let t_q = tp(db, box_owner, 0, Nullability::Nullable);

    // Pure nullability warnings drop once narrowed for both origins.
    for origin in [
        WarningEnhancementOrigin::JavaAnnotation,
        WarningEnhancementOrigin::ExplicitTypeArgument,
    ] {
        let narrowed = non_null(
            db,
            view,
            string_u.with_warning_enhancement(db, string_q, origin),
        );
        assert_eq!(narrowed, string);
        assert_eq!(narrowed.warning_enhancement(db), None);
    }

    // Already-NotNull base carrying a pure-nullability warning must not take the fast path.
    let nn_warn =
        string.with_warning_enhancement(db, string_q, WarningEnhancementOrigin::JavaAnnotation);
    assert_eq!(non_null(db, view, nn_warn), string);

    // Unbounded `T!` with warning `T?` narrows both sides to `T & Any` and drops the warning.
    let t_warn = t_u.with_warning_enhancement(db, t_q, WarningEnhancementOrigin::JavaAnnotation);
    let narrowed_t = non_null(db, view, t_warn);
    assert_eq!(narrowed_t, definitely_non_null(db, view, t_u));
    assert_eq!(narrowed_t.warning_enhancement(db), None);

    // Mutability warning on Flexible `(Mutable<String>..ReadOnly<String>?)` is preserved and narrowed.
    let flex_warn = flex(db, mut_str, ro_str.or_null(db), Nullability::Unknown)
        .with_warning_enhancement(
            db,
            ro_str.or_null(db),
            WarningEnhancementOrigin::JavaAnnotation,
        );
    let narrowed_flex = non_null(db, view, flex_warn);
    assert_eq!(
        narrowed_flex.without_warning_enhancement(db),
        flex(db, mut_str, ro_str, Nullability::NotNull)
    );
    assert_eq!(
        narrowed_flex.warning_enhancement(db),
        Some(WarningEnhancement {
            ty: ro_str,
            origin: WarningEnhancementOrigin::JavaAnnotation,
        })
    );

    // Mutability warning on a nullable concrete type preserves the narrowed enhanced type.
    let mut_warn = mut_str.or_null(db).with_warning_enhancement(
        db,
        ro_str.or_null(db),
        WarningEnhancementOrigin::JavaAnnotation,
    );
    let narrowed_mut = non_null(db, view, mut_warn);
    assert_eq!(narrowed_mut.without_warning_enhancement(db), mut_str);
    assert_eq!(
        narrowed_mut.warning_enhancement(db),
        Some(WarningEnhancement {
            ty: ro_str,
            origin: WarningEnhancementOrigin::JavaAnnotation,
        })
    );

    // Unchanged Kotlin intersection keeps a distinct warning and drops a redundant one.
    let inter_base = inter(db, vec![mut_str, marker], Nullability::NotNull);
    let inter_keep = inter_base.with_warning_enhancement(
        db,
        ro_str.or_null(db),
        WarningEnhancementOrigin::ExplicitTypeArgument,
    );
    let narrowed_keep = non_null(db, view, inter_keep);
    assert_eq!(narrowed_keep.without_warning_enhancement(db), inter_base);
    assert_eq!(
        narrowed_keep.warning_enhancement(db),
        Some(WarningEnhancement {
            ty: ro_str,
            origin: WarningEnhancementOrigin::ExplicitTypeArgument,
        })
    );

    let inter_drop = inter_base.with_warning_enhancement(
        db,
        inter(
            db,
            vec![mut_str.or_null(db), marker.or_null(db)],
            Nullability::Nullable,
        ),
        WarningEnhancementOrigin::JavaAnnotation,
    );
    let narrowed_drop = non_null(db, view, inter_drop);
    assert_eq!(narrowed_drop, inter_base);
    assert_eq!(narrowed_drop.warning_enhancement(db), None);
}

#[test]
fn non_null_depth_cap_terminates_safely_on_deeply_nested_flexible_and_intersection() {
    let (mut db, file) = TestDb::single_kotlin("interface A\ninterface B\n");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let a_q = applied(
        db,
        resolve_in(db, view, "", "A"),
        vec![],
        Nullability::Nullable,
    );
    let b = applied(
        db,
        resolve_in(db, view, "", "B"),
        vec![],
        Nullability::NotNull,
    );
    let b_q = b.or_null(db);

    const TOTAL_DEPTH: usize = 40;
    const EXPECTED_CAP: usize = 32;

    // Deeply nested Flexible stops unwrapping at depth == MAX_NON_NULL_DEPTH (32).
    let mut deep_flex = a_q;
    for _ in 0..TOTAL_DEPTH {
        deep_flex = flex(db, deep_flex, b_q, Nullability::Nullable);
    }
    let mut cur = non_null(db, view, deep_flex);
    for depth in 0..EXPECTED_CAP {
        assert_eq!(
            cur.nullability(db),
            Nullability::NotNull,
            "Flexible depth {depth}"
        );
        let TypeKind::Flexible { lower, upper } = cur.kind(db) else {
            panic!("expected Flexible at depth {depth}, got {cur:?}");
        };
        let expected_upper = if depth + 1 < EXPECTED_CAP { b } else { b_q };
        assert_eq!(*upper, expected_upper, "Flexible upper at depth {depth}");
        cur = *lower;
    }
    assert_eq!(cur.nullability(db), Nullability::Nullable);

    // Deeply nested Intersection in Kotlin view stops unwrapping at depth == 32.
    let mut deep_inter = a_q;
    for _ in 0..TOTAL_DEPTH {
        deep_inter = inter(db, vec![deep_inter, b_q], Nullability::Nullable);
    }
    let mut cur = non_null(db, view, deep_inter);
    for depth in 0..EXPECTED_CAP {
        assert_eq!(
            cur.nullability(db),
            Nullability::NotNull,
            "Intersection depth {depth}"
        );
        let TypeKind::Intersection(parts) = cur.kind(db) else {
            panic!("expected Intersection at depth {depth}, got {cur:?}");
        };
        assert_eq!(parts.len(), 2);
        let expected_part = if depth + 1 < EXPECTED_CAP { b } else { b_q };
        assert_eq!(
            parts[1], expected_part,
            "Intersection part at depth {depth}"
        );
        cur = parts[0];
    }
    assert_eq!(cur.nullability(db), Nullability::Nullable);
}
