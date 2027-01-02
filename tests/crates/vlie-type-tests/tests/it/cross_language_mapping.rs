// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gold tests for Java -> Vlie `Type` cross-language mapping rules.

use expect_test::expect;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::mapping::classify_nullability_annotation;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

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
