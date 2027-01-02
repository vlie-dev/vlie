// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for definitely_non_null and holds_null across Kotlin and Java views.

use super::*;

#[test]
fn non_null_intersection_refines_components_idempotently() {
    let (mut db, file) = TestDb::single_kotlin("class Box<T>");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let int = value_type(db, view, PrimitiveType::Int);
    let nullable_int = int.with_top_nullability(db, Nullability::Nullable);
    let null_only = inter(
        db,
        vec![nullable_int, Type::null_type(db)],
        Nullability::Nullable,
    );
    let bottom = Type::new_never(db, Nullability::NotNull);
    let narrowed = non_null(db, view, null_only);
    assert!(matches!(
        narrowed.kind(db),
        TypeKind::Intersection(parts) if parts.as_ref() == [int, bottom]
    ));
    assert_eq!(narrowed.nullability(db), Nullability::NotNull);
    assert_eq!(non_null(db, view, narrowed), narrowed);

    let owner = resolve_in(db, view, "", "Box");
    let variable = tp(db, owner, 0, Nullability::Nullable);
    let definitely = non_null(db, view, variable);
    assert!(matches!(definitely.kind(db), TypeKind::Intersection(_)));
    assert_eq!(non_null(db, view, definitely), definitely);
    let nested = inter(db, vec![definitely, int], Nullability::NotNull);
    assert_eq!(non_null(db, view, nested), nested);
}

