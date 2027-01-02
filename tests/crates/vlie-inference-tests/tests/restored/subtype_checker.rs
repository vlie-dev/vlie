// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-inference-bodies/src/subtype_checker/tests.rs`.

// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::infer_compat::subtype_checker::*;
use crate::prelude::*;
use vlie_declaration_index::ClassViewKey;
use vlie_salsa::{DeclOrigin, FqName, TestDb};
use vlie_type_model::{PrimitiveType, TypeArg};

fn new_db() -> TestDb {
    TestDb::new()
}

fn error_ty<'db>(db: &'db dyn Db) -> Type<'db> {
    Type::new_error(db)
}

fn postponed_ty<'db>(db: &'db dyn Db, raw: u32) -> Type<'db> {
    Type::new(
        db,
        TypeKind::InferVar {
            id: vlie_type_model::InferVarId::new(raw),
            flavour: vlie_type_model::InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    )
}

fn never_ty<'db>(db: &'db dyn Db) -> Type<'db> {
    Type::new_never(db, Nullability::NotNull)
}

fn never_nullable<'db>(db: &'db dyn Db) -> Type<'db> {
    Type::new_never(db, Nullability::Nullable)
}

fn unit_ty<'db>(db: &'db dyn Db) -> Type<'db> {
    Type::new_unit(db)
}

fn int_ty<'db>(db: &'db dyn Db) -> Type<'db> {
    Type::new_primitive(db, PrimitiveType::Int)
}

fn byte_ty<'db>(db: &'db dyn Db) -> Type<'db> {
    Type::new_primitive(db, PrimitiveType::Byte)
}

fn char_ty<'db>(db: &'db dyn Db) -> Type<'db> {
    Type::new_primitive(db, PrimitiveType::Char)
}

fn applied_ty<'db>(db: &'db dyn Db, base: TypeId<'db>, args: &[TypeArg<'db>]) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::from(args),
            outer: None,
        },
        Nullability::NotNull,
    )
}

fn nullable_ty<'db>(ty: Type<'db>, db: &'db dyn Db) -> Type<'db> {
    Type::new(db, ty.kind(db).clone(), Nullability::Nullable)
}

fn unknown_ty<'db>(ty: Type<'db>, db: &'db dyn Db) -> Type<'db> {
    Type::new(db, ty.kind(db).clone(), Nullability::Unknown)
}

fn make_type_id<'db>(db: &'db dyn Db, package: &str, name: &str) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments(package, &[name]),
    )
}

fn object_id<'db>(db: &'db dyn Db) -> TypeId<'db> {
    make_type_id(db, "java.lang", "Object")
}

fn object_ty<'db>(db: &'db dyn Db) -> Type<'db> {
    applied_ty(db, object_id(db), &[])
}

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
            site: vlie_type_model::CaptureSite::Expression(0),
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

/// A bound written `in` or `out` is checked as the same type by itself is:
/// kotlinc rejects a `(Mutable)List<List<String?>!>!` for a
/// `List<List<String>>` and takes a `(Mutable)List<(Mutable)List<String!>!>!`.
#[test]
fn a_bound_takes_either_nullness_only_where_the_platform_left_it_open() {
    let mut db = new_db();
    let (_, file) = db.add_java("class Item {} class Box<T> {}");
    db.seal_workspace();
    let db = db.db();
    let class = |name, args: &[_]| {
        let name = FqName::from_segments("", &[name]);
        applied_ty(db, TypeId::new(db, DeclOrigin::Source(file), name), args)
    };
    let item = class("Item", &[]);
    let java = ClassViewKey::of_file(db, file);
    for (view, element, fits) in [
        (ClassViewKey::POOL, item, true),
        (ClassViewKey::POOL, unknown_ty(item, db), true),
        (ClassViewKey::POOL, nullable_ty(item, db), false),
        (java, unknown_ty(item, db), true),
        // An annotation makes no other type of it in Java (JLS 4.10).
        (java, nullable_ty(item, db), true),
    ] {
        let platform = unknown_ty(class("Box", &[TypeArg::Invariant(element)]), db);
        let wanted = class("Box", &[TypeArg::Invariant(item)]);
        for (source, target) in [
            (TypeArg::Invariant(platform), TypeArg::Covariant(wanted)),
            (TypeArg::Covariant(platform), TypeArg::Covariant(wanted)),
            (TypeArg::Invariant(wanted), TypeArg::Contravariant(platform)),
            (
                TypeArg::Contravariant(wanted),
                TypeArg::Contravariant(platform),
            ),
        ] {
            let case = format!("{source:?} in {target:?}");
            let (sub, sup) = (class("Box", &[source]), class("Box", &[target]));
            assert_eq!(
                SubtypeChecker::new(db, view).is_assignable(sub, sup),
                fits,
                "{case} for an element {:?} in {view:?}",
                element.nullability(db)
            );
        }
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
// `TypeKind::Postponed` is a live PCLA variable minted on the ordinary call-
// inference path (see `vlie_inference_bodies::walk::func::generic_param_types`);
// subtyping treats it like `Error` so an unsolved variable never trips a
// false subtype violation.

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
    // needs *every* component. `ArgumentMatcher & ContainsExtraTypeInfo`
    // (Mockito's own instanceof-narrowed type) must still satisfy a plain
    // `ArgumentMatcher` parameter even though `ContainsExtraTypeInfo` is
    // unrelated to it.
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
    // String <: String && String <: Object → true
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

// ── Top, bottom and rigid types ───────────────────────────────────────────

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
            of_kind(TypeKind::IntegerLiteral(vlie_type_model::IntegerConstant {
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
                site: vlie_type_model::CaptureSite::Receiver,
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

// ── Assignability: widening ───────────────────────────────────────────

#[test]
fn assignable_int_to_long() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(chk.is_assignable(
        int_ty(db.db()),
        Type::new_primitive(db.db(), PrimitiveType::Long)
    ));
}

#[test]
fn assignable_byte_to_int() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(chk.is_assignable(byte_ty(db.db()), int_ty(db.db())));
}

#[test]
fn assignable_char_to_int() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(chk.is_assignable(char_ty(db.db()), int_ty(db.db())));
}

#[test]
fn not_assignable_int_to_byte() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(!chk.is_assignable(int_ty(db.db()), byte_ty(db.db())));
}

#[test]
fn not_assignable_long_to_int() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(!chk.is_assignable(
        Type::new_primitive(db.db(), PrimitiveType::Long),
        int_ty(db.db())
    ));
}

// ── Assignability: boxing ─────────────────────────────────────────────

#[test]
fn assignable_int_to_integer() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let integer_id = make_type_id(db.db(), "java.lang", "Integer");
    let integer_ty = applied_ty(db.db(), integer_id, &[]);
    assert!(chk.is_assignable(int_ty(db.db()), integer_ty));
}

#[test]
fn assignable_integer_to_int() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let integer_id = make_type_id(db.db(), "java.lang", "Integer");
    let integer_ty = applied_ty(db.db(), integer_id, &[]);
    assert!(chk.is_assignable(integer_ty, int_ty(db.db())));
}

#[test]
fn assignable_integer_to_long_via_unboxing_then_widening() {
    // JLS §5.3: method invocation conversion permits an unboxing conversion
    // optionally followed by a widening primitive conversion, so an
    // `Integer` argument satisfies a `long` parameter. Only the
    // exact-primitive unboxing (`Integer` → `int`) was modeled, so vavr's
    // `nameScore(String, long)` called with a boxed `Integer` read as a
    // type mismatch.
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let integer_ty = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "Integer"), &[]);
    assert!(
        chk.is_assignable(
            integer_ty,
            Type::new_primitive(db.db(), PrimitiveType::Long)
        ),
        "Integer must be assignable to long by unboxing then widening"
    );
}

#[test]
fn integer_is_not_assignable_to_a_narrower_primitive() {
    // The companion soundness check: widening only goes one way. `Integer`
    // unboxes to `int`, which does not widen to `short`.
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let integer_ty = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "Integer"), &[]);
    assert!(
        !chk.is_assignable(
            integer_ty,
            Type::new_primitive(db.db(), PrimitiveType::Short)
        ),
        "Integer must not be assignable to short — int does not widen to short"
    );
}

#[test]
fn assignable_int_to_unbounded_type_param_via_boxing() {
    // A primitive can never satisfy a bare type variable via subtyping
    // alone (`check_subtype`'s `TypeParam`-mirror rule now rejects it) —
    // autoboxing is required first, and boxing is a loose-invocation-only
    // conversion. `is_assignable` (the loose/boxing-aware relation) must
    // still accept an `int` argument where an unbound `<T>` parameter is
    // declared, exactly as it does for a concrete class target — the
    // JLS-correct outcome for a generic method like `<T> void accept(T t)`
    // called with a primitive argument.
    let mut db = new_db();
    db.add_java("class Box<T> {}");
    db.seal_workspace();
    let index = vlie_declaration_index::workspace_type_index(db.db());
    let box_id = index.lookup("", "Box").first().copied().unwrap();
    let t_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: box_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(chk.is_assignable(int_ty(db.db()), t_ty));
}

#[test]
fn assignable_int_to_object_via_boxing_then_upcast() {
    // JLS §5.2: a boxing conversion composes with a following widening
    // reference conversion — `int` boxes to `Integer`, which then upcasts to
    // `Object` — so an `int` argument must be assignable wherever `Object`
    // is expected (e.g. an `Object...` vararg element), not just the exact
    // `Integer` wrapper.
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let object_ty = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "Object"), &[]);
    assert!(chk.is_assignable(int_ty(db.db()), object_ty));
}

// ── Assignability: platform coercion ──────────────────────────────────

#[test]
fn assignable_unknown_to_not_null() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let unknown = unknown_ty(s, db.db());
    assert!(chk.is_assignable(unknown, s));
}

// ── Assignability: SAM conversion ─────────────────────────────────────

#[test]
fn sam_conversion_function_to_fun_interface() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let fn_ty = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([int_ty(db.db())]),
            ret: int_ty(db.db()),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let runnable_id = make_type_id(db.db(), "java.lang", "Runnable");
    let runnable_ty = applied_ty(db.db(), runnable_id, &[]);
    // `make_type_id` uses `DeclOrigin::Error`, so `type_decl` returns an
    // error decl whose kind is neither Interface nor FunInterface — SAM
    // conversion correctly doesn't fire for unresolvable synthetic TypeIds.
    assert!(!chk.is_assignable(fn_ty, runnable_ty));
}

#[test]
fn sam_conversion_function_to_plain_java_interface() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    let (_sf, file_id) = db.add_java("interface Greeter { String greet(String name); }");
    db.seal_workspace();
    let greeter_id = TypeId::new(
        db.db(),
        DeclOrigin::Source(file_id),
        FqName::from_segments("", &["Greeter"]),
    );
    let greeter_ty = applied_ty(db.db(), greeter_id, &[]);
    let fn_ty = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([error_ty(db.db())]),
            ret: error_ty(db.db()),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        chk.is_assignable(fn_ty, greeter_ty),
        "Function type must be SAM-assignable to a plain Java single-abstract-method interface"
    );
}

