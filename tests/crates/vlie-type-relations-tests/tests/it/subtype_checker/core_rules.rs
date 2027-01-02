// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn bounded_argument_retries_nullability_inside_intersection_and_capture() {
    let mut db = new_db();
    let (_, file) = db.add_java("interface First {} interface Second {} class Source<T extends First & Second> {} class Box<T> {}");
    db.seal_workspace();
    let db = db.db();
    let type_id = |name| {
        TypeId::new(
            db,
            DeclOrigin::Source(file),
            FqName::from_segments("", &[name]),
        )
    };
    let first = applied_ty(db, type_id("First"), &[]);
    let second = applied_ty(db, type_id("Second"), &[]);
    let intersection = Type::new(
        db,
        TypeKind::Intersection(Box::new([unknown_ty(first, db), second])),
        Nullability::NotNull,
    );
    let capture = Type::new(
        db,
        TypeKind::Captured {
            owner: type_id("Source"),
            index: 0,
            upper: intersection,
            lower: None,
            site: CaptureSite::Expression(0),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    for bound in [intersection, capture] {
        let mut checker = SubtypeChecker::new(db, ClassViewKey::POOL);
        assert!(!checker.is_subtype(bound, first), "{:?}", bound.kind(db));
        let source = applied_ty(db, type_id("Box"), &[TypeArg::Invariant(bound)]);
        let target = applied_ty(db, type_id("Box"), &[TypeArg::Covariant(first)]);
        assert!(checker.is_subtype(source, target), "{:?}", bound.kind(db));
    }
}

// ── Rule 1: Identity ──────────────────────────────────────────────────

#[test]
fn identity_same_type() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(chk.is_subtype(int_ty(db.db()), int_ty(db.db())));
}

#[test]
fn identity_different_types() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(!chk.is_subtype(int_ty(db.db()), byte_ty(db.db())));
}

// ── Rule 4b: Kotlin top ───────────────────────────────────────────────

#[test]
fn a_kotlin_class_with_no_declared_supertype_is_an_any() {
    // A source class's supertype chain need not reach the `kotlin.Any`
    // builtin, so `val x: Any = Foo()` reported a type mismatch until `Any`
    // was made the top of every Kotlin type.
    let db = new_db();
    let db = db.db();
    let mut chk = SubtypeChecker::new(db, ClassViewKey::POOL);
    let any = applied_ty(db, make_type_id(db, "kotlin", "Any"), &[]);
    let foo = applied_ty(db, make_type_id(db, "p", "Foo"), &[]);
    assert!(chk.is_subtype(foo, any));
    assert!(
        chk.is_subtype(int_ty(db), any),
        "Kotlin's `Int` is a class too"
    );
}

#[test]
fn a_nullable_type_is_an_any_only_when_any_is_nullable() {
    // Unlike `Object` (Rule 4), `Any` keeps nullability: `Foo?` is an `Any?`
    // and not an `Any`.
    let db = new_db();
    let db = db.db();
    let mut chk = SubtypeChecker::new(db, ClassViewKey::POOL);
    let any = applied_ty(db, make_type_id(db, "kotlin", "Any"), &[]);
    let foo = applied_ty(db, make_type_id(db, "p", "Foo"), &[]);
    assert!(!chk.is_subtype(nullable_ty(foo, db), any));
    assert!(chk.is_subtype(nullable_ty(foo, db), nullable_ty(any, db)));
}

// ── Rule 2: Error absorption ──────────────────────────────────────────

#[test]
fn error_is_subtype_of_anything() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(chk.is_subtype(error_ty(db.db()), int_ty(db.db())));
    assert!(chk.is_subtype(error_ty(db.db()), unit_ty(db.db())));
}

#[test]
fn anything_is_subtype_of_error() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(chk.is_subtype(int_ty(db.db()), error_ty(db.db())));
    assert!(chk.is_subtype(unit_ty(db.db()), error_ty(db.db())));
}

// ── Postponed (builder inference PCLA variable) absorption ─────────────

#[test]
fn postponed_is_subtype_of_anything() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(chk.is_subtype(postponed_ty(db.db(), 0), int_ty(db.db())));
    assert!(chk.is_subtype(postponed_ty(db.db(), 0), unit_ty(db.db())));
}

#[test]
fn anything_is_subtype_of_postponed() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(chk.is_subtype(int_ty(db.db()), postponed_ty(db.db(), 0)));
    assert!(chk.is_subtype(unit_ty(db.db()), postponed_ty(db.db(), 0)));
}

#[test]
fn distinct_postponed_ids_are_not_equal() {
    let db = new_db();
    assert_ne!(postponed_ty(db.db(), 0), postponed_ty(db.db(), 1));
}

// ── Rule 3: Never (bottom) ────────────────────────────────────────────

