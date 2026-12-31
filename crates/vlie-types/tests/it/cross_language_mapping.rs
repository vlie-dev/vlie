// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gold tests for Java -> Vlie `Type` cross-language mapping rules.

use expect_test::expect;
use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
use vlie_types::mapping::{classify_nullability_annotation, java_primitive_keyword};
use vlie_types::{Nullability, PrimitiveType, Type, TypeKind};

#[test]
fn java_int_maps_to_primitive_not_null() {
    let db = TestDb::default();
    let ty = match java_primitive_keyword("int") {
        Some(p) => Type::new_primitive(db.db(), p),
        None => unreachable!(),
    };
    expect![[r#"Primitive(Int)"#]].assert_eq(&format!("{:?}", ty.kind(db.db())));
    assert_eq!(ty.nullability(db.db()), Nullability::NotNull);
}

#[test]
fn java_void_is_not_a_primitive() {
    assert_eq!(java_primitive_keyword("void"), None);
}

#[test]
fn org_annotations_nonnull_annotation_maps_to_not_null() {
    expect![[r#"Some(NotNull)"#]].assert_eq(&format!(
        "{:?}",
        classify_nullability_annotation("org.jetbrains.annotations.NotNull")
    ));
}

#[test]
fn jsr305_nullable_annotation_maps_to_nullable() {
    expect![[r#"Some(Nullable)"#]].assert_eq(&format!(
        "{:?}",
        classify_nullability_annotation("javax.annotation.Nullable")
    ));
}

#[test]
fn unannotated_java_reference_type_keeps_unknown_nullability() {
    let db = TestDb::default();
    let base = TypeId::new(db.db(), DeclOrigin::Error, FqName::empty());
    let ty = Type::new(
        db.db(),
        TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Unknown,
    );
    assert_eq!(ty.nullability(db.db()), Nullability::Unknown);
}

#[test]
fn primitive_array_maps_to_kotlin_specialized_array_name() {
    expect![[r#"kotlin.IntArray"#]].assert_eq(PrimitiveType::Int.kotlin_array_class_name());
}