#[test]
fn sam_conversion_rejected_for_multi_abstract_java_interface() {
    let mut db = TestDb::new();
    let (_sf, file_id) = db.add_java("interface Multi { void a(); void b(); }");
    db.seal_workspace();
    let multi_id = TypeId::new(
        db.db(),
        DeclOrigin::Source(file_id),
        FqName::from_segments("", &["Multi"]),
    );
    let multi_ty = applied_ty(db.db(), multi_id, &[]);
    let fn_ty = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: Type::new_unit(db.db()),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        !chk.is_assignable(fn_ty, multi_ty),
        "Function type must NOT be SAM-assignable to an interface with two abstract methods"
    );
}

#[test]
fn sam_conversion_rejected_when_the_functional_interfaces_arity_differs() {
    let mut db = TestDb::new();
    let (_sf, file_id) = db.add_java("interface OneArg { String call(String a); }");
    db.seal_workspace();
    let one_arg_id = TypeId::new(
        db.db(),
        DeclOrigin::Source(file_id),
        FqName::from_segments("", &["OneArg"]),
    );
    let one_arg_ty = applied_ty(db.db(), one_arg_id, &[]);
    // A concrete `Function` value with a 2-param shape must not SAM-convert
    // to a single-abstract-method interface whose abstract method takes 1
    // param, even though both have exactly one abstract method — arity must
    // match too, not just the abstract-method count.
    let fn_ty = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([error_ty(db.db()), error_ty(db.db())]),
            ret: error_ty(db.db()),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        !chk.is_assignable(fn_ty, one_arg_ty),
        "a 2-param Function type must NOT be SAM-assignable to a 1-param functional interface"
    );
}

#[test]
fn sam_conversion_ignores_a_redeclared_object_public_method() {
    // `Comparator<T>`'s own real shape: `boolean equals(Object obj)`
    // re-declared purely to attach Javadoc, alongside the genuine single
    // abstract method `compare`. Per JLS §9.8, a method matching one of
    // `Object`'s public instance methods by signature never counts towards
    // a functional interface's "exactly one abstract method" rule — every
    // class already provides a concrete `equals` from `Object`.
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (_sf, file_id) = db
        .add_java("interface Cmp { int compare(Object a, Object b); boolean equals(Object obj); }");
    db.seal_workspace();
    let cmp_id = TypeId::new(
        db.db(),
        DeclOrigin::Source(file_id),
        FqName::from_segments("", &["Cmp"]),
    );
    let cmp_ty = applied_ty(db.db(), cmp_id, &[]);
    let fn_ty = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([error_ty(db.db()), error_ty(db.db())]),
            ret: int_ty(db.db()),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        chk.is_assignable(fn_ty, cmp_ty),
        "a 2-param Function type must SAM-convert to a Comparator-shaped interface \
         despite its re-declared `equals` looking like a second abstract method"
    );
}

#[test]
fn sam_rule_decides_which_interfaces_a_function_value_converts_to() {
    // Java converts a lambda to any interface with one abstract method (JLS
    // 9.8) that isn't sealed; Kotlin only to a `fun interface` or a Java
    // interface, as kotlinc rejects `val p: Plain = { }` for a Kotlin
    // `interface Plain`, and from kotlinc 2.5.0 on to no sealed one.
    let mut db = TestDb::new();
    let (_sf, kotlin) = db.add_kotlin(
        "interface Plain { fun run() }\n\
         fun interface Task { fun run() }\n\
         interface InheritedPlain : Plain\n\
         fun interface InheritedTask : Plain\n\
         interface PlainJavaBacked : Job\n\
         fun interface JavaBackedTask : Job",
    );
    let (_sf, java) = db.add_java(
        "interface Job { void run(); }\n\
         sealed interface Shape permits Open { void run(); }\n\
         non-sealed interface Open extends Shape {}",
    );
    db.seal_workspace();
    let target = |file, name| {
        let id = TypeId::new(
            db.db(),
            DeclOrigin::Source(file),
            FqName::from_segments("", &[name]),
        );
        applied_ty(db.db(), id, &[])
    };
    let lambda = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: unit_ty(db.db()),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let cases = [
        (kotlin, "Plain", SamRule::Java, true),
        (kotlin, "Plain", SamRule::Kotlin, false),
        (kotlin, "Task", SamRule::Java, true),
        (kotlin, "Task", SamRule::Kotlin, true),
        (kotlin, "InheritedPlain", SamRule::Java, true),
        (kotlin, "InheritedPlain", SamRule::Kotlin, false),
        (kotlin, "InheritedTask", SamRule::Kotlin, true),
        (kotlin, "PlainJavaBacked", SamRule::Java, true),
        (kotlin, "PlainJavaBacked", SamRule::Kotlin, false),
        (kotlin, "JavaBackedTask", SamRule::Kotlin, true),
        (java, "Job", SamRule::Java, true),
        (java, "Job", SamRule::Kotlin, true),
        (java, "Job", SamRule::KotlinUnsealed, true),
        (java, "Shape", SamRule::Java, false),
        (java, "Shape", SamRule::Kotlin, true),
        (java, "Shape", SamRule::KotlinUnsealed, false),
        (java, "Open", SamRule::KotlinUnsealed, true),
        (kotlin, "Plain", SamRule::KotlinUnsealed, false),
        (kotlin, "Task", SamRule::KotlinUnsealed, true),
    ];
    for (file, name, rule, converts) in cases {
        let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL).with_sam_rule(rule);
        let ty = target(file, name);
        let TypeKind::Applied { base, .. } = ty.kind(db.db()) else {
            panic!("expected applied target");
        };
        let decl = vlie_declaration_index::type_decl_in(db.db(), ClassViewKey::POOL, *base);
        assert_eq!(
            chk.is_assignable(lambda, ty),
            converts,
            "target: {name}, rule: {rule:?}, kind: {:?}, interfaces: {:?}, superclass: {:?}, shape: {:?}",
            decl.kind(db.db()),
            vlie_name_resolution::resolved_interfaces_in(db.db(), ClassViewKey::POOL, *base),
            vlie_name_resolution::resolved_superclass_in(db.db(), ClassViewKey::POOL, *base),
            functional_shape(db.db(), ClassViewKey::POOL, *base, rule),
        );
    }
}

#[test]
fn the_compiler_version_selects_the_kotlin_sam_rule() {
    use vlie_core::{KotlinCompilerVersion, KotlinVersion, Language, TargetVersions};
    let rule = |language, kotlin, compiler| {
        let versions = TargetVersions {
            kotlin,
            kotlin_compiler: compiler,
            ..TargetVersions::default()
        };
        SamRule::of(language, &versions)
    };
    let v2_2 = KotlinVersion::V2_2;
    let older = Some(KotlinCompilerVersion::new(2, 4, 21));
    let newer = Some(KotlinCompilerVersion::new(2, 5, 0));
    assert_eq!(rule(Language::Kotlin, v2_2, older), SamRule::Kotlin);
    assert_eq!(rule(Language::Kotlin, v2_2, newer), SamRule::KotlinUnsealed);
    assert_eq!(
        rule(Language::KotlinScript, v2_2, None),
        SamRule::KotlinUnsealed
    );
    assert_eq!(
        rule(Language::Kotlin, KotlinVersion::V2_1, None),
        SamRule::Kotlin
    );
    assert_eq!(rule(Language::Java, v2_2, older), SamRule::Java);
}

#[test]
fn sam_shape_counts_mixed_language_primitive_overrides() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Integer {}");
    let (_, java) = db.add_java(
        "interface IntOp { int apply(int x); }\n\
         interface BoxedOp { Integer apply(Integer x); }\n\
         interface ArrayOp { int apply(int[] x); }\n\
         interface Both { int apply(int x); Integer apply(Integer x); }",
    );
    let (_, kotlin) = db.add_kotlin(
        "fun interface KInt : IntOp { override fun apply(x: Int): Int }\n\
         fun interface KBox : BoxedOp { override fun apply(x: Int?): Int? }\n\
         fun interface KNonNullBox : BoxedOp { override fun apply(x: Int): Int }\n\
         fun interface KArray : ArrayOp { override fun apply(x: IntArray): Int }\n\
         fun interface KBoth : Both { override fun apply(x: Int): Int }\n\
         interface KBase { fun apply(x: Int): Int }\n\
         fun interface Mixed : KBase, BoxedOp",
    );
    db.seal_workspace();
    let id = |file, name| {
        TypeId::new(
            db.db(),
            DeclOrigin::Source(file),
            FqName::from_segments("", &[name]),
        )
    };
    for (name, expected) in [
        ("KInt", "Int"),
        ("KBox", "java.lang.Integer"),
        ("KNonNullBox", "Int"),
        ("KArray", "Int[]"),
        ("KBoth", "Int"),
    ] {
        let owner = id(kotlin, name);
        assert_eq!(
            vlie_type_relations::member_parameters::erased_parameter_names(
                db.db(),
                ClassViewKey::POOL,
                owner,
                owner,
                0
            ),
            Some(Box::from([expected.to_owned()])),
            "erasure of {name}"
        );
        assert!(
            matches!(
                functional_shape(db.db(), ClassViewKey::POOL, owner, SamRule::Kotlin),
                Some(FunctionalShape::Functional { .. })
            ),
            "{name}"
        );
    }
    for (name, nullable, expected) in [
        ("Int", Nullability::NotNull, "Int"),
        ("Int", Nullability::Nullable, "java.lang.Integer"),
        ("Int", Nullability::Unknown, "java.lang.Integer"),
        ("IntArray", Nullability::NotNull, "Int[]"),
        ("IntArray", Nullability::Nullable, "Int[]"),
    ] {
        let ty = crate::infer_compat::kotlin_view::kotlin_class(
            db.db(),
            ClassViewKey::POOL,
            name,
            Box::default(),
        )
        .unwrap();
        let ty = Type::new(db.db(), ty.kind(db.db()).clone(), nullable);
        assert_eq!(
            crate::infer_compat::parameter_erasure_name(db.db(), ClassViewKey::POOL, ty),
            Some(expected.to_owned())
        );
    }
    for owner in [id(java, "Both"), id(kotlin, "Mixed")] {
        assert_eq!(
            functional_shape(db.db(), ClassViewKey::POOL, owner, SamRule::Kotlin),
            Some(FunctionalShape::SeveralAbstracts)
        );
    }

    // `kotlin_member_type` keeps Java's primitive vs wrapper distinction
    // (including `@NonNull Integer`) for JVM erasure comparisons in a Kotlin view.
    let (_, annotated) = db.add_java(
        "package j;\n\
         public @interface NonNull {}\n\
         public interface AnnotatedBoxedOp {\n    \
         int prim(int value);\n    \
         Integer boxed(Integer value);\n    \
         @NonNull Integer nonNullBoxed(@NonNull Integer value);\n\
         }",
    );
    db.seal_workspace();
    let kotlin_view = ClassViewKey::of_file(db.db(), kotlin);
    let boxed_op = TypeId::new(
        db.db(),
        DeclOrigin::Source(annotated),
        FqName::from_segments("j", &["AnnotatedBoxedOp"]),
    );
    let receiver = Type::new(
        db.db(),
        TypeKind::Applied {
            base: boxed_op,
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let tree = vlie_declaration_index::declarations_in(
        db.db(),
        kotlin_view,
        db.db().lookup_file(annotated).unwrap(),
    );
    let cls = vlie_declaration_index::class_item_for_fqn(tree, &boxed_op.fqn(db.db())).unwrap();
    let erased_param = |method_name: &str| {
        let param_ref = cls
            .members
            .iter()
            .find_map(|m| match m {
                vlie_item_tree::MemberItem::Method(f) if f.name.as_str() == method_name => {
                    Some(&f.params[0].type_ref)
                }
                _ => None,
            })
            .unwrap();
        let ty = crate::infer_compat::kotlin_member_type(db.db(), kotlin_view, receiver, param_ref)
            .unwrap();
        crate::infer_compat::parameter_erasure_name(db.db(), kotlin_view, ty)
    };
    assert_eq!(erased_param("prim").as_deref(), Some("Int"));
    assert_eq!(erased_param("boxed").as_deref(), Some("java.lang.Integer"));
    assert_eq!(
        erased_param("nonNullBoxed").as_deref(),
        Some("java.lang.Integer")
    );
}

#[test]
fn sam_shape_preserves_nullable_and_definitely_non_null_parameter_erasures() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nopen class Any\nclass Int");
    db.add_java("package java.lang; public class Integer {}");
    let (_, file) = db.add_kotlin(
        "interface NullableGen<T> { fun take(x: T?) }\n\
         fun interface NullableSub : NullableGen<Int> { override fun take(x: Int?) }\n\
         interface DnnGen<T> { fun take(x: T & Any) }\n\
         fun interface DnnSub : DnnGen<Int?> { override fun take(x: Int) }\n\
         interface PlainGen<T> { fun take(x: T) }\n\
         fun interface PlainSub : PlainGen<Int?> { override fun take(x: Int?) }\n\
         typealias MaybeInt = Int?\n\
         interface AliasBase { fun take(x: MaybeInt) }\n\
         fun interface AliasSub : AliasBase { override fun take(x: Int?) }\n\
         interface MethodBounds { fun <T : Int> nullable(x: T?); fun <T : Int?> dnn(x: T & Any) }",
    );
    db.seal_workspace();
    let id = |name| {
        TypeId::new(
            db.db(),
            DeclOrigin::Source(file),
            FqName::from_segments("", &[name]),
        )
    };
    for (sub, base, expected) in [
        ("NullableSub", "NullableGen", "java.lang.Integer"),
        ("DnnSub", "DnnGen", "Int"),
        ("PlainSub", "PlainGen", "java.lang.Integer"),
        ("AliasSub", "AliasBase", "java.lang.Integer"),
    ] {
        let sub = id(sub);
        let base = id(base);
        for owner in [sub, base] {
            assert_eq!(
                crate::infer_compat::erased_parameter_names(
                    db.db(),
                    ClassViewKey::POOL,
                    sub,
                    owner,
                    0
                ),
                Some(Box::from([expected.to_owned()])),
                "erasure of {:?}",
                owner.fqn(db.db())
            );
        }
        assert!(matches!(
            functional_shape(db.db(), ClassViewKey::POOL, sub, SamRule::Kotlin),
            Some(FunctionalShape::Functional { .. })
        ));
    }
    let bounds = id("MethodBounds");
    for (index, expected) in [(0, "java.lang.Integer"), (1, "Int")] {
        assert_eq!(
            crate::infer_compat::erased_parameter_names(
                db.db(),
                ClassViewKey::POOL,
                bounds,
                bounds,
                index
            ),
            Some(Box::from([expected.to_owned()]))
        );
    }
}