#[test]
fn definitely_non_null_uses_any_in_kotlin_view_and_object_in_java_view() {
    let mut db = TestDb::new();
    let (_, kt_file) = db.add_file_at(
        "p/Box.kt",
        "package p\nclass Box<T>\nclass Item\n",
        Language::Kotlin,
    );
    let (_, java_file) =
        db.add_file_at("p/JBox.java", "package p; class JBox<T> {}", Language::Java);
    db.seal_workspace();
    let db = db.db();

    let kt_view = ClassViewKey::of_file(db, kt_file);
    let java_view = ClassViewKey::of_file(db, java_file);
    let kt_owner = resolve_in(db, kt_view, "p", "Box");
    let java_owner = resolve_in(db, java_view, "p", "JBox");
    let item_tid = resolve_in(db, kt_view, "p", "Item");

    let kt_t = tp(db, kt_owner, 0, Nullability::NotNull);
    let any_ty = top_class(db, kt_view);
    assert!(any_ty.is_bare(db, WellKnownType::KotlinAny));

    // Kotlin view wraps type params with `kotlin.Any` and strips outer nullable/platform markers.
    for input in [
        kt_t,
        tp(db, kt_owner, 0, Nullability::Nullable),
        tp(db, kt_owner, 0, Nullability::Unknown),
    ] {
        let dnn = definitely_non_null(db, kt_view, input);
        assert_eq!(dnn.nullability(db), Nullability::NotNull);
        assert!(matches!(
            dnn.kind(db),
            TypeKind::Intersection(parts) if parts.as_ref() == [kt_t, any_ty]
        ));
    }

    // `ClassViewKey::POOL` also uses Kotlin (declared) view.
    let dnn_pool = definitely_non_null(
        db,
        ClassViewKey::POOL,
        tp(db, kt_owner, 0, Nullability::Nullable),
    );
    assert!(matches!(
        dnn_pool.kind(db),
        TypeKind::Intersection(parts) if parts.as_ref() == [kt_t, top_class(db, ClassViewKey::POOL)]
    ));

    // InferVar and Captured also stay intersections with `kotlin.Any` in Kotlin view.
    let iv_q = Type::new(
        db,
        TypeKind::InferVar {
            id: InferVarId::new(7),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::Nullable,
    );
    let iv_nn = iv_q.with_top_nullability(db, Nullability::NotNull);
    assert!(matches!(
        definitely_non_null(db, kt_view, iv_q).kind(db),
        TypeKind::Intersection(parts) if parts.as_ref() == [iv_nn, any_ty]
    ));

    let cap_q = cap(
        db,
        kt_owner,
        any_ty.or_null(db),
        None,
        1,
        Nullability::Nullable,
    );
    let cap_nn = cap_q.with_top_nullability(db, Nullability::NotNull);
    assert!(matches!(
        definitely_non_null(db, kt_view, cap_q).kind(db),
        TypeKind::Intersection(parts) if parts.as_ref() == [cap_nn, any_ty]
    ));

    // Concrete types intersected with `kotlin.Any` settle directly to non-null concrete type.
    let item_q = applied(db, item_tid, vec![], Nullability::Nullable);
    let item_nn = applied(db, item_tid, vec![], Nullability::NotNull);
    assert_eq!(definitely_non_null(db, kt_view, item_q), item_nn);

    // Java view uses `java.lang.Object`, keeping `[non_null(ty), Object]` as an intersection.
    let object_ty = top_class(db, java_view);
    assert!(object_ty.is_bare(db, WellKnownType::JavaLangObject));

    let java_t = tp(db, java_owner, 0, Nullability::NotNull);
    for input in [java_t, tp(db, java_owner, 0, Nullability::Nullable)] {
        let dnn = definitely_non_null(db, java_view, input);
        assert_eq!(dnn.nullability(db), Nullability::NotNull);
        assert!(matches!(
            dnn.kind(db),
            TypeKind::Intersection(parts) if parts.as_ref() == [java_t, object_ty]
        ));
    }
    let dnn_java_item = definitely_non_null(db, java_view, item_q);
    assert!(matches!(
        dnn_java_item.kind(db),
        TypeKind::Intersection(parts) if parts.as_ref() == [item_nn, object_ty]
    ));
}

#[test]
fn definitely_non_null_strips_outer_warning_enhancement_on_input() {
    let (mut db, file) = TestDb::single_kotlin("class Box<T>");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let owner = resolve_in(db, view, "", "Box");
    let t_nn = tp(db, owner, 0, Nullability::NotNull);
    let t_warn = tp(db, owner, 0, Nullability::Unknown).with_warning_enhancement(
        db,
        tp(db, owner, 0, Nullability::Nullable),
        WarningEnhancementOrigin::JavaAnnotation,
    );

    let dnn = definitely_non_null(db, view, t_warn);
    assert_eq!(dnn.nullability(db), Nullability::NotNull);
    assert_eq!(dnn.warning_enhancement(db), None);
    assert!(matches!(
        dnn.kind(db),
        TypeKind::Intersection(parts)
            if parts.as_ref() == [t_nn, top_class(db, view)]
                && parts[0].warning_enhancement(db).is_none()
    ));
}

#[test]
fn holds_null_is_always_false_in_java_view() {
    let mut db = TestDb::new();
    let (_, kt_file) = db.add_file_at(
        "p/Kt.kt",
        "package p\nclass Unbounded<T>\nclass NullableBound<T : Any?>\n",
        Language::Kotlin,
    );
    let (_, java_file) = db.add_file_at("p/Jv.java", "package p; class Jv<T> {}", Language::Java);
    db.seal_workspace();
    let db = db.db();

    let kt_view = ClassViewKey::of_file(db, kt_file);
    let java_view = ClassViewKey::of_file(db, java_file);
    let kt_unbounded = resolve_in(db, kt_view, "p", "Unbounded");
    let kt_nullable = resolve_in(db, kt_view, "p", "NullableBound");
    let java_owner = resolve_in(db, java_view, "p", "Jv");
    let any_q = builtin(db, kt_view, "Any").or_null(db);

    let kt_t = tp(db, kt_unbounded, 0, Nullability::NotNull);
    let kt_t_q = tp(db, kt_unbounded, 0, Nullability::Nullable);
    let kt_nb = tp(db, kt_nullable, 0, Nullability::NotNull);
    let java_t = tp(db, java_owner, 0, Nullability::NotNull);
    let c = cap(db, kt_unbounded, any_q, None, 0, Nullability::NotNull);
    let fl = flex(db, kt_t, any_q, Nullability::Unknown);
    let isect = inter(db, vec![kt_t, any_q], Nullability::NotNull);

    assert!(holds_null(db, kt_view, kt_t));
    assert!(holds_null(db, kt_view, kt_nb));

    for ty in [kt_t, kt_t_q, kt_nb, java_t, any_q, c, fl, isect] {
        assert!(
            !holds_null(db, java_view, ty),
            "Java view must return false for {ty:?}"
        );
    }
}

#[test]
fn holds_null_distinguishes_unbounded_nullable_and_non_null_kotlin_type_params() {
    let (mut db, file) = TestDb::single_kotlin(
        "open class Base\n\
         interface Marker\n\
         class Unbounded<T>\n\
         class NullableAny<T : Any?>\n\
         class NullableString<T : String?>\n\
         class NullableBase<T : Base?>\n\
         class NonNullAny<T : Any>\n\
         class NonNullString<T : String>\n\
         class NonNullBase<T : Base>\n\
         class NonNullMarker<T : Marker>\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));

    for (name, expected) in [
        ("Unbounded", true),
        ("NullableAny", true),
        ("NullableString", true),
        ("NullableBase", true),
        ("NonNullAny", false),
        ("NonNullString", false),
        ("NonNullBase", false),
        ("NonNullMarker", false),
    ] {
        let owner = resolve_in(db, view, "", name);
        assert_eq!(
            holds_null(db, view, tp(db, owner, 0, Nullability::NotNull)),
            expected,
            "{name}"
        );
        assert!(
            holds_null(db, view, tp(db, owner, 0, Nullability::Nullable)),
            "{name}?"
        );
    }
}

#[test]
fn holds_null_follows_chained_and_multi_bound_kotlin_type_params() {
    let (mut db, file) = TestDb::single_kotlin(
        "open class Base\n\
         interface Marker\n\
         interface Other\n\
         class ChainUnbounded<T, U : T, V : U>\n\
         class ChainNullable<T : Base?, U : T, V : U>\n\
         class ChainNonNull<T : Any, U : T, V : U>\n\
         class AllNullable<T> where T : Any?, T : Marker?\n\
         class AllNullableThree<T> where T : Any?, T : Marker?, T : Other?\n\
         class MixedFirstNonNull<T> where T : Marker, T : Any?\n\
         class MixedSecondNonNull<T> where T : Any?, T : Marker\n\
         class MixedWithCharSeq<T> where T : Any?, T : CharSequence\n\
         class ChainedMixedNonNull<T, U> where U : T, U : Marker\n\
         class ChainedMixedNullable<T, U> where U : T, U : Marker?\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));

    for (name, expected) in [
        ("ChainUnbounded", true),
        ("ChainNullable", true),
        ("ChainNonNull", false),
    ] {
        let owner = resolve_in(db, view, "", name);
        for index in 0..3u16 {
            assert_eq!(
                holds_null(db, view, tp(db, owner, index, Nullability::NotNull)),
                expected,
                "{name} param {index}"
            );
        }
    }

    for (name, index, expected) in [
        ("AllNullable", 0, true),
        ("AllNullableThree", 0, true),
        ("MixedFirstNonNull", 0, false),
        ("MixedSecondNonNull", 0, false),
        ("MixedWithCharSeq", 0, false),
        ("ChainedMixedNonNull", 0, true),
        ("ChainedMixedNonNull", 1, false),
        ("ChainedMixedNullable", 0, true),
        ("ChainedMixedNullable", 1, true),
    ] {
        let owner = resolve_in(db, view, "", name);
        assert_eq!(
            holds_null(db, view, tp(db, owner, index, Nullability::NotNull)),
            expected,
            "{name} param {index}"
        );
    }
}

#[test]
fn holds_null_handles_kotlin_top_level_function_type_parameters() {
    let (mut db, file) = TestDb::single_kotlin(
        "fun <T> unbound(x: T) = x\n\
         fun <T : Any?> nullableBound(x: T) = x\n\
         fun <T : Any> nonNullBound(x: T) = x\n\
         fun <T, U : T> chained(x: U) = x\n",
    );
    db.seal_workspace();
    let db = db.db();
    let file_id = file.file_id(db);
    let view = ClassViewKey::of_file(db, file_id);

    for (top_level, name, index, expected) in [
        (0u32, "unbound", 0u16, true),
        (1u32, "nullableBound", 0u16, true),
        (2u32, "nonNullBound", 0u16, false),
        (3u32, "chained", 0u16, true),
        (3u32, "chained", 1u16, true),
    ] {
        let owner =
            source_method_type_param_owner(db, file_id, &ItemLoc::top_level(top_level), 0, name);
        assert_eq!(
            holds_null(db, view, tp(db, owner, index, Nullability::NotNull)),
            expected,
            "fun {name} param {index}"
        );
    }
}

#[test]
fn holds_null_handles_cyclic_type_parameter_bounds_without_hanging() {
    let (mut db, file) = TestDb::single_kotlin(
        "interface Marker\n\
         class Mutual<T : U, U : T>\n\
         class SelfLoop<T : T>\n\
         class Triple<A : B, B : C, C : A>\n\
         class CycleWithNonNull<T, U> where T : U, U : T, U : Marker\n\
         class CycleWithNullable<T, U> where T : U, U : T, U : Marker?\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));

    for (name, count, expected) in [
        ("Mutual", 2u16, true),
        ("SelfLoop", 1u16, true),
        ("Triple", 3u16, true),
        ("CycleWithNonNull", 2u16, false),
        ("CycleWithNullable", 2u16, true),
    ] {
        let owner = resolve_in(db, view, "", name);
        for index in 0..count {
            assert_eq!(
                holds_null(db, view, tp(db, owner, index, Nullability::NotNull)),
                expected,
                "{name} param {index}"
            );
        }
    }
}

#[test]
fn holds_null_caps_bound_chain_depth_at_longest_chain_16() {
    let mut unbounded = vec!["T0".to_string()];
    let mut nullable = vec!["T0 : Any?".to_string()];
    for i in 1..20 {
        let entry = format!("T{i} : T{}", i - 1);
        unbounded.push(entry.clone());
        nullable.push(entry);
    }
    let src = format!(
        "class UnboundedChain<{}>\nclass NullableChain<{}>\n",
        unbounded.join(", "),
        nullable.join(", "),
    );
    let (mut db, file) = TestDb::single_kotlin(&src);
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));

    for class_name in ["UnboundedChain", "NullableChain"] {
        let owner = resolve_in(db, view, "", class_name);
        for index in 0..=16u16 {
            assert!(
                holds_null(db, view, tp(db, owner, index, Nullability::NotNull)),
                "{class_name} T{index} at depth {index} should hold null"
            );
        }
        for index in 17..20u16 {
            assert!(
                !holds_null(db, view, tp(db, owner, index, Nullability::NotNull)),
                "{class_name} T{index} at depth {index} exceeds LONGEST_CHAIN"
            );
        }
    }
}

#[test]
fn holds_null_inspects_captured_type_upper_bounds() {
    let (mut db, file) = TestDb::single_kotlin(
        "class Box<T>\n\
         class NonNullBox<T : Any>\n\
         class SelfRef<T : SelfRef<T>>\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let box_owner = resolve_in(db, view, "", "Box");
    let nn_owner = resolve_in(db, view, "", "NonNullBox");
    let self_ref_owner = resolve_in(db, view, "", "SelfRef");

    let any = builtin(db, view, "Any");
    let string = builtin(db, view, "String");

    // Concrete nullable vs non-null upper bounds, with and without lower bounds.
    assert!(holds_null(
        db,
        view,
        cap(
            db,
            box_owner,
            any.or_null(db),
            None,
            1,
            Nullability::NotNull
        )
    ));
    assert!(!holds_null(
        db,
        view,
        cap(db, box_owner, any, None, 2, Nullability::NotNull)
    ));
    assert!(!holds_null(
        db,
        view,
        cap(db, box_owner, string, None, 3, Nullability::NotNull)
    ));
    assert!(holds_null(
        db,
        view,
        cap(
            db,
            box_owner,
            string.or_null(db),
            Some(string),
            4,
            Nullability::NotNull
        )
    ));
    assert!(!holds_null(
        db,
        view,
        cap(
            db,
            box_owner,
            string,
            Some(string.or_null(db)),
            5,
            Nullability::NotNull
        )
    ));

    // Type-parameter upper bounds follow the parameter's declared bounds.
    assert!(holds_null(
        db,
        view,
        cap(
            db,
            box_owner,
            tp(db, box_owner, 0, Nullability::NotNull),
            None,
            6,
            Nullability::NotNull
        )
    ));
    assert!(!holds_null(
        db,
        view,
        cap(
            db,
            box_owner,
            tp(db, nn_owner, 0, Nullability::NotNull),
            None,
            7,
            Nullability::NotNull
        )
    ));

    // Error / absent upper bound returns false.
    assert!(!holds_null(
        db,
        view,
        cap(
            db,
            box_owner,
            Type::new_error(db),
            None,
            8,
            Nullability::NotNull
        )
    ));
    let cyclic_group = Type::capture_group(
        db,
        box_owner,
        CaptureSite::Expression(9),
        &[CaptureBounds {
            index: 0,
            upper: Type::capture_self_placeholder(db, box_owner, 0),
            lower: None,
        }],
        Nullability::NotNull,
    );
    assert!(!holds_null(db, view, cyclic_group[0]));

    // F-bounded capture `SelfRef<CAP>` has non-null Applied upper -> false.
    let f_bounded = Type::capture_group(
        db,
        self_ref_owner,
        CaptureSite::Expression(10),
        &[CaptureBounds {
            index: 0,
            upper: applied(
                db,
                self_ref_owner,
                vec![TypeArg::Invariant(Type::capture_self_placeholder(
                    db,
                    self_ref_owner,
                    0,
                ))],
                Nullability::NotNull,
            ),
            lower: None,
        }],
        Nullability::NotNull,
    );
    assert!(!holds_null(db, view, f_bounded[0]));

    // Directly constructed self-referencing capture terminates via `visited`.
    let raw_self = cap(
        db,
        box_owner,
        Type::capture_self_placeholder(db, box_owner, 0),
        None,
        11,
        Nullability::NotNull,
    );
    assert!(holds_null(db, view, raw_self));
}

#[test]
fn holds_null_follows_flexible_lower_bound() {
    let (mut db, file) = TestDb::single_kotlin("class Box<T, U : Any>");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let owner = resolve_in(db, view, "", "Box");

    let t = tp(db, owner, 0, Nullability::NotNull);
    let u = tp(db, owner, 1, Nullability::NotNull);
    let string = builtin(db, view, "String");
    let string_q = string.or_null(db);
    let any = builtin(db, view, "Any");

    assert!(holds_null(db, view, flex(db, t, any, Nullability::NotNull)));
    assert!(holds_null(
        db,
        view,
        flex(db, string_q, string, Nullability::NotNull)
    ));
    assert!(!holds_null(
        db,
        view,
        flex(db, string, string_q, Nullability::Unknown)
    ));
    assert!(!holds_null(
        db,
        view,
        flex(db, u, u.or_null(db), Nullability::Unknown)
    ));

    let nested_t = flex(
        db,
        flex(db, t, any, Nullability::NotNull),
        any,
        Nullability::NotNull,
    );
    let nested_s = flex(
        db,
        flex(db, string, string_q, Nullability::NotNull),
        string_q,
        Nullability::NotNull,
    );
    assert!(holds_null(db, view, nested_t));
    assert!(!holds_null(db, view, nested_s));
}

#[test]
fn holds_null_handles_intersections_empty_all_nullable_and_mixed() {
    let (mut db, file) = TestDb::single_kotlin("interface Marker\nclass Pair<T, U, V : Any>\n");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let owner = resolve_in(db, view, "", "Pair");
    let marker = applied(
        db,
        resolve_in(db, view, "", "Marker"),
        vec![],
        Nullability::NotNull,
    );
    let marker_q = marker.or_null(db);
    let string_q = builtin(db, view, "String").or_null(db);

    let t = tp(db, owner, 0, Nullability::NotNull);
    let u = tp(db, owner, 1, Nullability::NotNull);
    let v = tp(db, owner, 2, Nullability::NotNull);

    // Empty intersection falls through to `_ => false`.
    assert!(!holds_null(
        db,
        view,
        inter(db, vec![], Nullability::NotNull)
    ));

    // All components hold null -> true.
    assert!(holds_null(
        db,
        view,
        inter(db, vec![t, u], Nullability::NotNull)
    ));
    assert!(holds_null(
        db,
        view,
        inter(db, vec![t, marker_q], Nullability::NotNull)
    ));
    assert!(holds_null(
        db,
        view,
        inter(db, vec![string_q, marker_q], Nullability::NotNull)
    ));

    // Mixed (at least one non-null component) -> false.
    assert!(!holds_null(db, view, definitely_non_null(db, view, t)));
    assert!(!holds_null(
        db,
        view,
        inter(db, vec![t, marker], Nullability::NotNull)
    ));
    assert!(!holds_null(
        db,
        view,
        inter(db, vec![t, v], Nullability::NotNull)
    ));
    assert!(!holds_null(
        db,
        view,
        inter(db, vec![string_q, marker], Nullability::NotNull)
    ));

    // Nested intersections walk all components.
    let nested_null = inter(
        db,
        vec![inter(db, vec![t, u], Nullability::NotNull), marker_q],
        Nullability::NotNull,
    );
    let nested_mix = inter(
        db,
        vec![inter(db, vec![t, u], Nullability::NotNull), marker],
        Nullability::NotNull,
    );
    assert!(holds_null(db, view, nested_null));
    assert!(!holds_null(db, view, nested_mix));
}

#[test]
fn holds_null_returns_false_for_unknown_owners_and_concrete_types() {
    let (mut db, file) = TestDb::single_kotlin("class Box<T>\nclass Item\n");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let box_owner = resolve_in(db, view, "", "Box");
    let item_tid = resolve_in(db, view, "", "Item");

    let error_owner = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("p", &["Missing"]),
    );
    let ghost_owner = TypeId::new(
        db,
        DeclOrigin::Source(FileId::new(999)),
        FqName::from_segments("p", &["Ghost"]),
    );
    assert!(!holds_null(
        db,
        view,
        tp(db, error_owner, 0, Nullability::NotNull)
    ));
    assert!(!holds_null(
        db,
        view,
        tp(db, ghost_owner, 0, Nullability::NotNull)
    ));
    assert!(!holds_null(
        db,
        view,
        tp(db, box_owner, 5, Nullability::NotNull)
    ));

    let item = applied(db, item_tid, vec![], Nullability::NotNull);
    let func_ty = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([item]),
            ret: item,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let infer_var = Type::new(
        db,
        TypeKind::InferVar {
            id: InferVarId::new(1),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );
    let int_lit = Type::new(
        db,
        TypeKind::IntegerLiteral(IntegerConstant {
            value: Some(42),
            unsigned: false,
        }),
        Nullability::NotNull,
    );

    for ty in [
        item,
        applied(db, item_tid, vec![], Nullability::Unknown),
        builtin(db, view, "String"),
        builtin(db, view, "Any"),
        value_type(db, view, PrimitiveType::Int),
        Type::new_primitive(db, PrimitiveType::Int),
        Type::new_unit(db),
        Type::new_error(db),
        Type::new_never(db, Nullability::NotNull),
        Type::java_null_type(db),
        func_ty,
        Type::new(db, TypeKind::Array(item), Nullability::NotNull),
        infer_var,
        int_lit,
    ] {
        assert!(
            !holds_null(db, view, ty),
            "concrete type {ty:?} should not hold null"
        );
    }

    assert!(holds_null(db, view, item.or_null(db)));
    assert!(holds_null(db, view, Type::null_type(db)));
}
