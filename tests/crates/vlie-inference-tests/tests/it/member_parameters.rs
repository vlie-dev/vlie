// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_mocks::TestDb;
use vlie_type_model::{Nullability, Type, TypeKind};
use vlie_type_relations::member_parameters::{MemberRef, adapt_member_type};

#[test]
fn adapt_member_type_preserves_platform_nullability_on_method_type_params() {
    let mut tdb = TestDb::new();
    let (_, java_file) =
        tdb.add_java("package p;\npublic interface Readable {\n    <T> T get(int index);\n}\n");
    let (_, kt_file) = tdb.add_kotlin(
        "class Row : p.Readable {\n    override fun <U : Any?> get(index: Int): U? = null\n}\n",
    );
    tdb.seal_workspace();

    let db = tdb.db();
    let view = vlie_declaration_index::ClassViewKey::of_file(db, kt_file);
    let java_owner = vlie_declaration_index::resolve_type_id_in_view(db, view, "p", "Readable")
        .expect("p.Readable");
    let kt_owner =
        vlie_declaration_index::resolve_type_id_in_view(db, view, "", "Row").expect("Row");
    let from_method_owner = vlie_hir_queries::method_type_param_owner(db, java_file, java_owner, 0)
        .expect("from method");
    let to_method_owner =
        vlie_hir_queries::method_type_param_owner(db, kt_file, kt_owner, 0).expect("to method");

    for nullability in [
        Nullability::Unknown,
        Nullability::NotNull,
        Nullability::Nullable,
    ] {
        let ty = Type::new(
            db,
            TypeKind::TypeParam {
                owner: from_method_owner,
                index: 0,
            },
            nullability,
        );
        let adapted = adapt_member_type(
            db,
            MemberRef {
                file: java_file,
                owner: java_owner,
                index: 0,
            },
            MemberRef {
                file: kt_file,
                owner: kt_owner,
                index: 0,
            },
            ty,
        )
        .expect("adapted type");
        assert_eq!(
            adapted,
            Type::new(
                db,
                TypeKind::TypeParam {
                    owner: to_method_owner,
                    index: 0,
                },
                nullability,
            ),
            "{nullability:?}"
        );
    }
}

#[test]
fn adapt_member_type_allows_method_type_params_without_subtyping_between_owners() {
    let mut tdb = TestDb::new();
    let (_, java_file) =
        tdb.add_java("package p;\npublic interface Readable {\n    <T> T get(int index);\n}\n");
    let (_, kt_file) = tdb.add_kotlin(
        "class Row<X> : p.Readable {\n    override fun <U : Any?> get(index: Int): U? = null\n}\n",
    );
    tdb.seal_workspace();

    let db = tdb.db();
    let view = vlie_declaration_index::ClassViewKey::of_file(db, kt_file);
    let java_owner = vlie_declaration_index::resolve_type_id_in_view(db, view, "p", "Readable")
        .expect("p.Readable");
    let kt_owner =
        vlie_declaration_index::resolve_type_id_in_view(db, view, "", "Row").expect("Row");
    let java_method_owner = vlie_hir_queries::method_type_param_owner(db, java_file, java_owner, 0)
        .expect("java method");
    let kt_method_owner =
        vlie_hir_queries::method_type_param_owner(db, kt_file, kt_owner, 0).expect("kt method");

    // Adapting in the reverse direction (Row -> Readable, where Readable
    // is not a subtype of Row) still succeeds for a method type param `U`.
    let method_tp = Type::new(
        db,
        TypeKind::TypeParam {
            owner: kt_method_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let adapted = adapt_member_type(
        db,
        MemberRef {
            file: kt_file,
            owner: kt_owner,
            index: 0,
        },
        MemberRef {
            file: java_file,
            owner: java_owner,
            index: 0,
        },
        method_tp,
    );
    assert_eq!(
        adapted,
        Some(Type::new(
            db,
            TypeKind::TypeParam {
                owner: java_method_owner,
                index: 0,
            },
            Nullability::NotNull,
        ))
    );

    // Adapting `Row`'s own class type parameter `X` to `Readable` (not a
    // subtype of `Row`) still returns `None`.
    let class_tp = Type::new(
        db,
        TypeKind::TypeParam {
            owner: kt_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        adapt_member_type(
            db,
            MemberRef {
                file: kt_file,
                owner: kt_owner,
                index: 0,
            },
            MemberRef {
                file: java_file,
                owner: java_owner,
                index: 0,
            },
            class_tp,
        ),
        None
    );
}
