// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for type arguments, declared and fallback type parameters,
//! enclosing inner classes, and wildcard captures in `vlie-type-display`.

use vlie_declaration_index::resolve_type_id_from;
use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
use vlie_test_mocks::capture_fixtures::{MutualCaptures, mutual_db};
use vlie_type_model::{CaptureSite, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::{applied, applied_null, class_id, int_ty, new_db, printer};

#[test]
fn type_arg_all_variants_kotlin_and_java() {
    let db = new_db();
    let kt = printer(db.db());
    let java = printer(db.db()).with_kotlin_style(false);
    let int = int_ty(db.db());

    assert_eq!(kt.display_type_arg(&TypeArg::Star), "*");
    assert_eq!(java.display_type_arg(&TypeArg::Star), "?");

    assert_eq!(kt.display_type_arg(&TypeArg::Invariant(int)), "Int");
    assert_eq!(java.display_type_arg(&TypeArg::Invariant(int)), "int");

    assert_eq!(kt.display_type_arg(&TypeArg::Covariant(int)), "out Int");
    assert_eq!(
        java.display_type_arg(&TypeArg::Covariant(int)),
        "? extends int"
    );

    assert_eq!(kt.display_type_arg(&TypeArg::Contravariant(int)), "in Int");
    assert_eq!(
        java.display_type_arg(&TypeArg::Contravariant(int)),
        "? super int"
    );
}

#[test]
fn applied_with_multiple_type_args_and_mixed_variances() {
    let db = new_db();
    let map_id = class_id(db.db(), "app", &["Tuple"]);
    let a = applied(db.db(), class_id(db.db(), "app", &["A"]), vec![]);
    let b = applied(db.db(), class_id(db.db(), "app", &["B"]), vec![]);
    let ty = applied(
        db.db(),
        map_id,
        vec![
            TypeArg::Invariant(a),
            TypeArg::Covariant(b),
            TypeArg::Contravariant(a),
            TypeArg::Star,
        ],
    );
    assert_eq!(
        printer(db.db()).display_type(ty),
        "Tuple<A, out B, in A, *>"
    );
    assert_eq!(
        printer(db.db()).with_kotlin_style(false).display_type(ty),
        "Tuple<A, ? extends B, ? super A, ?>"
    );
}

#[test]
fn applied_with_outer_enclosing_types_and_type_args() {
    let db = new_db();
    let outer_id = class_id(db.db(), "app.model", &["Outer"]);
    let inner_id = class_id(db.db(), "app.model", &["Outer", "Inner"]);
    let deep_id = class_id(db.db(), "app.model", &["Outer", "Inner", "Leaf"]);
    let str_ty = applied(db.db(), class_id(db.db(), "app", &["Key"]), vec![]);
    let val_ty = applied(db.db(), class_id(db.db(), "app", &["Val"]), vec![]);

    let outer = applied(db.db(), outer_id, vec![TypeArg::Invariant(str_ty)]);
    let inner = Type::new(
        db.db(),
        TypeKind::Applied {
            base: inner_id,
            args: Box::new([TypeArg::Invariant(val_ty)]),
            outer: Some(outer),
        },
        Nullability::NotNull,
    );
    assert_eq!(
        printer(db.db()).display_type(inner),
        "Outer<Key>.Inner<Val>"
    );
    assert_eq!(
        printer(db.db()).with_short_names(false).display_type(inner),
        "app.model.Outer<app.Key>.Inner<app.Val>"
    );
    assert_eq!(
        printer(db.db())
            .with_kotlin_style(false)
            .display_type(inner),
        "Outer<Key>.Inner<Val>"
    );

    // Three-level outer chain with higher depth cap.
    let leaf = Type::new(
        db.db(),
        TypeKind::Applied {
            base: deep_id,
            args: Box::default(),
            outer: Some(inner),
        },
        Nullability::Nullable,
    );
    assert_eq!(
        printer(db.db()).with_max_depth(5).display_type(leaf),
        "Outer<Key>.Inner<Val>.Leaf?"
    );
}

#[test]
fn applied_with_outer_and_empty_class_path_falls_back_to_empty() {
    let db = new_db();
    let outer = applied(db.db(), class_id(db.db(), "app", &["Outer"]), vec![]);
    let inner_id = TypeId::new(db.db(), DeclOrigin::Error, FqName::empty());
    let with_outer = Type::new(
        db.db(),
        TypeKind::Applied {
            base: inner_id,
            args: Box::default(),
            outer: Some(outer),
        },
        Nullability::NotNull,
    );
    assert_eq!(printer(db.db()).display_type(with_outer), "Outer.<empty>");

    let bare_empty = applied(db.db(), inner_id, vec![]);
    assert_eq!(printer(db.db()).display_type(bare_empty), "<empty>");
    assert_eq!(
        printer(db.db())
            .with_short_names(false)
            .display_type(bare_empty),
        ""
    );
}

#[test]
fn declared_type_params_resolve_names_from_source_and_fallback_when_out_of_range() {
    let (mut db, file) = TestDb::single_java("package p; class Pair<Key, Value> {}");
    db.seal_workspace();
    let db = db.db();
    let pair = resolve_type_id_from(db, file.file_id(db), "p", "Pair").expect("Pair");

    let k = Type::new(
        db,
        TypeKind::TypeParam {
            owner: pair,
            index: 0,
        },
        Nullability::NotNull,
    );
    let v_null = Type::new(
        db,
        TypeKind::TypeParam {
            owner: pair,
            index: 1,
        },
        Nullability::Nullable,
    );
    let oob = Type::new(
        db,
        TypeKind::TypeParam {
            owner: pair,
            index: 2,
        },
        Nullability::NotNull,
    );

    let kt = printer(db);
    let java = printer(db).with_kotlin_style(false);
    assert_eq!(kt.display_type(k), "Key");
    assert_eq!(kt.display_type(v_null), "Value?");
    assert_eq!(kt.display_type(oob), "T2");
    assert_eq!(java.display_type(k), "Key");
    assert_eq!(java.display_type(v_null), "Value");
    assert_eq!(java.display_type(oob), "T2");

    // Orphan capture self-placeholder for a real declared parameter resolves to its name.
    let orphan_self = Type::capture_self_placeholder(db, pair, 1);
    assert_eq!(kt.display_type(orphan_self), "Value");
}

#[test]
fn type_param_fallback_format_on_synthetic_owner() {
    let db = new_db();
    let owner = class_id(db.db(), "test", &["Foo"]);
    let ty = Type::new(
        db.db(),
        TypeKind::TypeParam { owner, index: 3 },
        Nullability::NotNull,
    );
    assert_eq!(printer(db.db()).display_type(ty), "T3");
}

#[test]
fn orphan_capture_self_placeholder_does_not_leak_internal_index() {
    let db = new_db();
    let enum_id = class_id(db.db(), "java.lang", &["Enum"]);
    let self_ph = Type::capture_self_placeholder(db.db(), enum_id, 0);
    let p = printer(db.db()).with_kotlin_style(false);
    assert_eq!(p.display_type(self_ph), "T0");
}

#[test]
fn captured_bounds_cover_unbounded_upper_and_lower_forms() {
    let db = new_db();
    let list_id = class_id(db.db(), "java.util", &["List"]);
    let object_ty = applied(db.db(), class_id(db.db(), "java.lang", &["Object"]), vec![]);
    let number_ty = applied(db.db(), class_id(db.db(), "app", &["Number"]), vec![]);
    let string_ty = applied(db.db(), class_id(db.db(), "app", &["Str"]), vec![]);

    let unbounded = Type::new(
        db.db(),
        TypeKind::Captured {
            owner: list_id,
            index: 0,
            upper: object_ty,
            lower: None,
            site: CaptureSite::Receiver,
            siblings: Box::default(),
        },
        Nullability::Unknown,
    );
    let upper_bounded = Type::new(
        db.db(),
        TypeKind::Captured {
            owner: list_id,
            index: 0,
            upper: number_ty,
            lower: None,
            site: CaptureSite::Argument(0),
            siblings: Box::default(),
        },
        Nullability::Unknown,
    );
    let lower_bounded = Type::new(
        db.db(),
        TypeKind::Captured {
            owner: list_id,
            index: 0,
            upper: object_ty,
            lower: Some(string_ty),
            site: CaptureSite::Argument(1),
            siblings: Box::default(),
        },
        Nullability::Unknown,
    );
    // Lower bound takes precedence even when upper is narrower than Object.
    let lower_and_upper = Type::new(
        db.db(),
        TypeKind::Captured {
            owner: list_id,
            index: 0,
            upper: number_ty,
            lower: Some(string_ty),
            site: CaptureSite::Argument(2),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );

    let p = printer(db.db()).with_kotlin_style(false);
    assert_eq!(p.display_type(unbounded), "capture#1 of ?");
    assert_eq!(
        p.display_type(upper_bounded),
        "capture#2 of ? extends Number"
    );
    assert_eq!(p.display_type(lower_bounded), "capture#3 of ? super Str");
    assert_eq!(p.display_type(lower_and_upper), "capture#4 of ? super Str");

    // In Kotlin style, outer nullability suffix applies to captures too.
    let kt = printer(db.db());
    assert_eq!(kt.display_type(unbounded), "capture#1 of ?!");
    assert_eq!(kt.display_type(lower_and_upper), "capture#2 of ? super Str");
}

#[test]
fn f_bounded_capture_decodes_self_placeholder() {
    let db = new_db();
    let enum_id = class_id(db.db(), "java.lang", &["Enum"]);
    let self_ph = Type::capture_self_placeholder(db.db(), enum_id, 0);
    let enum_of_self = applied(db.db(), enum_id, vec![TypeArg::Invariant(self_ph)]);
    let cap = Type::new(
        db.db(),
        TypeKind::Captured {
            owner: enum_id,
            index: 0,
            upper: enum_of_self,
            lower: None,
            site: CaptureSite::Expression(0),
            siblings: Box::default(),
        },
        Nullability::Unknown,
    );
    let p = printer(db.db()).with_kotlin_style(false);
    assert_eq!(
        p.display_type(cap),
        "capture#1 of ? extends Enum<capture#1>"
    );
}

#[test]
fn nested_distinct_captures_assign_sequential_numbers_across_methods() {
    let db = new_db();
    let box_id = class_id(db.db(), "app", &["Box"]);
    let object_ty = applied(db.db(), class_id(db.db(), "java.lang", &["Object"]), vec![]);

    let inner_cap = Type::new(
        db.db(),
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: object_ty,
            lower: None,
            site: CaptureSite::Argument(1),
            siblings: Box::default(),
        },
        Nullability::Unknown,
    );
    let outer_cap = Type::new(
        db.db(),
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: applied(db.db(), box_id, vec![TypeArg::Invariant(inner_cap)]),
            lower: None,
            site: CaptureSite::Receiver,
            siblings: Box::default(),
        },
        Nullability::Unknown,
    );

    let p = printer(db.db()).with_kotlin_style(false).with_max_depth(5);
    assert_eq!(
        p.display_type(outer_cap),
        "capture#1 of ? extends Box<capture#2 of ?>"
    );
    // Subsequent `display_type_arg` and `display_parts` share the same numbering.
    assert_eq!(
        p.display_type_arg(&TypeArg::Covariant(inner_cap)),
        "? extends capture#2 of ?"
    );
    let parts_text: String = p
        .display_parts(outer_cap)
        .into_iter()
        .map(|pt| pt.text)
        .collect();
    assert_eq!(parts_text, "capture#1 of ? extends Box<capture#2 of ?>");

    // A fresh printer starts numbering back at 1.
    let fresh = printer(db.db()).with_kotlin_style(false);
    assert_eq!(fresh.display_type(inner_cap), "capture#1 of ?");
}

