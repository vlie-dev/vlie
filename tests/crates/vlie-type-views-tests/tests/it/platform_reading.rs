// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_type_views::platform_reading`.

use std::collections::BTreeMap;

use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_salsa::{
    Compilation, CompilationId, DeclOrigin, FileCompilations, FqName, TestDb, TypeId,
};
use vlie_type_model::{
    CaptureBounds, CaptureSite, Nullability, PrimitiveType, Type, TypeArg, TypeKind,
    WarningEnhancementOrigin,
};
use vlie_type_views::kotlin_view::{array_element, primitive_of};
use vlie_type_views::platform_reading::{
    canonicalize_identities_in_view, canonicalize_type_in_view,
};

use crate::applied;

#[test]
fn canonicalize_type_in_view_projects_java_types_and_preserves_warning_enhancement() {
    let (mut db, sf) = TestDb::single_kotlin("class Box");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let box_id = resolve_type_id_in_view(db, view, "", "Box").expect("Box");
    let box_ty = applied(db, box_id, vec![], Nullability::NotNull);
    let java_int = Type::new_primitive(db, PrimitiveType::Int);
    let java_int_array = Type::new(db, TypeKind::Array(java_int), Nullability::NotNull);

    let kotlin_int = canonicalize_type_in_view(db, view, java_int);
    assert_eq!(primitive_of(db, kotlin_int), Some(PrimitiveType::Int));
    assert!(matches!(kotlin_int.kind(db), TypeKind::Applied { .. }));

    // Unchanged base type carrying a Java-typed WarningEnhancement projects the enhancement.
    let enhanced = box_ty.with_warning_enhancement(
        db,
        java_int_array,
        WarningEnhancementOrigin::JavaAnnotation,
    );
    let canonical = canonicalize_type_in_view(db, view, enhanced);
    let ew = canonical
        .warning_enhancement(db)
        .expect("warning enhancement preserved");
    assert_eq!(ew.origin, WarningEnhancementOrigin::JavaAnnotation);
    assert_eq!(
        array_element(db, view, ew.ty).and_then(|e| primitive_of(db, e)),
        Some(PrimitiveType::Int)
    );
}

#[test]
fn canonicalize_identities_in_view_survives_deep_nesting_without_projecting_primitives() {
    let (mut db, sf) = TestDb::single_kotlin("class Box");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let java_int = Type::new_primitive(db, PrimitiveType::Int);

    assert_eq!(
        canonicalize_identities_in_view(db, view, java_int),
        java_int
    );

    let mut deep = java_int;
    for _ in 0..200 {
        deep = Type::new(db, TypeKind::Array(deep), Nullability::NotNull);
    }
    let projected = canonicalize_type_in_view(db, view, deep);
    assert!(matches!(projected.kind(db), TypeKind::Flexible { .. }));
    assert!(!projected.has_java_type(db));
}