#[test]
fn sam_classification_propagates_unknown_for_unreadable_override_erasure() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    let (_sf, file) = db.add_java(
        "interface Base { void run(String s); }\n\
         interface Known extends Base { void run(String s); }\n\
         interface BrokenOverride extends Base { void run(Missing m); }",
    );
    db.seal_workspace();
    let known = TypeId::new(
        db.db(),
        DeclOrigin::Source(file),
        FqName::from_segments("", &["Known"]),
    );
    let broken = TypeId::new(
        db.db(),
        DeclOrigin::Source(file),
        FqName::from_segments("", &["BrokenOverride"]),
    );
    assert_eq!(
        functional::sam_target(db.db(), ClassViewKey::POOL, known, SamRule::Java),
        functional::SamTarget::Known {
            arity: 1,
            suspend: false,
        }
    );
    assert_eq!(
        is_functional_interface(db.db(), ClassViewKey::POOL, known),
        Some(true)
    );
    assert_eq!(
        functional::sam_target(db.db(), ClassViewKey::POOL, broken, SamRule::Java),
        functional::SamTarget::Unknown
    );
    assert_eq!(
        is_functional_interface(db.db(), ClassViewKey::POOL, broken),
        None
    );
}

// ── Common supertype (LUB) ────────────────────────────────────────────

#[test]
fn common_supertype_same_type() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let result = chk.common_supertype(s, s);
    assert_eq!(result, s);
}

#[test]
fn common_supertype_error_transparent() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let result = chk.common_supertype(error_ty(db.db()), s);
    assert_eq!(result, s);
    let result = chk.common_supertype(s, error_ty(db.db()));
    assert_eq!(result, s);
}

#[test]
fn common_supertype_both_error() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let result = chk.common_supertype(error_ty(db.db()), error_ty(db.db()));
    assert_eq!(result, error_ty(db.db()));
}

#[test]
fn common_supertype_never_transparent() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let result = chk.common_supertype(never_ty(db.db()), s);
    assert_eq!(result, s);
}

#[test]
fn common_supertype_postponed_transparent() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let p = postponed_ty(db.db(), 0);
    let result = chk.common_supertype(p, s);
    assert_eq!(result, s);
    let result = chk.common_supertype(s, p);
    assert_eq!(result, s);
}

#[test]
fn common_supertype_unrelated_to_object() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let i = int_ty(db.db());
    let result = chk.common_supertype(s, i);
    assert_eq!(result.nullability(db.db()), Nullability::NotNull);
    assert!(matches!(result.kind(db.db()), TypeKind::Applied { .. }));
}

#[test]
fn common_supertype_string_and_nullable_string() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let s_nullable = nullable_ty(s, db.db());
    let result = chk.common_supertype(s, s_nullable);
    assert_eq!(result.nullability(db.db()), Nullability::Nullable);
}

/// Regression test: merging two invariant type-argument bindings for the
/// *same generic container* must not throw the whole merge to `Star` just
/// because one nested position carries no information yet — vavr's
/// `HashSetTest.shouldZipAllNonEmptyAndNil`-shaped false positive, where a
/// generic factory's own type parameter collected two bindings for a
/// `Tuple2<A, B>` argument: `Tuple2<Integer, Never>` (from `null`'s own
/// literal type) and `Tuple2<Integer, Object>` (from the declared
/// variable's expected context). Before this fix, `merge_type_arg` fell to
/// `Star` for *both* positions whenever the whole `Tuple2<...>` values
/// weren't `==`, discarding even the position where they trivially agree
/// (`Integer` on both sides) and the position where one side is a bare
/// `Never` placeholder `common_supertype` already knows how to absorb.
#[test]
fn common_supertype_merges_matching_invariant_positions_instead_of_starring_both() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let tuple2 = make_type_id(db.db(), "", "Tuple2");
    let integer = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "Integer"), &[]);
    let object = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "Object"), &[]);
    let a = applied_ty(
        db.db(),
        tuple2,
        &[
            TypeArg::Invariant(integer),
            TypeArg::Invariant(never_ty(db.db())),
        ],
    );
    let b = applied_ty(
        db.db(),
        tuple2,
        &[TypeArg::Invariant(integer), TypeArg::Invariant(object)],
    );
    let result = chk.common_supertype(a, b);
    let TypeKind::Applied { base, args, .. } = result.kind(db.db()) else {
        panic!("expected an Applied type, got {result:?}");
    };
    assert_eq!(*base, tuple2);
    assert_eq!(
        args.as_ref(),
        &[TypeArg::Invariant(integer), TypeArg::Invariant(object)],
        "position 0 (Integer == Integer) must merge to Integer, and \
         position 1 (Never vs Object) must yield to Object — neither \
         should collapse to Star, got {result:?}"
    );
}

/// Regression test: an unresolved marker (`Postponed`, `Error`, a bare
/// `TypeParam`) *nested* inside an invariant type-argument position must be
/// as lenient as one sitting directly in that position — vavr's
/// `HashMap.mapKeys` calling its own sibling `map(BiFunction<? super K,
/// ? super V, Tuple2<K2, V2>> mapper)`: the lambda argument's own type
/// carries `Tuple2<K2, Postponed>` against the candidate's declared
/// `Tuple2<K2, V2>`, and the whole overload read as inapplicable (`J11002`,
/// "no suitable method 'map' found") purely because the invariant case
/// compared the two whole `Applied` values for exact `kind` equality
/// instead of recursing argument-wise into the same per-position leniency
/// one level up already grants.
#[test]
fn nested_unresolved_marker_in_an_invariant_type_arg_stays_compatible() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let list = make_type_id(db.db(), "", "ListX");
    let tuple2 = make_type_id(db.db(), "", "Tuple2");
    let string = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let t1 = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: tuple2,
            index: 1,
        },
        Nullability::NotNull,
    );
    // `ListX<Tuple2<String, Postponed>>` vs `ListX<Tuple2<String, T1>>`.
    let with_postponed = applied_ty(
        db.db(),
        list,
        &[TypeArg::Invariant(applied_ty(
            db.db(),
            tuple2,
            &[
                TypeArg::Invariant(string),
                TypeArg::Invariant(postponed_ty(db.db(), 7)),
            ],
        ))],
    );
    let with_type_param = applied_ty(
        db.db(),
        list,
        &[TypeArg::Invariant(applied_ty(
            db.db(),
            tuple2,
            &[TypeArg::Invariant(string), TypeArg::Invariant(t1)],
        ))],
    );
    assert!(
        chk.is_subtype(with_postponed, with_type_param),
        "a nested Postponed marker must not manufacture a mismatch against \
         the candidate's own still-unsolved type parameter"
    );
}

/// Companion to the above: the recursion must stay *sound* — two genuinely
/// different concrete types nested in an invariant position are still
/// incompatible, exactly as before.
#[test]
fn nested_concrete_mismatch_in_an_invariant_type_arg_is_still_rejected() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let list = make_type_id(db.db(), "", "ListX");
    let tuple2 = make_type_id(db.db(), "", "Tuple2");
    let string = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let integer = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "Integer"), &[]);
    let nested = |snd| {
        applied_ty(
            db.db(),
            list,
            &[TypeArg::Invariant(applied_ty(
                db.db(),
                tuple2,
                &[TypeArg::Invariant(string), TypeArg::Invariant(snd)],
            ))],
        )
    };
    assert!(
        !chk.is_subtype(nested(integer), nested(string)),
        "ListX<Tuple2<String, Integer>> must still be incompatible with \
         ListX<Tuple2<String, String>> — invariant generics require the same \
         type, and the recursion must not weaken that"
    );
}