#[test]
fn distinct_captures_get_distinct_numbers_in_one_rendering() {
    let db = new_db();
    let list_id = class_id(db.db(), "java.util", &["List"]);
    let object_ty = applied(db.db(), class_id(db.db(), "java.lang", &["Object"]), vec![]);
    let cap1 = Type::new(
        db.db(),
        TypeKind::Captured {
            owner: list_id,
            index: 0,
            upper: object_ty,
            lower: None,
            site: CaptureSite::Receiver,
            siblings: Box::default(),
        },
        Nullability::Unknown,
    );
    let cap2 = Type::new(
        db.db(),
        TypeKind::Captured {
            owner: list_id,
            index: 0,
            upper: object_ty,
            lower: None,
            site: CaptureSite::Argument(0),
            siblings: Box::default(),
        },
        Nullability::Unknown,
    );
    let list1 = applied(db.db(), list_id, vec![TypeArg::Invariant(cap1)]);
    let list2 = applied(db.db(), list_id, vec![TypeArg::Invariant(cap2)]);
    let p = printer(db.db()).with_kotlin_style(false);
    assert_eq!(p.display_type(list1), "List<capture#1 of ?>");
    assert_eq!(p.display_type(list2), "List<capture#2 of ?>");
    assert_eq!(p.display_type(cap1), "capture#1 of ?");
}