#[test]
fn canonicalize_replaces_expect_with_actual_across_every_compound_kind() {
    let mut db = TestDb::new();
    let (_, common_file) = db.add_kotlin("package kmp\nexpect class Token<T>\nclass Plain");
    let (_, jvm_file) = db.add_kotlin("package kmp\nactual class Token<T>");
    db.seal_workspace();

    let common_id = CompilationId {
        module: "lib".into(),
        name: "common".into(),
    };
    let jvm_id = CompilationId {
        module: "lib".into(),
        name: "jvm".into(),
    };
    let compilations = FileCompilations::new(
        db.db(),
        BTreeMap::from([(common_file, common_id.clone()), (jvm_file, jvm_id.clone())]),
        BTreeMap::from([
            (common_id.clone(), Compilation::default()),
            (
                jvm_id,
                Compilation {
                    depends_on: vec![common_id.clone()],
                    kmp_depends_on: vec![common_id],
                    ..Compilation::default()
                },
            ),
        ]),
    );
    db.db_mut().set_file_compilations(compilations);
    let db = db.db();

    let common_view = ClassViewKey::of_file(db, common_file);
    let jvm_view = ClassViewKey::of_file(db, jvm_file);

    let expect_tok = resolve_type_id_in_view(db, common_view, "kmp", "Token").expect("expect");
    let actual_tok = resolve_type_id_in_view(db, jvm_view, "kmp", "Token").expect("actual");
    let plain_id = resolve_type_id_in_view(db, common_view, "kmp", "Plain").expect("Plain");
    assert_ne!(expect_tok, actual_tok);

    let expect_ty = applied(db, expect_tok, vec![], Nullability::NotNull);
    let actual_ty = applied(db, actual_tok, vec![], Nullability::NotNull);
    let plain_ty = applied(db, plain_id, vec![], Nullability::NotNull);

    // 1. Applied base, args, and outer; unchanged Applied short-circuits.
    assert_eq!(
        canonicalize_identities_in_view(db, jvm_view, plain_ty),
        plain_ty
    );
    assert_eq!(
        canonicalize_identities_in_view(db, jvm_view, expect_ty),
        actual_ty
    );
    let nested_applied = Type::new(
        db,
        TypeKind::Applied {
            base: plain_id,
            args: Box::new([
                TypeArg::Invariant(expect_ty),
                TypeArg::Covariant(expect_ty),
                TypeArg::Contravariant(expect_ty),
                TypeArg::Star,
            ]),
            outer: Some(expect_ty),
        },
        Nullability::Nullable,
    );
    let mapped_applied = canonicalize_identities_in_view(db, jvm_view, nested_applied);
    assert_eq!(mapped_applied.nullability(db), Nullability::Nullable);
    let TypeKind::Applied { base, args, outer } = mapped_applied.kind(db) else {
        panic!("expected Applied");
    };
    assert_eq!(*base, plain_id);
    assert_eq!(*outer, Some(actual_ty));
    assert_eq!(
        args.as_ref(),
        [
            TypeArg::Invariant(actual_ty),
            TypeArg::Covariant(actual_ty),
            TypeArg::Contravariant(actual_ty),
            TypeArg::Star,
        ]
    );

    // 2. Array (changed & unchanged) preserving Java array under `canonicalize_identities_in_view`.
    let arr_expect = Type::new(db, TypeKind::Array(expect_ty), Nullability::NotNull);
    let arr_plain = Type::new(db, TypeKind::Array(plain_ty), Nullability::NotNull);
    assert_eq!(
        canonicalize_identities_in_view(db, jvm_view, arr_expect),
        Type::new(db, TypeKind::Array(actual_ty), Nullability::NotNull)
    );
    assert_eq!(
        canonicalize_identities_in_view(db, jvm_view, arr_plain),
        arr_plain
    );

    // 3. Intersection (changed & unchanged).
    let inter_changed = Type::new(
        db,
        TypeKind::Intersection(Box::new([plain_ty, expect_ty])),
        Nullability::NotNull,
    );
    let inter_unchanged = Type::new(
        db,
        TypeKind::Intersection(Box::new([plain_ty])),
        Nullability::NotNull,
    );
    assert_eq!(
        canonicalize_identities_in_view(db, jvm_view, inter_changed),
        Type::new(
            db,
            TypeKind::Intersection(Box::new([plain_ty, actual_ty])),
            Nullability::NotNull,
        )
    );
    assert_eq!(
        canonicalize_identities_in_view(db, jvm_view, inter_unchanged),
        inter_unchanged
    );

    // 4. Function (changed & unchanged).
    let fn_changed = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(expect_ty),
            params: Box::new([plain_ty, expect_ty]),
            ret: expect_ty,
            suspend: true,
        },
        Nullability::NotNull,
    );
    let fn_unchanged = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([plain_ty]),
            ret: plain_ty,
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        canonicalize_identities_in_view(db, jvm_view, fn_changed),
        Type::new(
            db,
            TypeKind::Function {
                receiver: Some(actual_ty),
                params: Box::new([plain_ty, actual_ty]),
                ret: actual_ty,
                suspend: true,
            },
            Nullability::NotNull,
        )
    );
    assert_eq!(
        canonicalize_identities_in_view(db, jvm_view, fn_unchanged),
        fn_unchanged
    );

    // 5. Flexible (changed & unchanged).
    let flex_changed = Type::new(
        db,
        TypeKind::Flexible {
            lower: expect_ty,
            upper: expect_ty.or_null(db),
        },
        Nullability::Unknown,
    );
    let flex_unchanged = Type::new(
        db,
        TypeKind::Flexible {
            lower: plain_ty,
            upper: plain_ty.or_null(db),
        },
        Nullability::Unknown,
    );
    assert_eq!(
        canonicalize_identities_in_view(db, jvm_view, flex_changed),
        Type::new(
            db,
            TypeKind::Flexible {
                lower: actual_ty,
                upper: actual_ty.or_null(db),
            },
            Nullability::Unknown,
        )
    );
    assert_eq!(
        canonicalize_identities_in_view(db, jvm_view, flex_unchanged),
        flex_unchanged
    );

    // 6. TypeParam with class origin vs non-class origin (MethodTypeParams stays unchanged).
    let tp_expect = Type::new(
        db,
        TypeKind::TypeParam {
            owner: expect_tok,
            index: 0,
        },
        Nullability::NotNull,
    );
    let tp_plain = Type::new(
        db,
        TypeKind::TypeParam {
            owner: plain_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let method_owner = TypeId::new(
        db,
        DeclOrigin::MethodTypeParams {
            file: common_file,
            top_level: 0,
            nesting: Box::default(),
            member_index: 0,
        },
        FqName::from_segments("kmp", &["Token"]),
    );
    let tp_method = Type::new(
        db,
        TypeKind::TypeParam {
            owner: method_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        canonicalize_identities_in_view(db, jvm_view, tp_expect),
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: actual_tok,
                index: 0,
            },
            Nullability::NotNull,
        )
    );
    assert_eq!(
        canonicalize_identities_in_view(db, jvm_view, tp_plain),
        tp_plain
    );
    assert_eq!(
        canonicalize_identities_in_view(db, jvm_view, tp_method),
        tp_method
    );

    // 7. Captured (owner, upper, lower, siblings changed vs unchanged).
    let cap_changed = Type::new(
        db,
        TypeKind::Captured {
            owner: expect_tok,
            index: 0,
            upper: expect_ty,
            lower: Some(expect_ty),
            site: CaptureSite::Receiver,
            siblings: Box::new([CaptureBounds {
                index: 1,
                upper: expect_ty,
                lower: Some(plain_ty),
            }]),
        },
        Nullability::NotNull,
    );
    let mapped_cap = canonicalize_identities_in_view(db, jvm_view, cap_changed);
    assert_eq!(
        mapped_cap,
        Type::new(
            db,
            TypeKind::Captured {
                owner: actual_tok,
                index: 0,
                upper: actual_ty,
                lower: Some(actual_ty),
                site: CaptureSite::Receiver,
                siblings: Box::new([CaptureBounds {
                    index: 1,
                    upper: actual_ty,
                    lower: Some(plain_ty),
                }]),
            },
            Nullability::NotNull,
        )
    );
    let cap_unchanged = Type::new(
        db,
        TypeKind::Captured {
            owner: plain_id,
            index: 0,
            upper: plain_ty,
            lower: None,
            site: CaptureSite::Receiver,
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    assert_eq!(
        canonicalize_identities_in_view(db, jvm_view, cap_unchanged),
        cap_unchanged
    );

    // 8. Leaf type with warning enhancement carrying expect_ty updates only the enhancement.
    let err_with_warn = Type::new_error(db).with_warning_enhancement(
        db,
        expect_ty,
        WarningEnhancementOrigin::JavaAnnotation,
    );
    let mapped_err = canonicalize_identities_in_view(db, jvm_view, err_with_warn);
    assert_eq!(
        mapped_err.warning_enhancement(db).map(|w| w.ty),
        Some(actual_ty)
    );
}
