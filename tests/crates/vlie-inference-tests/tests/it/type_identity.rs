// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::FunctionLoc;
use vlie_test_mocks::TestDb;
use vlie_type_hierarchy::identity::{param_requires_identity, value_based_where_identity_expected};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

#[test]
fn value_based_where_identity_expected_finds_nested_and_handles_deep_arrays() {
    let mut db = TestDb::new();
    let (_, file) = db.add_java(
        "@jdk.internal.ValueBased final class Val {}\n\
             class Plain {}\n\
             class Holder<@jdk.internal.RequiresIdentity T> {}\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let val_id = resolve_type_id_in_view(db, view, "", "Val").expect("Val");
    let plain_id = resolve_type_id_in_view(db, view, "", "Plain").expect("Plain");
    let holder_id = resolve_type_id_in_view(db, view, "", "Holder").expect("Holder");

    let val_ty = Type::new(
        db,
        TypeKind::Applied {
            base: val_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let plain_ty = Type::new(
        db,
        TypeKind::Applied {
            base: plain_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let holder_val = Type::new(
        db,
        TypeKind::Applied {
            base: holder_id,
            args: Box::new([TypeArg::Invariant(val_ty)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let holder_plain = Type::new(
        db,
        TypeKind::Applied {
            base: holder_id,
            args: Box::new([TypeArg::Invariant(plain_ty)]),
            outer: None,
        },
        Nullability::NotNull,
    );

    assert_eq!(
        value_based_where_identity_expected(db, view, holder_val),
        Some(val_ty)
    );
    assert_eq!(
        value_based_where_identity_expected(
            db,
            view,
            Type::new(db, TypeKind::Array(holder_val), Nullability::NotNull)
        ),
        Some(val_ty)
    );
    assert_eq!(
        value_based_where_identity_expected(db, view, holder_plain),
        None
    );

    // Deeply nested arrays beyond the depth cap terminate cleanly.
    let mut deep = holder_val;
    for _ in 0..100 {
        deep = Type::new(db, TypeKind::Array(deep), Nullability::NotNull);
    }
    assert_eq!(value_based_where_identity_expected(db, view, deep), None);
}

#[test]
fn param_requires_identity_detects_source_and_local_class_params() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (_, file) = db.add_java(
        "class Host {\n\
                 void top(@jdk.internal.RequiresIdentity Object a, Object b) {\n\
                     class Local {\n\
                         void inner(@jdk.internal.RequiresIdentity Object x, Object y) {}\n\
                     }\n\
                 }\n\
             }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let host = resolve_type_id_in_view(db, view, "", "Host").expect("Host");
    assert!(param_requires_identity(db, file, host, 0, 0));
    assert!(!param_requires_identity(db, file, host, 0, 1));

    let func = FunctionLoc::of_member(db, file, ItemLoc::top_level(0), 0);
    let bwsm = vlie_hir_queries::function_body(db, func);
    let local = vlie_hir_queries::local_class_type_id(db, &bwsm.body, func, 0).expect("Local");
    assert!(param_requires_identity(db, file, local, 0, 0));
    assert!(!param_requires_identity(db, file, local, 0, 1));
}