#[test]
fn mutually_bounded_captures_keep_one_number_through_each_other() {
    let (db, file) = mutual_db();
    let db = db.db();
    let captures = MutualCaptures::at(db, file, CaptureSite::Expression(0));
    let p = printer(db).with_kotlin_style(false);
    assert_eq!(
        p.display_type(captures.s),
        "capture#1 of ? extends Shape<capture#1, capture#2 of ? extends ...>"
    );
    assert_eq!(
        p.display_type(captures.p),
        "capture#2 of ? extends Para<capture#1 of ? extends ..., capture#2>"
    );
    let deep = printer(db).with_kotlin_style(false).with_max_depth(6);
    assert_eq!(
        deep.display_type(captures.s),
        "capture#1 of ? extends Shape<capture#1, capture#2 of ? extends Para<capture#1, capture#2>>"
    );
}

#[test]
fn self_placeholder_for_different_owner_inside_active_capture_does_not_alias() {
    let db = new_db();
    let owner_a = class_id(db.db(), "app", &["A"]);
    let owner_b = class_id(db.db(), "app", &["B"]);
    let foreign_ph = Type::capture_self_placeholder(db.db(), owner_b, 0);
    let upper = applied(db.db(), owner_b, vec![TypeArg::Invariant(foreign_ph)]);
    let cap = Type::new(
        db.db(),
        TypeKind::Captured {
            owner: owner_a,
            index: 0,
            upper,
            lower: None,
            site: CaptureSite::Receiver,
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let p = printer(db.db()).with_kotlin_style(false);
    assert_eq!(p.display_type(cap), "capture#1 of ? extends B<T0>");
}

#[test]
fn direct_same_key_capture_inside_bound_renders_short_reference() {
    let db = new_db();
    let owner = class_id(db.db(), "app", &["Rec"]);
    let object_ty = applied(db.db(), class_id(db.db(), "java.lang", &["Object"]), vec![]);
    let inner_same_key = Type::new(
        db.db(),
        TypeKind::Captured {
            owner,
            index: 0,
            upper: object_ty,
            lower: None,
            site: CaptureSite::Expression(9),
            siblings: Box::default(),
        },
        Nullability::Unknown,
    );
    let outer_same_key = Type::new(
        db.db(),
        TypeKind::Captured {
            owner,
            index: 0,
            upper: applied_null(
                db.db(),
                owner,
                vec![TypeArg::Invariant(inner_same_key)],
                Nullability::NotNull,
            ),
            lower: None,
            site: CaptureSite::Expression(9),
            siblings: Box::default(),
        },
        Nullability::Unknown,
    );
    let p = printer(db.db()).with_kotlin_style(false).with_max_depth(5);
    assert_eq!(
        p.display_type(outer_same_key),
        "capture#1 of ? extends Rec<capture#1>"
    );
    // Unused primitive import guard: keep check against primitive bound too.
    let prim_arg = TypeArg::Invariant(Type::new_primitive(db.db(), PrimitiveType::Short));
    assert_eq!(p.display_type_arg(&prim_arg), "short");
}
