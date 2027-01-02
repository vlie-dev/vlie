// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for default configuration, short vs qualified names, cross-language
//! mapped-type spelling, structured `TypePart` merging, and depth truncation.

use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_type_display::{TypePart, TypePrinter};
use vlie_type_model::{CaptureSite, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::{applied, applied_null, class_id, int_ty, new_db, printer};

#[test]
fn defaults_follow_spec() {
    let db = new_db();
    let db = db.db();
    let p = TypePrinter::new(db);
    let int = Type::new_primitive(db, PrimitiveType::Int);
    assert_eq!(p.display_type(int), "Int");
    let base = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("p", &["Target"]),
    );
    let leaf = applied(db, base, vec![]);
    assert_eq!(p.display_type(leaf), "Target");
    let nested = (0..3).fold(leaf, |element, _| {
        Type::new(db, TypeKind::Array(element), Nullability::NotNull)
    });
    assert_eq!(p.display_type(nested), "Array<Array<Array<...>>>");
    let array = Type::new(db, TypeKind::Array(leaf), Nullability::NotNull);
    assert_eq!(p.display_type(array), "Array<Target>");
    let deeper = TypePrinter::new(db).with_max_depth(4);
    assert_eq!(deeper.display_type(nested), "Array<Array<Array<Target>>>");
}

#[test]
fn qualified_names_top_level_nested_and_default_package() {
    let db = new_db();
    let list = class_id(db.db(), "app", &["Box"]);
    let item = class_id(db.db(), "app.model", &["Outer", "Item"]);
    let item_ty = applied(db.db(), item, vec![]);
    let ty = applied(db.db(), list, vec![TypeArg::Invariant(item_ty)]);

    assert_eq!(printer(db.db()).display_type(ty), "Box<Item>");
    let qualified = printer(db.db()).with_short_names(false);
    assert_eq!(qualified.display_type(ty), "app.Box<app.model.Outer.Item>");
    assert_eq!(qualified.display_type(item_ty), "app.model.Outer.Item");

    let root = class_id(db.db(), "", &["Top"]);
    assert_eq!(
        qualified.display_type(applied(db.db(), root, vec![])),
        "Top"
    );
    let root_nested = class_id(db.db(), "", &["Top", "Child"]);
    assert_eq!(
        qualified.display_type(applied(db.db(), root_nested, vec![])),
        "Top.Child"
    );
}

#[test]
fn mapped_and_unmapped_classes_spell_in_reader_language() {
    let db = new_db();
    let j_string = class_id(db.db(), "java.lang", &["String"]);
    let j_list = class_id(db.db(), "java.util", &["List"]);
    let j_entry = class_id(db.db(), "java.util", &["Map", "Entry"]);
    let j_file = class_id(db.db(), "java.io", &["File"]);

    let k_string = class_id(db.db(), "kotlin", &["String"]);
    let k_list = class_id(db.db(), "kotlin.collections", &["List"]);
    let k_entry = class_id(db.db(), "kotlin.collections", &["Map", "Entry"]);
    let k_duration = class_id(db.db(), "kotlin.time", &["Duration"]);

    let custom = class_id(db.db(), "app", &["Helper"]);

    let j_list_str = applied(
        db.db(),
        j_list,
        vec![TypeArg::Invariant(applied(db.db(), j_string, vec![]))],
    );
    let k_list_str = applied(
        db.db(),
        k_list,
        vec![TypeArg::Invariant(applied(db.db(), k_string, vec![]))],
    );

    let kt_short = printer(db.db());
    let kt_full = printer(db.db()).with_short_names(false);
    let java_short = printer(db.db()).with_kotlin_style(false);
    let java_full = printer(db.db())
        .with_kotlin_style(false)
        .with_short_names(false);

    // Mapped JVM -> Kotlin in Kotlin style.
    assert_eq!(kt_short.display_type(j_list_str), "List<String>");
    assert_eq!(
        kt_full.display_type(j_list_str),
        "kotlin.collections.List<kotlin.String>"
    );
    assert_eq!(
        kt_short.display_type(applied(db.db(), j_entry, vec![])),
        "Entry"
    );
    assert_eq!(
        kt_full.display_type(applied(db.db(), j_entry, vec![])),
        "kotlin.collections.Map.Entry"
    );

    // Unmapped `java.*` class keeps its JVM name in Kotlin style.
    let file_ty = applied(db.db(), j_file, vec![]);
    assert_eq!(kt_short.display_type(file_ty), "File");
    assert_eq!(kt_full.display_type(file_ty), "java.io.File");

    // Mapped Kotlin -> JVM in Java style.
    assert_eq!(java_short.display_type(k_list_str), "List<String>");
    assert_eq!(
        java_full.display_type(k_list_str),
        "java.util.List<java.lang.String>"
    );
    assert_eq!(
        java_short.display_type(applied(db.db(), k_entry, vec![])),
        "Entry"
    );
    assert_eq!(
        java_full.display_type(applied(db.db(), k_entry, vec![])),
        "java.util.Map.Entry"
    );

    // Unmapped `kotlin.*` class keeps its Kotlin name in Java style.
    let duration_ty = applied(db.db(), k_duration, vec![]);
    assert_eq!(java_short.display_type(duration_ty), "Duration");
    assert_eq!(java_full.display_type(duration_ty), "kotlin.time.Duration");

    // Unmapped non-stdlib class spells identically in both styles.
    let helper_ty = applied(db.db(), custom, vec![]);
    assert_eq!(kt_short.display_type(helper_ty), "Helper");
    assert_eq!(java_short.display_type(helper_ty), "Helper");
    assert_eq!(kt_full.display_type(helper_ty), "app.Helper");
    assert_eq!(java_full.display_type(helper_ty), "app.Helper");
}