#[test]
fn never_is_subtype_of_anything() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(chk.is_subtype(never_ty(db.db()), int_ty(db.db())));
    assert!(chk.is_subtype(never_ty(db.db()), unit_ty(db.db())));
    assert!(chk.is_subtype(never_ty(db.db()), object_ty(db.db())));
}

/// A declared `Nothing` is the bottom type too, and `Nothing?` holds `null`.
#[test]
fn a_declared_nothing_is_a_subtype_of_anything() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let nothing = applied_ty(db.db(), make_type_id(db.db(), "kotlin", "Nothing"), &[]);
    let string = applied_ty(db.db(), make_type_id(db.db(), "kotlin", "String"), &[]);
    assert!(chk.is_subtype(nothing, int_ty(db.db())));
    assert!(chk.is_subtype(nothing, string));
    assert!(!chk.is_subtype(string, nothing));
    let or_null = nullable_ty(nothing, db.db());
    assert!(!chk.is_subtype(or_null, string));
    assert!(chk.is_subtype(or_null, nullable_ty(string, db.db())));
}

#[test]
fn nullable_never_is_not_a_subtype_of_a_not_null_type() {
    // `Never + Nullable` is the type of the `null` literal (JLS §4.1). It
    // converts to every reference type that admits null, but never to a
    // primitive — and Kotlin's `Nothing?` is not a `String`. Bottom-ness does
    // not exempt a type from the nullability check.
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(!chk.is_subtype(never_nullable(db.db()), int_ty(db.db())));
    assert!(!chk.is_subtype(never_nullable(db.db()), object_ty(db.db())));
    // Reference targets that admit null still accept it.
    assert!(chk.is_subtype(
        never_nullable(db.db()),
        nullable_ty(object_ty(db.db()), db.db())
    ));
    assert!(chk.is_subtype(
        never_nullable(db.db()),
        unknown_ty(object_ty(db.db()), db.db())
    ));
    // A non-null `Nothing` (a `throw` expression) is still bottom everywhere.
    assert!(chk.is_subtype(never_ty(db.db()), int_ty(db.db())));
}

// ── Rule 4: Top (Object) ──────────────────────────────────────────────

#[test]
fn applied_reference_is_subtype_of_object() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let string_id = make_type_id(db.db(), "java.lang", "String");
    let string_ty = applied_ty(db.db(), string_id, &[]);
    assert!(chk.is_subtype(string_ty, object_ty(db.db())));
}

#[test]
fn primitive_is_not_subtype_of_object() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(!chk.is_subtype(int_ty(db.db()), object_ty(db.db())));
}

#[test]
fn object_is_not_subtype_of_primitive() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(!chk.is_subtype(object_ty(db.db()), int_ty(db.db())));
}

// ── Rule 5: Nullability ───────────────────────────────────────────────

#[test]
fn not_null_is_subtype_of_nullable() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    assert!(chk.is_subtype(s, nullable_ty(s, db.db())));
}

#[test]
fn not_null_is_subtype_of_unknown() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    assert!(chk.is_subtype(s, unknown_ty(s, db.db())));
}

#[test]
fn unknown_is_subtype_of_nullable() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let u = unknown_ty(s, db.db());
    assert!(chk.is_subtype(u, nullable_ty(s, db.db())));
}

#[test]
fn nullable_is_not_subtype_of_not_null() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    assert!(!chk.is_subtype(nullable_ty(s, db.db()), s));
}

// ── Rule 8: Array covariance ──────────────────────────────────────────

#[test]
fn array_covariance_same_elem() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let a = Type::new(db.db(), TypeKind::Array(s), Nullability::NotNull);
    let b = Type::new(db.db(), TypeKind::Array(s), Nullability::NotNull);
    assert!(chk.is_subtype(a, b));
}

// ── Rule 10: Intersection ─────────────────────────────────────────────

#[test]
fn intersection_left_is_subtype_of_component() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let o = object_ty(db.db());
    let intersection = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([s, o])),
        Nullability::NotNull,
    );
    assert!(chk.is_subtype(intersection, o));
}

#[test]
fn intersection_is_subtype_of_target_via_any_one_component() {
    // JLS §4.9: an intersection type's instances are instances of every
    // component, so `A & B <: T` holds as soon as *one* component is a
    // subtype of `T` — unlike the mirror direction (`T <: A & B`), which
    // needs *every* component.
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let a = applied_ty(
        db.db(),
        make_type_id(db.db(), "org.mockito", "ArgumentMatcher"),
        &[],
    );
    let b = applied_ty(
        db.db(),
        make_type_id(
            db.db(),
            "org.mockito.internal.matchers",
            "ContainsExtraTypeInfo",
        ),
        &[],
    );
    let intersection = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([a, b])),
        Nullability::NotNull,
    );
    assert!(chk.is_subtype(intersection, a));
}