// ── Edge cases ────────────────────────────────────────────────────────

#[test]
fn not_subtype_primitive_vs_applied() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    assert!(!chk.is_subtype(int_ty(db.db()), s));
    assert!(!chk.is_subtype(s, int_ty(db.db())));
}

#[test]
fn not_subtype_unit_vs_applied() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    assert!(!chk.is_subtype(unit_ty(db.db()), s));
}

#[test]
fn not_subtype_unit_vs_primitive() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(!chk.is_subtype(unit_ty(db.db()), int_ty(db.db())));
}

#[test]
fn cycle_does_not_infinite_loop() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    // Self-check via identity (Rule 1) short-circuits before recursion
    assert!(chk.is_subtype(int_ty(db.db()), int_ty(db.db())));
}

#[test]
fn never_nullable_is_subtype_of_nullable_reference() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = nullable_ty(
        applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]),
        db.db(),
    );
    assert!(chk.is_subtype(never_nullable(db.db()), s));
}

/// JLS 4.10.4: two unrelated final classes that share two interfaces, one of
/// them generic, have the intersection of those two as their lub, the shape
/// of `lub(Integer, String)` with its `Serializable` and `Comparable`. The
/// generic one's argument, `I` on one side and `S` on the other, becomes `?
/// extends` their lub, whose own `Cmp` argument meets the merge of `Cmp<I>`
/// and `Cmp<S>` it is computing and becomes `?`: javac's `Cmp<? extends Ser &
/// Cmp<?>>`.
#[test]
fn jls_lub_of_unrelated_classes_is_the_intersection_of_shared_interfaces() {
    let mut db = new_db();
    db.add_java("interface Ser {}");
    db.add_java("interface Cmp<T> {}");
    db.add_java("final class I implements Ser, Cmp<I> {}");
    db.add_java("final class S implements Ser, Cmp<S> {}");
    db.seal_workspace();
    let index = vlie_declaration_index::workspace_type_index(db.db());
    let id = |name: &str| index.lookup("", name).first().copied().unwrap();
    let (i, s, ser, cmp) = (id("I"), id("S"), id("Ser"), id("Cmp"));
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let lub = chk.jls_lub(&[applied_ty(db.db(), i, &[]), applied_ty(db.db(), s, &[])]);
    let ser_ty = applied_ty(db.db(), ser, &[]);
    let inner = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([
            applied_ty(db.db(), cmp, &[TypeArg::Star]),
            ser_ty,
        ])),
        Nullability::NotNull,
    );
    let expected = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([
            applied_ty(db.db(), cmp, &[TypeArg::Covariant(inner)]),
            ser_ty,
        ])),
        Nullability::NotNull,
    );
    assert_eq!(lub, expected, "{lub:?}");
}

/// The Java declarations of the permutation tests below: `Integer`, `Long`
/// and `Short` under one `Number`, and generic lists of them.
fn number_lists(db: &mut TestDb) {
    db.add_java("interface Ser {}");
    db.add_java("abstract class Num implements Ser {}");
    db.add_java("interface Cmp<T> {}");
    db.add_java("final class Int extends Num implements Cmp<Int> {}");
    db.add_java("final class Lng extends Num implements Cmp<Lng> {}");
    db.add_java("final class Sht extends Num implements Cmp<Sht> {}");
    db.add_java("interface Lst<E> {}");
    db.seal_workspace();
}

/// Every ordering of `types`.
fn permutations<T: Copy>(types: &[T]) -> Vec<Vec<T>> {
    if types.len() <= 1 {
        return vec![types.to_vec()];
    }
    let mut out = Vec::new();
    for i in 0..types.len() {
        let mut rest = types.to_vec();
        let head = rest.remove(i);
        for mut tail in permutations(&rest) {
            tail.insert(0, head);
            out.push(tail);
        }
    }
    out
}

/// ADR-0703: the lub of a set gives one result for every order of its
/// operands, for three and for four operands, where folding pairwise gave
/// `Lst<? extends Num>` in one order and `Lst<?>` in another (RES-1076 F16,
/// q06a).
#[test]
fn jls_lub_gives_one_result_for_every_order_of_its_operands() {
    let mut db = new_db();
    number_lists(&mut db);
    let index = vlie_declaration_index::workspace_type_index(db.db());
    let id = |name: &str| index.lookup("", name).first().copied().unwrap();
    let class = |name: &str| applied_ty(db.db(), id(name), &[]);
    let list_of = |name: &str| applied_ty(db.db(), id("Lst"), &[TypeArg::Invariant(class(name))]);
    let lists = [
        list_of("Int"),
        list_of("Lng"),
        list_of("Num"),
        list_of("Sht"),
    ];
    let expected = applied_ty(db.db(), id("Lst"), &[TypeArg::Covariant(class("Num"))]);
    for operands in [&lists[..3], &lists[..]] {
        for order in permutations(operands) {
            let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
            assert_eq!(chk.jls_lub(&order), expected, "order {order:?}");
        }
    }
    let classes = [class("Int"), class("Lng"), class("Sht"), class("Num")];
    for operands in [&classes[..3], &classes[..]] {
        let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
        let first = chk.jls_lub(operands);
        for order in permutations(operands) {
            let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
            assert_eq!(chk.jls_lub(&order), first, "order {order:?}");
        }
    }
}

/// ADR-0703: the memo on the lub keys on the operand set, so one checker
/// asked for the same set in another order, or with a repeat, finds the
/// entry the first order made and gives the result a fresh checker computes.
#[test]
fn jls_lub_memo_keys_on_the_operand_set() {
    let mut db = new_db();
    number_lists(&mut db);
    let index = vlie_declaration_index::workspace_type_index(db.db());
    let id = |name: &str| index.lookup("", name).first().copied().unwrap();
    let class = |name: &str| applied_ty(db.db(), id(name), &[]);
    let list_of = |name: &str| applied_ty(db.db(), id("Lst"), &[TypeArg::Invariant(class(name))]);
    let (int, lng) = (list_of("Int"), list_of("Lng"));
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let first = chk.jls_lub(&[int, lng]);
    let reversed = chk.jls_lub(&[lng, int, lng]);
    assert_eq!(reversed, first);
    assert_eq!(chk.lub_memo.len(), 1, "{:?}", chk.lub_memo);
    let mut fresh = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert_eq!(fresh.jls_lub(&[lng, int]), first);
}

/// ADR-0703: an argument that contains the others is the merged argument,
/// as javac's merge keeps it, and two arguments whose lub is an intersection
/// give `? extends` that intersection rather than `?`.
#[test]
fn jls_lub_keeps_a_containing_argument_and_an_intersection_bound() {
    let mut db = new_db();
    number_lists(&mut db);
    let index = vlie_declaration_index::workspace_type_index(db.db());
    let id = |name: &str| index.lookup("", name).first().copied().unwrap();
    let class = |name: &str| applied_ty(db.db(), id(name), &[]);
    let lst = |arg| applied_ty(db.db(), id("Lst"), &[arg]);
    let wide = lst(TypeArg::Covariant(class("Num")));
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert_eq!(
        chk.jls_lub(&[lst(TypeArg::Invariant(class("Int"))), wide]),
        wide
    );
    let cmp_int = applied_ty(db.db(), id("Cmp"), &[TypeArg::Invariant(class("Int"))]);
    let cmp_lng = applied_ty(db.db(), id("Cmp"), &[TypeArg::Invariant(class("Lng"))]);
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let merged = chk.jls_lub(&[cmp_int, cmp_lng]);
    let TypeKind::Applied { args, .. } = merged.kind(db.db()) else {
        panic!("expected a parameterization of Cmp, got {merged:?}");
    };
    assert!(
        matches!(&args[..], [TypeArg::Covariant(bound)]
            if matches!(bound.kind(db.db()), TypeKind::Intersection(_))),
        "{merged:?}"
    );
}

// ── Parameterized supertypes tests ────────────────────────────────────

#[test]
fn parametrized_same_package_type() {
    let mut db = new_db();
    db.add_java("package pkg; class A {}");
    db.add_java("package pkg; class B extends A {}");
    db.seal_workspace();
    let index = vlie_declaration_index::workspace_type_index(db.db());
    let bs = index.lookup("pkg", "B");
    assert!(!bs.is_empty(), "expected B to be indexed");
    let b_ty = applied_ty(db.db(), bs[0], &[]);
    let chain = supertypes::parameterized_supertypes(db.db(), ClassViewKey::POOL, b_ty);
    assert_eq!(chain.len(), 1, "B's only supertype should be A");
}

// The supertype closure holds every ancestor once per edge, so a failed
// check walks it once. Walking each ancestor's own closure again took one
// step per path through the hierarchy, and with every level reaching the one
// below through two interfaces that is 2^40 steps here.
#[test]
fn failed_check_through_a_diamond_ladder_walks_each_ancestor_once() {
    let mut db = new_db();
    db.add_java("interface Unrelated {}");
    db.add_java("interface L0 {}");
    for n in 1..=40 {
        db.add_java(&format!("interface A{n} extends L{} {{}}", n - 1));
        db.add_java(&format!("interface B{n} extends L{} {{}}", n - 1));
        db.add_java(&format!("interface L{n} extends A{n}, B{n} {{}}"));
    }
    db.seal_workspace();
    let index = vlie_declaration_index::workspace_type_index(db.db());
    let top = applied_ty(db.db(), index.lookup("", "L40")[0], &[]);
    let bottom = applied_ty(db.db(), index.lookup("", "L0")[0], &[]);
    let unrelated = applied_ty(db.db(), index.lookup("", "Unrelated")[0], &[]);
    let mut checker = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(checker.is_subtype(top, bottom));
    assert!(!checker.is_subtype(top, unrelated));
}

// Regression for #252: the supertypes of source types used to be stubbed, so
// `parameterized_supertypes` always produced an empty chain and nominal
// subtyping rule 6 could never find a class's ancestors. `Dog extends Animal` must now be recognized as `Dog <: Animal`.
#[test]
fn class_is_subtype_of_its_declared_superclass() {
    let mut db = new_db();
    db.add_java("class Animal {}");
    db.add_java("class Dog extends Animal {}");
    db.seal_workspace();

    let index = vlie_declaration_index::workspace_type_index(db.db());
    let animal = index.lookup("", "Animal").first().copied().unwrap();
    let dog = index.lookup("", "Dog").first().copied().unwrap();

    let dog_ty = applied_ty(db.db(), dog, &[]);
    let animal_ty = applied_ty(db.db(), animal, &[]);

    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        chk.is_subtype(dog_ty, animal_ty),
        "Dog extends Animal must imply Dog <: Animal"
    );
    let mut chk2 = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        !chk2.is_subtype(animal_ty, dog_ty),
        "Animal must not be a subtype of Dog"
    );
}

