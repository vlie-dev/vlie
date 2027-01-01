// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;
use vlie_type_model::Nullability;
use vlie_type_model::mapping::{
    NullabilityAnnotationFamily::Lombok, classify_nullability_annotation,
    nullability_annotation_family,
};

#[test]
fn org_annotations_notnull_maps_to_not_null() {
    assert_eq!(
        classify_nullability_annotation("org.jetbrains.annotations.NotNull"),
        Some(Nullability::NotNull)
    );
}

#[test]
fn jspecify_nullable_maps_to_nullable() {
    assert_eq!(
        classify_nullability_annotation("org.jspecify.annotations.Nullable"),
        Some(Nullability::Nullable)
    );
}

#[test]
fn lombok_has_only_not_null() {
    assert_eq!(
        classify_nullability_annotation("lombok.NonNull"),
        Some(Nullability::NotNull)
    );
    assert_eq!(
        nullability_annotation_family("lombok.NonNull"),
        Some(Lombok)
    );
}

#[test]
fn unrecognized_annotation_returns_none() {
    assert_eq!(classify_nullability_annotation("com.example.Custom"), None);
    assert_eq!(nullability_annotation_family("com.example.Custom"), None);
}