#[test]
fn type_is_subtype_of_intersection_only_if_subtype_of_all() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let o = object_ty(db.db());
    let intersection = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([s, o])),
        Nullability::NotNull,
    );
    // String <: String && String <: Object -> true
    assert!(chk.is_subtype(s, intersection));
}

// ── Unit and void ──────────────────────────────────────────────────────

fn kotlin_unit_applied_ty<'db>(db: &'db dyn Db) -> Type<'db> {
    applied_ty(db, make_type_id(db, "kotlin", "Unit"), &[])
}

#[test]
fn java_void_and_kotlin_unit_are_unrelated() {
    let db = new_db();
    let (void, unit) = (unit_ty(db.db()), kotlin_unit_applied_ty(db.db()));
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(!chk.is_assignable(void, unit));
    assert!(!chk.is_assignable(unit, void));
}

#[test]
fn unit_does_not_bridge_to_unrelated_applied_type() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let string_ty = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    assert!(!chk.is_subtype(unit_ty(db.db()), string_ty));
    assert!(!chk.is_subtype(string_ty, unit_ty(db.db())));
}

// ── Rule 11: Function types ───────────────────────────────────────────

#[test]
fn function_covariant_return() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let o = object_ty(db.db());
    // (Int) -> String <: (Int) -> Object
    let sub_fn = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([int_ty(db.db())]),
            ret: s,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let sup_fn = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([int_ty(db.db())]),
            ret: o,
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert!(chk.is_subtype(sub_fn, sup_fn));
}

#[test]
fn function_contravariant_params() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let o = object_ty(db.db());
    // (Object) -> String <: (String) -> String
    let sub_fn = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([o]),
            ret: s,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let sup_fn = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([s]),
            ret: s,
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert!(chk.is_subtype(sub_fn, sup_fn));
}

#[test]
fn function_param_count_mismatch() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let sub_fn = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([int_ty(db.db())]),
            ret: int_ty(db.db()),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let sup_fn = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: int_ty(db.db()),
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert!(!chk.is_subtype(sub_fn, sup_fn));
}

// ── Rule 12: Flexible ─────────────────────────────────────────────────

#[test]
fn flexible_lower_is_supertype() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    // Flexible(int, object) <: int via lower bound
    let flex = Type::new(
        db.db(),
        TypeKind::Flexible {
            lower: int_ty(db.db()),
            upper: object_ty(db.db()),
        },
        Nullability::NotNull,
    );
    assert!(chk.is_subtype(flex, int_ty(db.db())));
}

#[test]
fn flexible_upper_is_subtype_bound() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    // String <: Flexible(byte, Object) via String <: Object (upper bound)
    let flex = Type::new(
        db.db(),
        TypeKind::Flexible {
            lower: byte_ty(db.db()),
            upper: object_ty(db.db()),
        },
        Nullability::NotNull,
    );
    assert!(chk.is_subtype(s, flex));
}

// ── Top, bottom and rigid types ───────────────────────────────────────

#[test]
fn nullability_and_rigid_variables_decide_the_top_level_relation() {
    let db = new_db();
    let db = db.db();
    let owner = make_type_id(db, "p", "Owner");
    let variable = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let string = applied_ty(db, make_type_id(db, "java.lang", "String"), &[]);
    let any = applied_ty(db, make_type_id(db, "kotlin", "Any"), &[]);
    let nullable_string = nullable_ty(string, db);
    let mut chk = SubtypeChecker::with_rigid(db, ClassViewKey::POOL, FxHashSet::from_iter([owner]));
    for (case, sub, sup, expected) in [
        ("nullable identity", nullable_string, nullable_string, true),
        ("Java top", int_ty(db), object_ty(db), false),
        ("Kotlin top", nullable_string, any, false),
        ("nullable target", string, nullable_string, true),
        ("non-null target", nullable_string, string, false),
        ("nullable bottom", never_nullable(db), nullable_string, true),
        ("rigid variable", variable, variable, true),
        ("primitive target", never_nullable(db), int_ty(db), false),
    ] {
        assert_eq!(chk.is_subtype(sub, sup), expected, "rigid: {case}");
    }
}