// #78: a bounded type parameter `T : Animal` must be recognized as a subtype
// of its bound (and the bound's supertypes), while remaining unrelated to types
// the bound does not reach.
#[test]
fn bounded_type_param_is_subtype_of_its_bound() {
    let mut db = new_db();
    db.add_java("class Animal {}");
    db.add_java("class Dog extends Animal {}");
    db.add_java("class Box<T extends Animal> {}");
    db.seal_workspace();

    let index = vlie_declaration_index::workspace_type_index(db.db());
    let animal = index.lookup("", "Animal").first().copied().unwrap();
    let dog = index.lookup("", "Dog").first().copied().unwrap();
    let box_id = index.lookup("", "Box").first().copied().unwrap();

    // The `T` of `Box<T extends Animal>`.
    let t_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: box_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let animal_ty = applied_ty(db.db(), animal, &[]);
    let dog_ty = applied_ty(db.db(), dog, &[]);

    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        chk.is_subtype(t_ty, animal_ty),
        "T : Animal implies T <: Animal"
    );
    // `T`'s bound is `Animal`, which is not a subtype of `Dog`, so `T <: Dog`
    // must not hold.
    let mut chk2 = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        !chk2.is_subtype(t_ty, dog_ty),
        "T : Animal must not imply T <: Dog"
    );
}

// #78 follow-up: a Kotlin `where`-clause bound (`class Box<T> where T : Animal`)
// must be folded into the type parameter's bounds just like the inline
// `<T : Animal>` form, so `T <: Animal` holds.
#[test]
fn kotlin_where_clause_bound_is_subtype() {
    let mut db = new_db();
    db.add_kotlin("class Animal\nclass Box<T> where T : Animal");
    db.seal_workspace();

    let index = vlie_declaration_index::workspace_type_index(db.db());
    let animal = index.lookup("", "Animal").first().copied().unwrap();
    let box_id = index.lookup("", "Box").first().copied().unwrap();

    let t_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: box_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let animal_ty = applied_ty(db.db(), animal, &[]);

    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        chk.is_subtype(t_ty, animal_ty),
        "where T : Animal implies T <: Animal"
    );
}

// Transitive bound: `<T extends Animal, U extends T>` makes `U <: T <: Animal`,
// so `U <: Animal` must hold even though `U`'s only declared bound is `T`.
#[test]
fn transitive_type_param_bound_is_subtype() {
    let mut db = new_db();
    db.add_java("class Animal {}");
    db.add_java("class Box<T extends Animal, U extends T> {}");
    db.seal_workspace();

    let index = vlie_declaration_index::workspace_type_index(db.db());
    let animal = index.lookup("", "Animal").first().copied().unwrap();
    let box_id = index.lookup("", "Box").first().copied().unwrap();

    let u_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: box_id,
            index: 1,
        },
        Nullability::NotNull,
    );
    let animal_ty = applied_ty(db.db(), animal, &[]);

    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        chk.is_subtype(u_ty, animal_ty),
        "U extends T extends Animal implies U <: Animal"
    );
}

// A mutually-recursive bound `<T extends U, U extends T>` must terminate. javac
// reports it at the declaration and gives `T` an error type for its bound, so
// `T` converts to any class with no second error.
#[test]
fn mutually_recursive_bounds_terminate() {
    let mut db = new_db();
    db.add_java("class Other {}");
    db.add_java("class Box<T extends U, U extends T> {}");
    db.seal_workspace();

    let index = vlie_declaration_index::workspace_type_index(db.db());
    let other = index.lookup("", "Other").first().copied().unwrap();
    let box_id = index.lookup("", "Box").first().copied().unwrap();

    let t_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: box_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let other_ty = applied_ty(db.db(), other, &[]);

    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        chk.is_subtype(t_ty, other_ty),
        "the unknown bound of a mutually-recursive variable is no mismatch"
    );
}

// A Java intersection bound `<T extends A & B>` makes `T` a subtype of *each*
// component, so both `T <: A` and `T <: B` must hold.
#[test]
fn java_intersection_bound_is_subtype_of_each_component() {
    let mut db = new_db();
    db.add_java("interface A {}");
    db.add_java("interface B {}");
    db.add_java("class Box<T extends A & B> {}");
    db.seal_workspace();

    let index = vlie_declaration_index::workspace_type_index(db.db());
    let a = index.lookup("", "A").first().copied().unwrap();
    let b = index.lookup("", "B").first().copied().unwrap();
    let box_id = index.lookup("", "Box").first().copied().unwrap();

    let t_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: box_id,
            index: 0,
        },
        Nullability::NotNull,
    );

    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(chk.is_subtype(t_ty, applied_ty(db.db(), a, &[])), "T <: A");
    let mut chk2 = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(chk2.is_subtype(t_ty, applied_ty(db.db(), b, &[])), "T <: B");
}

// An unbounded type parameter has no resolvable bound, so it is a subtype only
// of `Object` (handled by Rule 4), not of an arbitrary class.
#[test]
fn unbounded_type_param_is_not_subtype_of_arbitrary_class() {
    let mut db = new_db();
    db.add_java("class Animal {}");
    db.add_java("class Box<T> {}");
    db.seal_workspace();

    let index = vlie_declaration_index::workspace_type_index(db.db());
    let animal = index.lookup("", "Animal").first().copied().unwrap();
    let box_id = index.lookup("", "Box").first().copied().unwrap();

    let t_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: box_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let animal_ty = applied_ty(db.db(), animal, &[]);

    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        !chk.is_subtype(t_ty, animal_ty),
        "unbounded T must not be a subtype of Animal"
    );
}

#[test]
fn primitive_is_not_subtype_of_unbounded_type_param() {
    // Rule 9's mirror (`_ <: TypeParam`) is vacuously true for an unbounded
    // parameter regardless of `sub`, which is correct for reference types
    // (any reference satisfies an unbound `<T>`) but wrong for a primitive:
    // assigning a primitive value to a bare type variable always needs
    // autoboxing first, and boxing is a loose-invocation-only conversion
    // (JLS §15.12.2.2/.3), not subtyping. Before the fix, `int <: T` (or any
    // primitive against any type param, bounded or not — the guard runs
    // before the bound check) read as true, so overload resolution's
    // strict phase treated an unbounded generic candidate (`<T> f(T t)`) as
    // applicable to a raw primitive argument without boxing, letting it beat
    // a same-arity sibling overload whose own parameter was the argument's
    // real boxed type (`f(Integer)`) — that sibling never even reached
    // strict-vs-loose comparison, because only the generic candidate
    // qualified for phase 1 at all.
    let mut db = new_db();
    db.add_java("class Box<T> {}");
    db.seal_workspace();

    let index = vlie_declaration_index::workspace_type_index(db.db());
    let box_id = index.lookup("", "Box").first().copied().unwrap();

    let t_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: box_id,
            index: 0,
        },
        Nullability::NotNull,
    );

    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        !chk.is_subtype(int_ty(db.db()), t_ty),
        "a primitive int must not be a subtype of an unbounded type param"
    );
}

#[test]
fn class_is_subtype_of_declared_interface() {
    let mut db = new_db();
    db.add_java("interface Shape {}");
    db.add_java("class Circle implements Shape {}");
    db.seal_workspace();

    let index = vlie_declaration_index::workspace_type_index(db.db());
    let shape = index.lookup("", "Shape").first().copied().unwrap();
    let circle = index.lookup("", "Circle").first().copied().unwrap();

    let circle_ty = applied_ty(db.db(), circle, &[]);
    let shape_ty = applied_ty(db.db(), shape, &[]);

    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        chk.is_subtype(circle_ty, shape_ty),
        "Circle implements Shape must imply Circle <: Shape"
    );
}

/// `int` is a type only Java has, and Kotlin reads one as `kotlin.Int`
/// before a check meets it, so no rule relates the two.
#[test]
fn a_java_primitive_and_the_kotlin_class_are_unrelated() {
    let db = new_db();
    let db = db.db();
    for name in ["Int", "Long"] {
        let class = applied_ty(db, make_type_id(db, "kotlin", name), &[]);
        let mut chk = SubtypeChecker::new(db, ClassViewKey::POOL);
        assert!(!chk.is_subtype(int_ty(db), class), "int to {name}");
        assert!(!chk.is_subtype(class, int_ty(db)), "{name} to int");
    }
}

#[test]
fn a_kotlin_number_has_no_widening() {
    let db = new_db();
    let db = db.db();
    let int =
        crate::infer_compat::kotlin_view::value_type(db, ClassViewKey::POOL, PrimitiveType::Int);
    let long =
        crate::infer_compat::kotlin_view::value_type(db, ClassViewKey::POOL, PrimitiveType::Long);
    let mut chk = SubtypeChecker::new(db, ClassViewKey::POOL);
    assert!(chk.is_assignable(int, int));
    assert!(!chk.is_assignable(int, long));
}

/// `kotlin.Unit` and `kotlin.Int` are classes, so each has a nullable form
/// and is an `Any`.
#[test]
fn kotlin_value_types_are_nullable_subtypes_of_any() {
    let db = new_db();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let any = crate::infer_compat::kotlin_view::top_class(db, view);
    for ty in [
        crate::infer_compat::kotlin_view::value_type(db, view, PrimitiveType::Int),
        crate::infer_compat::kotlin_view::unit_type(db, view),
    ] {
        let nullable = ty.or_null(db);
        assert_eq!(nullable.nullability(db), Nullability::Nullable);
        let mut chk = SubtypeChecker::new(db, view);
        assert!(chk.is_subtype(ty, any));
        assert!(chk.is_subtype(ty, nullable));
        assert!(!chk.is_subtype(nullable, any));
        assert!(!chk.is_subtype(nullable, ty));
    }
}

#[test]
fn raw_type_is_compatible_with_its_own_parameterization_both_ways() {
    // JLS 4.8/4.10.2: a Java raw type (`List`, no type-argument list at all —
    // distinct from `List<?>`, which is `[Star]`) is both a supertype and a
    // subtype of every parameterization of the same generic declaration.
    // Regression test: `check_type_args_compatible`'s arity check used to
    // reject a 0-arg side against a 1-arg side outright, which broke every
    // comparison between a body-position type ref (which, before a separate
    // fix, always produced 0 args regardless of what was written) and a
    // correctly-parameterized one — and would still break a *genuinely* raw
    // declaration like `List xs = new ArrayList<String>();`, which real
    // `javac` accepts (with an unchecked-conversion warning, not an error).
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let list_id = make_type_id(db.db(), "java.util", "List");
    let raw = applied_ty(db.db(), list_id, &[]);
    let parameterized = applied_ty(db.db(), list_id, &[TypeArg::Invariant(int_ty(db.db()))]);
    assert!(
        chk.is_subtype(parameterized, raw),
        "List<Int> must be assignable to raw List"
    );
    assert!(
        chk.is_subtype(raw, parameterized),
        "raw List must be assignable to List<Int>"
    );
}

#[test]
fn declared_covariance_promotes_invariant_arg() {
    // `class Producer<out T>`: a bare (invariant-written) `T` argument behaves
    // covariantly, so the pairwise check should relax to a subtype comparison.
    let db = new_db();
    let db = db.db();
    let promoted = crate::infer_compat::subtype_checker::promote_by_declared_variance(
        Some(Variance::Covariant),
        &TypeArg::Invariant(int_ty(db)),
    );
    assert!(matches!(promoted, TypeArg::Covariant(_)));
}