#[test]
fn display_parts_merges_unnamed_text_and_links_applied_bases() {
    let db = new_db();
    let map_id = class_id(db.db(), "java.util", &["Map"]);
    let str_id = class_id(db.db(), "java.lang", &["String"]);
    let helper_id = class_id(db.db(), "app", &["Helper"]);
    let map_ty = applied_null(
        db.db(),
        map_id,
        vec![
            TypeArg::Invariant(applied(db.db(), str_id, vec![])),
            TypeArg::Covariant(applied_null(
                db.db(),
                helper_id,
                vec![],
                Nullability::Nullable,
            )),
        ],
        Nullability::Nullable,
    );

    let kt_parts = printer(db.db()).display_parts(map_ty);
    assert_eq!(
        kt_parts,
        vec![
            TypePart {
                text: "Map".into(),
                names: Some(map_id),
            },
            TypePart {
                text: "<".into(),
                names: None,
            },
            TypePart {
                text: "String".into(),
                names: Some(str_id),
            },
            TypePart {
                text: ", out ".into(),
                names: None,
            },
            TypePart {
                text: "Helper".into(),
                names: Some(helper_id),
            },
            TypePart {
                text: "?>?".into(),
                names: None,
            },
        ]
    );
    let joined: String = kt_parts.into_iter().map(|p| p.text).collect();
    assert_eq!(joined, printer(db.db()).display_type(map_ty));

    // Qualified Java-style mapping still links the original Kotlin TypeId.
    let k_list = class_id(db.db(), "kotlin.collections", &["List"]);
    let k_str = class_id(db.db(), "kotlin", &["String"]);
    let k_ty = applied(
        db.db(),
        k_list,
        vec![TypeArg::Invariant(applied(db.db(), k_str, vec![]))],
    );
    let java_parts = printer(db.db())
        .with_kotlin_style(false)
        .with_short_names(false)
        .display_parts(k_ty);
    assert_eq!(
        java_parts,
        vec![
            TypePart {
                text: "java.util.List".into(),
                names: Some(k_list),
            },
            TypePart {
                text: "<".into(),
                names: None,
            },
            TypePart {
                text: "java.lang.String".into(),
                names: Some(k_str),
            },
            TypePart {
                text: ">".into(),
                names: None,
            },
        ]
    );

    // Outer + inner applied type preserves distinct TypeId links for both.
    let outer_id = class_id(db.db(), "app", &["Outer"]);
    let inner_id = class_id(db.db(), "app", &["Outer", "Inner"]);
    let inner_ty = Type::new(
        db.db(),
        TypeKind::Applied {
            base: inner_id,
            args: Box::default(),
            outer: Some(applied(db.db(), outer_id, vec![])),
        },
        Nullability::NotNull,
    );
    assert_eq!(
        printer(db.db()).display_parts(inner_ty),
        vec![
            TypePart {
                text: "Outer".into(),
                names: Some(outer_id),
            },
            TypePart {
                text: ".".into(),
                names: None,
            },
            TypePart {
                text: "Inner".into(),
                names: Some(inner_id),
            },
        ]
    );

    // Unnamed-only function type collapses into a single unnamed TypePart.
    let fn_ty = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: Some(int_ty(db.db())),
            params: Box::new([Type::new_primitive(db.db(), PrimitiveType::Boolean)]),
            ret: Type::new_unit(db.db()),
            suspend: true,
        },
        Nullability::Nullable,
    );
    assert_eq!(
        printer(db.db()).display_parts(fn_ty),
        vec![TypePart {
            text: "(suspend Int.(Boolean) -> Unit)?".into(),
            names: None,
        }]
    );
}