#[test]
fn rigid_type_variables_stay_rigid_inside_invariant_arrays() {
    let db = new_db();
    let db = db.db();
    let owner = make_type_id(db, "p", "Owner");
    let list = make_type_id(db, "java.util", "List");
    let variable = |index| {
        Type::new(
            db,
            TypeKind::TypeParam { owner, index },
            Nullability::NotNull,
        )
    };
    let string = applied_ty(db, make_type_id(db, "java.lang", "String"), &[]);
    let array = |element| Type::new(db, TypeKind::Array(element), Nullability::NotNull);
    let arg = |element| applied_ty(db, list, &[TypeArg::Invariant(element)]);
    let t = variable(0);
    let rigid = FxHashSet::from_iter([owner]);
    // An invariant array argument cannot change its element type or rank.
    let cases = [
        ("class element", array(t), array(string)),
        (
            "nested class element",
            array(array(t)),
            array(array(string)),
        ),
        ("primitive element", array(t), array(int_ty(db))),
        ("different rank, class", array(t), array(array(string))),
        ("different rank, rigid variable", array(t), array(array(t))),
        ("bare rigid variable", t, array(string)),
    ];
    for (mode, mut chk) in [
        (
            "rigid",
            SubtypeChecker::with_rigid(db, ClassViewKey::POOL, rigid.clone()),
        ),
        (
            "strict",
            SubtypeChecker::with_rigid(db, ClassViewKey::POOL, rigid.clone()).strict(),
        ),
        (
            "distinct",
            SubtypeChecker::with_distinct_rigid(db, ClassViewKey::POOL, rigid.clone()),
        ),
    ] {
        for (case, a, b) in cases {
            assert!(!chk.is_subtype(arg(a), arg(b)), "{mode}: {case}, forward");
            assert!(!chk.is_subtype(arg(b), arg(a)), "{mode}: {case}, reverse");
        }
        assert!(
            chk.is_subtype(arg(array(t)), arg(array(t))),
            "{mode}: same variable"
        );
    }
    let mut chk = SubtypeChecker::with_distinct_rigid(db, ClassViewKey::POOL, rigid);
    assert!(
        !chk.is_subtype(arg(array(t)), arg(array(variable(1)))),
        "distinct: different rigid variables"
    );
    let mut chk = SubtypeChecker::new(db, ClassViewKey::POOL);
    assert!(
        chk.is_subtype(arg(array(t)), arg(array(string))),
        "unresolved: non-rigid type parameter can meet a class element"
    );
}

#[test]
fn rigid_invariant_arguments_reject_concrete_types() {
    let mut db = new_db();
    let (_, file) = db.add_kotlin("class Owner<T>");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let owner = make_type_id(db, "p", "Owner");
    let list = make_type_id(db, "kotlin.collections", "MutableList");
    let t = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let string = applied_ty(db, make_type_id(db, "kotlin", "String"), &[]);
    let of_kind = |kind| Type::new(db, kind, Nullability::NotNull);
    let arg = |element| applied_ty(db, list, &[TypeArg::Invariant(element)]);
    let function = of_kind(TypeKind::Function {
        receiver: None,
        params: Box::new([]),
        ret: unit_ty(db),
        suspend: false,
    });
    let cases = [
        ("class", string),
        ("primitive", int_ty(db)),
        ("function", function),
        (
            "intersection",
            of_kind(TypeKind::Intersection(Box::new([string, object_ty(db)]))),
        ),
        ("unit", unit_ty(db)),
        ("bottom", never_ty(db)),
        (
            "integer literal",
            of_kind(TypeKind::IntegerLiteral(IntegerConstant {
                value: Some(1),
                unsigned: false,
            })),
        ),
        (
            "flexible",
            of_kind(TypeKind::Flexible {
                lower: string,
                upper: nullable_ty(string, db),
            }),
        ),
        (
            "capture",
            of_kind(TypeKind::Captured {
                owner: list,
                index: 0,
                upper: object_ty(db),
                lower: None,
                site: CaptureSite::Receiver,
                siblings: Box::default(),
            }),
        ),
    ];
    let rigid = FxHashSet::from_iter([owner]);
    for (mode, mut chk) in [
        ("rigid", SubtypeChecker::with_rigid(db, view, rigid.clone())),
        (
            "strict",
            SubtypeChecker::with_rigid(db, view, rigid.clone()).strict(),
        ),
        (
            "distinct",
            SubtypeChecker::with_distinct_rigid(db, view, rigid.clone()),
        ),
    ] {
        for (case, concrete) in cases {
            assert!(
                !chk.is_subtype(arg(t), arg(concrete)),
                "{mode}: {case}, forward"
            );
            assert!(
                !chk.is_subtype(arg(concrete), arg(t)),
                "{mode}: {case}, reverse"
            );
        }
        for (case, unresolved) in [
            ("error", error_ty(db)),
            ("inference variable", postponed_ty(db, 0)),
            (
                "non-rigid variable",
                of_kind(TypeKind::TypeParam {
                    owner: list,
                    index: 0,
                }),
            ),
        ] {
            assert!(
                chk.is_subtype(arg(t), arg(unresolved)),
                "{mode}: {case}, forward"
            );
            assert!(
                chk.is_subtype(arg(unresolved), arg(t)),
                "{mode}: {case}, reverse"
            );
        }
    }
}