#[test]
fn declared_contravariance_promotes_invariant_arg() {
    let db = new_db();
    let db = db.db();
    let promoted = crate::infer_compat::subtype_checker::promote_by_declared_variance(
        Some(Variance::Contravariant),
        &TypeArg::Invariant(int_ty(db)),
    );
    assert!(matches!(promoted, TypeArg::Contravariant(_)));
}

#[test]
fn declared_invariance_leaves_arg_unchanged() {
    let db = new_db();
    let db = db.db();
    let arg = TypeArg::Invariant(int_ty(db));
    let promoted = crate::infer_compat::subtype_checker::promote_by_declared_variance(
        Some(Variance::Invariant),
        &arg,
    );
    assert!(matches!(promoted, TypeArg::Invariant(_)));
    // No declaration (unknown arity) also leaves it unchanged.
    let promoted_none =
        crate::infer_compat::subtype_checker::promote_by_declared_variance(None, &arg);
    assert!(matches!(promoted_none, TypeArg::Invariant(_)));
}

#[test]
fn a_wildcard_argument_is_contained_only_by_a_wildcard_or_an_upper_bound() {
    // `Class<?>` captures to `Class<CAP>`, which is no `Class<Class<?>>` and
    // no `Class<? super Object>` (JLS 4.10.2, 5.1.10), so a call taking either
    // can't take it.
    let db = new_db();
    let db = db.db();
    let mut chk = SubtypeChecker::new(db, ClassViewKey::POOL);
    let class = make_type_id(db, "java.lang", "Class");
    let star = applied_ty(db, class, &[TypeArg::Star]);
    let invariant = applied_ty(db, class, &[TypeArg::Invariant(star)]);
    let lower = applied_ty(db, class, &[TypeArg::Contravariant(object_ty(db))]);
    let upper = applied_ty(db, class, &[TypeArg::Covariant(object_ty(db))]);
    assert!(!chk.is_subtype(star, invariant));
    assert!(!chk.is_subtype(star, lower));
    assert!(chk.is_subtype(star, upper));
    assert!(chk.is_subtype(invariant, star));
    assert!(chk.is_subtype(star, star));
}

#[test]
fn declared_variance_does_not_override_use_site_projection() {
    // An explicit use-site projection is kept as written even under a declared
    // variance — promotion only lifts *bare* invariant arguments.
    let db = new_db();
    let db = db.db();
    let star = TypeArg::Star;
    assert!(matches!(
        crate::infer_compat::subtype_checker::promote_by_declared_variance(
            Some(Variance::Covariant),
            &star
        ),
        TypeArg::Star
    ));
    let contra = TypeArg::Contravariant(int_ty(db));
    assert!(matches!(
        crate::infer_compat::subtype_checker::promote_by_declared_variance(
            Some(Variance::Covariant),
            &contra
        ),
        TypeArg::Contravariant(_)
    ));
}

/// A Java collection stands for both of the Kotlin interfaces it maps to,
/// which are two types.
#[test]
fn a_read_only_collection_is_no_mutable_one() {
    let db = new_db();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let string = crate::infer_compat::kotlin_view::builtin(db, view, "String");
    let builtin =
        |name| vlie_declaration_index::kotlin_builtin_type_id(db, name).expect("a builtin");
    let mut chk = SubtypeChecker::new(db, view);
    for (package, java, read_only, mutable, arity) in [
        ("java.lang", "Iterable", "Iterable", "MutableIterable", 1),
        (
            "java.util",
            "Collection",
            "Collection",
            "MutableCollection",
            1,
        ),
        ("java.util", "List", "List", "MutableList", 1),
        ("java.util", "Set", "Set", "MutableSet", 1),
        ("java.util", "Map", "Map", "MutableMap", 2),
        ("java.util", "Iterator", "Iterator", "MutableIterator", 1),
        (
            "java.util",
            "ListIterator",
            "ListIterator",
            "MutableListIterator",
            1,
        ),
    ] {
        let of = |base| applied_ty(db, base, &vec![TypeArg::Invariant(string); arity]);
        let (read, write) = (of(builtin(read_only)), of(builtin(mutable)));
        let java = of(make_type_id(db, package, java));
        assert!(chk.is_subtype(write, read), "{mutable} <: {read_only}");
        assert!(!chk.is_subtype(read, write), "{read_only} </: {mutable}");
        for kotlin in [read, write] {
            assert!(chk.is_subtype(java, kotlin), "{read_only} from Java");
            assert!(chk.is_subtype(kotlin, java), "{read_only} to Java");
        }
        // The same holds for an invariant type argument, `MutableList<List<..>>`.
        let list = builtin("MutableList");
        let nested = |ty| applied_ty(db, list, &[TypeArg::Invariant(ty)]);
        let (n_read, n_write, n_java) = (nested(read), nested(write), nested(java));
        for kotlin in [n_read, n_write] {
            assert!(chk.is_subtype(n_java, kotlin), "nested {read_only}");
            assert!(chk.is_subtype(kotlin, n_java), "nested {read_only}");
        }
        assert!(!chk.is_subtype(n_write, n_read), "nested {mutable}");
        assert!(!chk.is_subtype(n_read, n_write), "nested {read_only}");
    }
}

/// `suspend (A) -> B` is a `SuspendFunction1<A, B>`, `(A) -> B` a
/// `Function1<A, B>`, and neither is the other.
#[test]
fn a_suspend_function_type_is_its_suspend_function_class() {
    let db = new_db();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let string = crate::infer_compat::kotlin_view::builtin(db, view, "String");
    let any = crate::infer_compat::kotlin_view::builtin(db, view, "Any");
    let builtin =
        |name| vlie_declaration_index::kotlin_builtin_type_id(db, name).expect("a builtin");
    let class = |name, param, ret| {
        applied_ty(
            db,
            builtin(name),
            &[TypeArg::Invariant(param), TypeArg::Invariant(ret)],
        )
    };
    let function = |suspend, param, ret| {
        Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([param]),
                ret,
                suspend,
            },
            Nullability::NotNull,
        )
    };
    let mut chk = SubtypeChecker::new(db, view);
    for (suspend, own, other) in [
        (false, "Function1", "SuspendFunction1"),
        (true, "SuspendFunction1", "Function1"),
    ] {
        let written = function(suspend, any, string);
        assert!(chk.is_subtype(written, class(own, any, string)));
        assert!(chk.is_subtype(class(own, any, string), written));
        // Contravariant in the parameter, covariant in the result.
        assert!(chk.is_subtype(written, class(own, string, any)));
        assert!(!chk.is_subtype(function(suspend, string, any), class(own, any, string)));
        assert!(!chk.is_subtype(written, class(other, any, string)));
        assert!(!chk.is_subtype(class(other, any, string), written));
    }
}

/// Kotlin's common supertype keeps a `List` of the elements' common
/// supertype, whose parameter is declared `out`, while a `MutableList`'s
/// argument becomes a projection.
#[test]
fn common_supertype_reads_declared_variance() {
    let mut db = new_db();
    let (sf, _) = db.add_kotlin("class C");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let string = crate::infer_compat::kotlin_view::builtin(db, view, "String");
    let any = crate::infer_compat::kotlin_view::builtin(db, view, "Any");
    let list = |name, element| {
        let base = vlie_declaration_index::kotlin_builtin_type_id(db, name).expect("a builtin");
        applied_ty(db, base, &[TypeArg::Invariant(element)])
    };
    let mut chk = SubtypeChecker::new(db, view);
    fn args<'db>(db: &'db dyn Db, ty: Type<'db>) -> Vec<TypeArg<'db>> {
        match ty.kind(db) {
            TypeKind::Applied { args, .. } => args.to_vec(),
            other => panic!("a class type, not {other:?}"),
        }
    }
    let read = chk.common_supertype(list("List", string), list("List", any));
    assert!(matches!(args(db, read)[..], [TypeArg::Invariant(t)] if t == any));
    let write = chk.common_supertype(list("MutableList", string), list("MutableList", any));
    assert!(matches!(args(db, write)[..], [TypeArg::Covariant(t)] if t == any));
}

#[test]
fn nominal_subtyping_follows_declared_variance() {
    // `class Producer<out T>` makes `Producer<Cat>` a `Producer<Animal>` and
    // not the reverse; `class Consumer<in T>` makes `Consumer<Animal>` a
    // `Consumer<Cat>` and not the reverse. An invariant Kotlin `Box<T>` and a
    // Java `Cell<T>` relate neither way.
    let mut db = new_db();
    db.add_kotlin(
        "open class Animal
         class Cat : Animal()
         class Producer<out T>(val value: T)
         class Consumer<in T> { fun take(value: T) {} }
         class Box<T>(val value: T)",
    );
    db.add_java("class Cell<T> {}");
    db.seal_workspace();
    let db = db.db();
    let index = vlie_declaration_index::workspace_type_index(db);
    let class = |name| {
        index
            .lookup("", name)
            .first()
            .copied()
            .expect("the class is declared in the workspace")
    };
    let of = |generic, arg| {
        applied_ty(
            db,
            class(generic),
            &[TypeArg::Invariant(applied_ty(db, class(arg), &[]))],
        )
    };
    let mut chk = SubtypeChecker::new(db, ClassViewKey::POOL);
    assert!(chk.is_subtype(of("Producer", "Cat"), of("Producer", "Animal")));
    assert!(!chk.is_subtype(of("Producer", "Animal"), of("Producer", "Cat")));
    assert!(chk.is_subtype(of("Consumer", "Animal"), of("Consumer", "Cat")));
    assert!(!chk.is_subtype(of("Consumer", "Cat"), of("Consumer", "Animal")));
    for invariant in ["Box", "Cell"] {
        assert!(
            !chk.is_subtype(of(invariant, "Cat"), of(invariant, "Animal")),
            "{invariant}"
        );
        assert!(
            !chk.is_subtype(of(invariant, "Animal"), of(invariant, "Cat")),
            "{invariant}"
        );
        assert!(chk.is_subtype(of(invariant, "Cat"), of(invariant, "Cat")));
    }
}