#[test]
fn truncation_applies_across_every_nested_kind() {
    let db = new_db();
    let int = int_ty(db.db());
    let box_id = class_id(db.db(), "app", &["Box"]);

    // max_depth = 0 truncates immediately at root; display_type_arg still prints variance prefix.
    let zero_kt = printer(db.db()).with_max_depth(0);
    let zero_java = printer(db.db()).with_max_depth(0).with_kotlin_style(false);
    assert_eq!(zero_kt.display_type(int), "...");
    assert_eq!(
        zero_kt.display_type_arg(&TypeArg::Covariant(int)),
        "out ..."
    );
    assert_eq!(
        zero_java.display_type_arg(&TypeArg::Contravariant(int)),
        "? super ..."
    );
    assert_eq!(zero_kt.display_type_arg(&TypeArg::Star), "*");
    assert_eq!(zero_java.display_type_arg(&TypeArg::Star), "?");

    // Arrays in Kotlin and Java styles.
    let arr1 = Type::new(db.db(), TypeKind::Array(int), Nullability::NotNull);
    let arr2 = Type::new(db.db(), TypeKind::Array(arr1), Nullability::NotNull);
    let arr3 = Type::new(db.db(), TypeKind::Array(arr2), Nullability::NotNull);
    let arr4 = Type::new(db.db(), TypeKind::Array(arr3), Nullability::NotNull);
    assert_eq!(
        printer(db.db()).display_type(arr4),
        "Array<Array<Array<...>>>"
    );
    assert_eq!(
        printer(db.db()).with_max_depth(2).display_type(arr3),
        "Array<Array<...>>"
    );
    assert_eq!(
        printer(db.db())
            .with_max_depth(2)
            .with_kotlin_style(false)
            .display_type(arr2),
        "...[][]"
    );

    // Flexible type checks depth + 1 >= max_depth before rendering lower.
    let flex = Type::new(
        db.db(),
        TypeKind::Flexible {
            lower: int,
            upper: int,
        },
        Nullability::Unknown,
    );
    let arr_flex = Type::new(db.db(), TypeKind::Array(flex), Nullability::NotNull);
    assert_eq!(
        printer(db.db()).with_max_depth(1).display_type(flex),
        "...!"
    );
    assert_eq!(
        printer(db.db()).with_max_depth(2).display_type(arr_flex),
        "Array<...!>"
    );
    assert_eq!(
        printer(db.db()).with_max_depth(3).display_type(arr_flex),
        "Array<Int!>"
    );

    // Applied type arguments and outer enclosing types respect max_depth.
    let nested_box = applied(
        db.db(),
        box_id,
        vec![TypeArg::Invariant(applied(
            db.db(),
            box_id,
            vec![TypeArg::Invariant(int)],
        ))],
    );
    assert_eq!(
        printer(db.db()).with_max_depth(1).display_type(nested_box),
        "Box<...>"
    );
    assert_eq!(
        printer(db.db()).with_max_depth(2).display_type(nested_box),
        "Box<Box<...>>"
    );

    // Enclosing outer types truncate at depth + 1 independently of inner args.
    let outer_id = class_id(db.db(), "app", &["Outer"]);
    let inner_id = class_id(db.db(), "app", &["Outer", "Inner"]);
    let outer_ty = applied(db.db(), outer_id, vec![TypeArg::Invariant(int)]);
    let inner_with_outer = Type::new(
        db.db(),
        TypeKind::Applied {
            base: inner_id,
            args: Box::new([TypeArg::Invariant(int)]),
            outer: Some(outer_ty),
        },
        Nullability::NotNull,
    );
    assert_eq!(
        printer(db.db())
            .with_max_depth(1)
            .display_type(inner_with_outer),
        "....Inner<...>"
    );
    assert_eq!(
        printer(db.db())
            .with_max_depth(2)
            .display_type(inner_with_outer),
        "Outer<...>.Inner<Int>"
    );
    assert_eq!(
        printer(db.db())
            .with_max_depth(3)
            .display_type(inner_with_outer),
        "Outer<Int>.Inner<Int>"
    );

    // Function receiver, params, and return truncate at max_depth = 1.
    let fn_ty = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: Some(int),
            params: Box::new([int]),
            ret: int,
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        printer(db.db()).with_max_depth(1).display_type(fn_ty),
        "....(...) -> ..."
    );

    // Intersection parts truncate at max_depth = 1.
    let inter = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([int, Type::new_unit(db.db())])),
        Nullability::NotNull,
    );
    assert_eq!(
        printer(db.db()).with_max_depth(1).display_type(inter),
        "... & ..."
    );

    // Capture upper and lower bounds truncate at max_depth = 1.
    let upper_cap = Type::new(
        db.db(),
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: applied(db.db(), box_id, vec![]),
            lower: None,
            site: CaptureSite::Receiver,
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let lower_cap = Type::new(
        db.db(),
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: applied(db.db(), box_id, vec![]),
            lower: Some(int),
            site: CaptureSite::Argument(0),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let d1 = printer(db.db()).with_max_depth(1).with_kotlin_style(false);
    assert_eq!(d1.display_type(upper_cap), "capture#1 of ? extends ...");
    assert_eq!(d1.display_type(lower_cap), "capture#2 of ? super ...");
}