#[test]
fn a_mapped_pair_compares_arguments_at_the_kotlin_class_variance() {
    // `kotlin.collections.List<out E>`, read from the standard library's
    // metadata, makes a `MutableList<Cat>` and a Java `java.util.List<Cat>`
    // each a `List<Animal>`, and a Kotlin `List<Cat>` an argument for a
    // Java `java.util.List<Animal>`. The invariant `MutableList<E>` relates
    // its parameterizations only when their arguments are equal.
    let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() else {
        vlie_test_support::lacks("the Kotlin standard library jar", false);
        return;
    };
    let mut db = new_db();
    db.add_kotlin("open class Animal\nclass Cat : Animal()");
    let jars: std::sync::Arc<[vlie_salsa::JarEntry]> =
        std::sync::Arc::from([vlie_salsa::JarEntry::new(stdlib, [0; 16])].as_slice());
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let db = db.db();
    let index = vlie_declaration_index::workspace_type_index(db);
    let class = |name| {
        index
            .lookup("", name)
            .first()
            .copied()
            .expect("the class is declared in the workspace")
    };
    let collection = |name| {
        vlie_declaration_index::classpath_type_id(db, "kotlin.collections", name)
            .expect("the standard library declares the collection")
    };
    let (list, mutable) = (collection("List"), collection("MutableList"));
    let java_list = make_type_id(db, "java.util", "List");
    let of = |generic, arg| {
        applied_ty(
            db,
            generic,
            &[TypeArg::Invariant(applied_ty(db, class(arg), &[]))],
        )
    };
    let mut chk = SubtypeChecker::new(db, ClassViewKey::POOL);
    assert!(chk.is_subtype(of(mutable, "Cat"), of(list, "Animal")));
    assert!(chk.is_subtype(of(java_list, "Cat"), of(list, "Animal")));
    assert!(chk.is_subtype(of(list, "Cat"), of(java_list, "Animal")));
    assert!(!chk.is_subtype(of(mutable, "Animal"), of(list, "Cat")));
    assert!(!chk.is_subtype(of(mutable, "Cat"), of(mutable, "Animal")));
    assert!(!chk.is_subtype(of(list, "Cat"), of(mutable, "Animal")));
}

#[test]
fn least_containing_argument_of_a_mutually_bounded_capture_names_whole_captures() {
    use crate::infer_compat::capture_fixtures::{MutualCaptures, mutual_db};
    use vlie_type_model::CaptureSite;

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
    assert_eq!(checker.compute_jls_lub(&[captured, bounded]), bounded);
    // Two captures of one wildcard share no more than wildcards, and no
    // placeholder of either is left behind.
    let lub =
        checker.compute_jls_lub(&[captured, one.applied("Box", [TypeArg::Invariant(other.s)])]);
    assert!(!lub.mentions_type_param_where(db, &|_, _| true), "{lub:?}");
    assert!(
        matches!(lub.kind(db), TypeKind::Applied { args, .. } if matches!(args[..], [TypeArg::Covariant(_)])),
        "{lub:?}"
    );
}

/// `star_within_upper_bound` checks every component of an intersection
/// supertype: a star argument satisfies `? extends (I1 & I2)` only when the
/// parameter's declared bounds reach every component.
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
        vlie_declaration_index::workspace_type_index(db)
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

/// Kotlin captured-type nullability follows captured upper bounds and
/// intersection components: an all-nullable intersection holds null and is not
/// a subtype of `Any` or `I1`, whereas a mixed nullable/non-null intersection
/// is non-null and satisfies both `Any` and `I1`.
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
        vlie_declaration_index::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let i1 = applied_ty(db, lookup("I1"), &[]);
    let i2 = applied_ty(db, lookup("I2"), &[]);
    let i1_n = Type::new(db, i1.kind(db).clone(), Nullability::Nullable);
    let i2_n = Type::new(db, i2.kind(db).clone(), Nullability::Nullable);
    let any = crate::infer_compat::kotlin_view::builtin(db, view, "Any");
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
            site: vlie_type_model::CaptureSite::Argument(0),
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
            site: vlie_type_model::CaptureSite::Argument(1),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );

    assert!(crate::infer_compat::kotlin_view::holds_null(
        db, view, all_null
    ));
    assert!(crate::infer_compat::kotlin_view::holds_null(
        db,
        view,
        cap_all_null
    ));
    assert!(!crate::infer_compat::kotlin_view::holds_null(
        db, view, mixed
    ));
    assert!(!crate::infer_compat::kotlin_view::holds_null(
        db, view, cap_mixed
    ));

    let mut chk = SubtypeChecker::new(db, view);
    assert!(!chk.is_subtype(cap_all_null, any));
    assert!(chk.is_subtype(cap_all_null, any_n));
    assert!(!chk.is_subtype(all_null, i1));
    assert!(chk.is_subtype(all_null, i1_n));
    assert!(chk.is_subtype(cap_mixed, any));
    assert!(chk.is_subtype(mixed, i1));
    assert!(chk.is_subtype(mixed, i2));

    // A definitely non-null intersection `CAP(upper: String?) & Any` is a
    // subtype of non-null `String` and `Any`, but not an unrelated type.
    let string_ty = crate::infer_compat::kotlin_view::builtin(db, view, "String");
    let string_n = Type::new(db, string_ty.kind(db).clone(), Nullability::Nullable);
    let int_ty = crate::infer_compat::kotlin_view::builtin(db, view, "Int");
    let cap_string_n = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: string_n,
            lower: None,
            site: vlie_type_model::CaptureSite::Argument(2),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let dnn_cap = crate::infer_compat::kotlin_view::definitely_non_null(db, view, cap_string_n);
    assert!(!crate::infer_compat::kotlin_view::holds_null(
        db, view, dnn_cap
    ));
    assert!(chk.is_subtype(dnn_cap, any));
    assert!(chk.is_subtype(dnn_cap, string_ty));
    assert!(!chk.is_subtype(dnn_cap, int_ty));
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
    let index = vlie_declaration_index::workspace_type_index(db);
    let id = |name: &str| index.lookup("", name).first().copied().unwrap();
    let class = |name: &str| applied_ty(db, id(name), &[]);
    let of =
        |generic: &str, arg: &str| applied_ty(db, id(generic), &[TypeArg::Invariant(class(arg))]);

    let q_dog = of("QueueImpl", "Dog");
    let l_cat = of("ListImpl", "Cat");
    // Use separate checkers so the reversed call computes from scratch rather
    // than hitting `lub_memo`.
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
    let index = vlie_declaration_index::workspace_type_index(db);
    let id = |name: &str| index.lookup("", name).first().copied().unwrap();
    let class = |name: &str| applied_ty(db, id(name), &[]);

    let kt_any_nullable = nullable_ty(crate::infer_compat::kotlin_view::top_class(db, kt_view), db);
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

    // Nested rigid projections: `Box<out T>` and `Box<out U>` must be
    // commutative on fresh checkers and merge to `Box<out Any?>`, not pick the
    // first operand's type variable.
    let box_out_t = applied_ty(db, box_id, &[TypeArg::Covariant(t)]);
    let box_out_u = applied_ty(db, box_id, &[TypeArg::Covariant(u)]);
    let ab = SubtypeChecker::new(db, kt_view).common_supertype(box_out_t, box_out_u);
    let ba = SubtypeChecker::new(db, kt_view).common_supertype(box_out_u, box_out_t);
    let expected_box = applied_ty(db, box_id, &[TypeArg::Covariant(kt_any_nullable)]);
    assert_eq!(ab, expected_box);
    assert_eq!(ba, expected_box);

    // `null` (`Never + Nullable`) joined with an untyped integer literal must
    // materialize `Int?`, never a nullable `IntegerLiteral`.
    let lit = Type::new(
        db,
        TypeKind::IntegerLiteral(vlie_type_model::IntegerConstant {
            value: Some(1),
            unsigned: false,
        }),
        Nullability::NotNull,
    );
    let int_nullable = nullable_ty(
        crate::infer_compat::kotlin_view::value_type(db, kt_view, PrimitiveType::Int),
        db,
    );
    assert_eq!(
        SubtypeChecker::new(db, kt_view).common_supertype(never_nullable(db), lit),
        int_nullable
    );
    assert_eq!(
        SubtypeChecker::new(db, kt_view).common_supertype(lit, never_nullable(db)),
        int_nullable
    );

    // An untyped integer literal joined with an unbounded rigid type variable
    // yields `Any?` in both orders, never the type variable.
    assert_eq!(
        SubtypeChecker::new(db, kt_view).common_supertype(lit, t),
        kt_any_nullable
    );
    assert_eq!(
        SubtypeChecker::new(db, kt_view).common_supertype(t, lit),
        kt_any_nullable
    );

    // Mixed-kind Kotlin fallback respects implicit nullable bounds (`holds_null`)
    // on unbounded type variables.
    assert_eq!(
        SubtypeChecker::new(db, kt_view).common_supertype(t, unit_ty(db)),
        kt_any_nullable
    );
    assert_eq!(
        SubtypeChecker::new(db, kt_view).common_supertype(unit_ty(db), t),
        kt_any_nullable
    );

    // Resolved Kotlin function types with matching parameters join covariantly
    // on their return type.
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
    let index = vlie_declaration_index::workspace_type_index(db);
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
    let fn1 = vlie_declaration_index::kotlin_builtin_type_id_in_view(db, kt_view, "Function1")
        .expect("Function1 builtin resolves");
    let string_ty = applied_ty(
        db,
        vlie_declaration_index::kotlin_builtin_type_id_in_view(db, kt_view, "String").unwrap(),
        &[],
    );
    let int_kt = applied_ty(
        db,
        vlie_declaration_index::kotlin_builtin_type_id_in_view(db, kt_view, "Int").unwrap(),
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
    // Even without `.with_sam_rule(SamRule::Kotlin)`, a Kotlin view must not
    // accept a mismatched `(String) -> Int` for `Function1<Int, String>` via
    // Java's arity-only SAM conversion.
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
    let index = vlie_declaration_index::workspace_type_index(db);
    let id = |name: &str| index.lookup("", name).first().copied().unwrap();
    let class = |name: &str| applied_ty(db, id(name), &[]);

    let kt_any = crate::infer_compat::kotlin_view::top_class(db, kt_view);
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

    // `Nothing?` as an argument makes the joined argument nullable, whichever
    // class spells it.
    let holder = |element| applied_ty(db, id("Holder"), &[TypeArg::Invariant(element)]);
    let nothing =
        vlie_declaration_index::kotlin_builtin_type_id_in_view(db, kt_view, "Nothing").unwrap();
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

    // Kotlin does not perform Java primitive widening.
    let long_prim = Type::new_primitive(db, PrimitiveType::Long);
    assert_ne!(kt_chk.common_supertype(int_ty(db), long_prim), long_prim);
    assert_eq!(kt_chk.common_supertype(int_ty(db), long_prim), kt_any);
    let mut java_chk = SubtypeChecker::new(db, java_view);
    assert_eq!(java_chk.common_supertype(int_ty(db), long_prim), long_prim);
    let java_obj = crate::infer_compat::kotlin_view::top_class(db, java_view);
    assert_eq!(java_chk.common_supertype(alpha, beta), java_obj);

    // Rigid type variables in Kotlin: unbounded `T` stays rigid and joins with
    // unrelated types at `kotlin.Any?`, not `T`.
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
        vlie_declaration_index::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let open_box = lookup("OpenBox");
    let fn_box = lookup("FnBox");
    let string = crate::infer_compat::kotlin_view::builtin(db, view, "String");
    let unit = crate::infer_compat::kotlin_view::unit_type(db, view);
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
    let imports = vlie_name_resolution::file_import_map(db, file);
    let alias_string = crate::infer_compat::context::resolve_type_ref_impl(
        db,
        &imports,
        &vlie_item_tree::TypeRef::named([], vlie_item_tree::Name::new("StrAlias")),
    );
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
        vlie_declaration_index::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let box_id = lookup("Box");
    let non_null_box_id = lookup("NonNullBox");
    let string = crate::infer_compat::kotlin_view::builtin(db, view, "String");
    let any = crate::infer_compat::kotlin_view::builtin(db, view, "Any");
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

#[test]
fn check_assignable_expands_alias_checks_receiver_arity_and_rejects_suspend_sam() {
    let mut db = new_db();
    let (file, kt_file) = db.add_kotlin(
        "fun interface Action0 { fun run() }\n\
         fun interface Action1 { fun run(x: Int) }\n\
         fun interface SuspendAction0 { suspend fun run() }\n\
         typealias Act1Alias = Action1\n\
         typealias ExtFnAlias = Int.() -> Unit",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let lookup = |name: &str| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let action0 = applied_ty(db, lookup("Action0"), &[]);
    let action1 = applied_ty(db, lookup("Action1"), &[]);
    let suspend_action0 = applied_ty(db, lookup("SuspendAction0"), &[]);
    let kt_int = crate::infer_compat::kotlin_view::value_type(db, view, PrimitiveType::Int);
    let kt_unit = crate::infer_compat::kotlin_view::unit_type(db, view);

    // Extension function `Int.() -> Unit` has arity 1, not 0.
    let ext_fn = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(kt_int),
            params: Box::new([]),
            ret: kt_unit,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let suspend_fn0 = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: kt_unit,
            suspend: true,
        },
        Nullability::NotNull,
    );
    let imports = vlie_name_resolution::file_import_map(db, file);
    let resolve = |name: &str| {
        crate::infer_compat::context::resolve_type_ref_impl(
            db,
            &imports,
            &vlie_item_tree::TypeRef::named([], vlie_item_tree::Name::new(name)),
        )
    };
    let alias_action1 = resolve("Act1Alias");
    let alias_ext_fn = resolve("ExtFnAlias");
    assert_eq!(alias_action1, action1);
    assert_eq!(alias_ext_fn, ext_fn);
    let mut chk = SubtypeChecker::new(db, view).with_sam_rule(SamRule::Kotlin);
    assert!(!chk.is_assignable(ext_fn, action0));
    assert!(chk.is_assignable(ext_fn, action1));
    assert!(chk.is_assignable(alias_ext_fn, alias_action1));
    assert!(!chk.is_assignable(suspend_fn0, action0));
    assert!(chk.is_assignable(suspend_fn0, suspend_action0));

    assert!(is_kotlin_function_type(db, alias_ext_fn));
    assert!(!is_kotlin_function_type(db, alias_action1));
}

#[test]
fn strict_rejects_raw_enclosing_type_against_parameterized_outer() {
    let mut db = new_db();
    let (_, java_file) = db.add_java("class Outer<T> { class Inner {} }");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let outer_id = TypeId::new(
        db,
        DeclOrigin::Source(java_file),
        FqName::from_segments("", &["Outer"]),
    );
    let inner_id = TypeId::new(
        db,
        DeclOrigin::Source(java_file),
        FqName::from_segments("", &["Outer", "Inner"]),
    );
    let string = applied_ty(db, make_type_id(db, "java.lang", "String"), &[]);
    let param_outer = applied_ty(db, outer_id, &[TypeArg::Invariant(string)]);
    let raw_outer = applied_ty(db, outer_id, &[]);
    let inner_no_outer = applied_ty(db, inner_id, &[]);
    let inner_param_outer = Type::new(
        db,
        TypeKind::Applied {
            base: inner_id,
            args: Box::new([]),
            outer: Some(param_outer),
        },
        Nullability::NotNull,
    );
    let inner_raw_outer = Type::new(
        db,
        TypeKind::Applied {
            base: inner_id,
            args: Box::new([]),
            outer: Some(raw_outer),
        },
        Nullability::NotNull,
    );

    let mut strict = SubtypeChecker::new(db, view).strict();
    assert!(!strict.is_subtype(inner_no_outer, inner_param_outer));
    assert!(strict.is_subtype(inner_no_outer, inner_raw_outer));
    let mut lenient = SubtypeChecker::new(db, view);
    assert!(lenient.is_subtype(inner_no_outer, inner_param_outer));
}

#[test]
fn invariant_arg_compatible_is_symmetric_and_type_param_bounds_preserve_args_and_nullability() {
    let mut db = new_db();
    let (_, kt_file) = db.add_kotlin(
        "open class Animal\n\
         class Dog : Animal()\n\
         class Box<T>\n\
         class Cov<out T>\n\
         class Bounded<T : Box<Dog>, U : Animal?>",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let lookup = |name: &str| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let animal = applied_ty(db, lookup("Animal"), &[]);
    let animal_nullable = nullable_ty(animal, db);
    let dog = applied_ty(db, lookup("Dog"), &[]);
    let box_id = lookup("Box");
    let cov_id = lookup("Cov");
    let bounded_id = lookup("Bounded");

    let mut chk = SubtypeChecker::new(db, view);
    // `Cov<Dog> <: Cov<Animal>` at top level, but NOT inside invariant `Box<...>`.
    let cov_dog = applied_ty(db, cov_id, &[TypeArg::Invariant(dog)]);
    let cov_animal = applied_ty(db, cov_id, &[TypeArg::Invariant(animal)]);
    assert!(chk.is_subtype(cov_dog, cov_animal));
    let box_cov_dog = applied_ty(db, box_id, &[TypeArg::Invariant(cov_dog)]);
    let box_cov_animal = applied_ty(db, box_id, &[TypeArg::Invariant(cov_animal)]);
    assert!(!chk.is_subtype(box_cov_dog, box_cov_animal));
    assert!(!chk.is_subtype(box_cov_animal, box_cov_dog));

    // Parameterized bound `T : Box<Dog>` does not widen to `Box<Animal>`.
    let t_param = Type::new(
        db,
        TypeKind::TypeParam {
            owner: bounded_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let box_dog = applied_ty(db, box_id, &[TypeArg::Invariant(dog)]);
    let box_animal = applied_ty(db, box_id, &[TypeArg::Invariant(animal)]);
    assert!(chk.is_subtype(t_param, box_dog));
    assert!(!chk.is_subtype(t_param, box_animal));

    // Nullable bound `U : Animal?` is a subtype of `Animal?`, not `Animal`.
    let u_param = Type::new(
        db,
        TypeKind::TypeParam {
            owner: bounded_id,
            index: 1,
        },
        Nullability::NotNull,
    );
    assert!(chk.is_subtype(u_param, animal_nullable));
    assert!(!chk.is_subtype(u_param, animal));
}

#[test]
fn definitely_non_null_kotlin_type_param_satisfies_non_null_bound() {
    let mut db = new_db();
    let (_, kt_file) = db.add_kotlin(
        "interface Named\n\
         class Holder<T : Named?, U : T>",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let lookup = |name: &str| {
        vlie_declaration_index::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let named = applied_ty(db, lookup("Named"), &[]);
    let holder_id = lookup("Holder");
    let t_param = Type::new(
        db,
        TypeKind::TypeParam {
            owner: holder_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let u_param = Type::new(
        db,
        TypeKind::TypeParam {
            owner: holder_id,
            index: 1,
        },
        Nullability::NotNull,
    );
    let t_dnn = crate::infer_compat::kotlin_view::non_null(db, view, t_param);
    let u_dnn = crate::infer_compat::kotlin_view::non_null(db, view, u_param);

    let mut chk = SubtypeChecker::new(db, view);
    assert!(!chk.is_subtype(t_param, named));
    assert!(chk.is_subtype(t_dnn, named));
    assert!(!chk.is_subtype(u_param, named));
    assert!(chk.is_subtype(u_dnn, named));
}

#[test]
fn deeply_nested_invariant_generics_stay_linear_via_memoization() {
    let mut db = new_db();
    let (_, java_file) = db.add_java("class Box<T> {}");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let box_id = TypeId::new(
        db,
        DeclOrigin::Source(java_file),
        FqName::from_segments("", &["Box"]),
    );
    let string_id = make_type_id(db, "java.lang", "String");
    let mut a = Type::new(
        db,
        TypeKind::Applied {
            base: string_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let mut b = Type::new(
        db,
        TypeKind::Applied {
            base: string_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Unknown,
    );
    for _ in 0..25 {
        a = applied_ty(db, box_id, &[TypeArg::Invariant(a)]);
        b = applied_ty(db, box_id, &[TypeArg::Invariant(b)]);
    }
    assert_ne!(a, b);

    let mut chk = SubtypeChecker::new(db, view);
    assert!(chk.is_subtype(a, b));
    assert!(chk.is_subtype(b, a));
    assert!(
        chk.invariant_steps < 128,
        "expected linear invariant comparison work, got {} steps",
        chk.invariant_steps
    );
}

#[test]
fn saturated_memo_stays_linear_on_fresh_deep_invariant_generics() {
    let mut db = new_db();
    let (_, java_file) = db.add_java("class Box<T> {}");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let box_id = TypeId::new(
        db,
        DeclOrigin::Source(java_file),
        FqName::from_segments("", &["Box"]),
    );

    let mut chk = SubtypeChecker::new(db, view);

    // Saturate both `subtype_memo` and `invariant_memo` to `MAX_SUBTYPE_MEMO`
    // with distinct unrelated pairs.
    let dummies: Vec<Type<'_>> = (0..65)
        .map(|i| applied_ty(db, make_type_id(db, "p", &format!("D{i}")), &[]))
        .collect();
    'saturate: for (i, &lhs_dummy) in dummies.iter().enumerate() {
        for &rhs_dummy in &dummies[i + 1..] {
            if chk.subtype_memo.len() >= MAX_SUBTYPE_MEMO
                && chk.invariant_memo.len() >= MAX_SUBTYPE_MEMO
            {
                break 'saturate;
            }
            let lhs = applied_ty(db, box_id, &[TypeArg::Invariant(lhs_dummy)]);
            let rhs = applied_ty(db, box_id, &[TypeArg::Invariant(rhs_dummy)]);
            assert!(!chk.is_subtype(lhs, rhs));
        }
    }
    assert_eq!(chk.subtype_memo.len(), MAX_SUBTYPE_MEMO);
    assert_eq!(chk.invariant_memo.len(), MAX_SUBTYPE_MEMO);

    // Now check a fresh deeply nested invariant generic pair (depth 45).
    // Without clearing saturated memos, symmetric revisits would blow up
    // exponentially (`2^45` steps).
    let string_id = make_type_id(db, "java.lang", "String");
    let mut a = Type::new(
        db,
        TypeKind::Applied {
            base: string_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let mut b = Type::new(
        db,
        TypeKind::Applied {
            base: string_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Unknown,
    );
    for _ in 0..45 {
        a = applied_ty(db, box_id, &[TypeArg::Invariant(a)]);
        b = applied_ty(db, box_id, &[TypeArg::Invariant(b)]);
    }
    assert_ne!(a, b);

    chk.invariant_steps = 0;
    assert!(chk.is_subtype(a, b));
    assert!(chk.is_subtype(b, a));
    assert!(
        chk.invariant_steps < 500,
        "expected linear invariant comparison work after memo saturation, got {} steps",
        chk.invariant_steps
    );
    assert!(chk.subtype_memo.len() <= MAX_SUBTYPE_MEMO);
    assert!(chk.invariant_memo.len() <= MAX_SUBTYPE_MEMO);
}
