// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_type_model::Nullability::{self, NotNull, Nullable};
use vlie_type_model::mapping::NullabilityAnnotationFamily::{self, *};
use vlie_type_model::mapping::{
    classify_nullability_annotation, is_nullability_annotation_name, nullability_annotation_family,
};

/// Every annotation the type representation specification lists.
const RECOGNIZED: [(&str, NullabilityAnnotationFamily, Nullability); 21] = [
    ("org.jetbrains.annotations.NotNull", OrgAnnotations, NotNull),
    (
        "org.jetbrains.annotations.Nullable",
        OrgAnnotations,
        Nullable,
    ),
    ("javax.annotation.Nonnull", Jsr305, NotNull),
    ("javax.annotation.Nullable", Jsr305, Nullable),
    ("javax.annotation.CheckForNull", Jsr305, Nullable),
    ("androidx.annotation.NonNull", AndroidX, NotNull),
    ("androidx.annotation.Nullable", AndroidX, Nullable),
    ("android.support.annotation.NonNull", AndroidX, NotNull),
    ("android.support.annotation.Nullable", AndroidX, Nullable),
    ("org.eclipse.jdt.annotation.NonNull", JdtAnnotation, NotNull),
    (
        "org.eclipse.jdt.annotation.Nullable",
        JdtAnnotation,
        Nullable,
    ),
    (
        "org.checkerframework.checker.nullness.qual.NonNull",
        Checker,
        NotNull,
    ),
    (
        "org.checkerframework.checker.nullness.qual.Nullable",
        Checker,
        Nullable,
    ),
    ("edu.umd.cs.findbugs.annotations.NonNull", SpotBugs, NotNull),
    (
        "edu.umd.cs.findbugs.annotations.Nullable",
        SpotBugs,
        Nullable,
    ),
    (
        "edu.umd.cs.findbugs.annotations.CheckForNull",
        SpotBugs,
        Nullable,
    ),
    ("lombok.NonNull", Lombok, NotNull),
    ("org.springframework.lang.NonNull", Spring, NotNull),
    ("org.springframework.lang.Nullable", Spring, Nullable),
    ("org.jspecify.annotations.NonNull", JSpecify, NotNull),
    ("org.jspecify.annotations.Nullable", JSpecify, Nullable),
];

#[test]
fn a_recognized_annotation_has_a_family_and_a_nullability() {
    for (fqn, family, nullability) in RECOGNIZED {
        assert_eq!(nullability_annotation_family(fqn), Some(family), "{fqn}");
        assert_eq!(
            classify_nullability_annotation(fqn),
            Some(nullability),
            "{fqn}"
        );
        let (_, simple) = fqn.rsplit_once('.').expect("a package");
        assert!(is_nullability_annotation_name(simple), "{simple}");
    }
}

#[test]
fn an_annotation_is_recognized_by_its_whole_name() {
    for fqn in [
        "com.example.Custom",
        "com.example.NonNull",
        "com.example.Nullable",
        "lombok.Nullable",
        "lombok.nonnull",
        "x.lombok.NonNull",
        "lombok.NonNull.Inner",
        "javax.annotation.NonNull",
        "NonNull",
        "",
    ] {
        assert_eq!(classify_nullability_annotation(fqn), None, "{fqn}");
        assert_eq!(nullability_annotation_family(fqn), None, "{fqn}");
    }
}

/// The prefilter reads a simple name before it is resolved.
#[test]
fn only_simple_names_pass_the_prefilter() {
    for name in ["NotNull", "NonNull", "Nonnull", "Nullable", "CheckForNull"] {
        assert!(is_nullability_annotation_name(name), "{name}");
    }
    for name in [
        "lombok.NonNull",
        "nonnull",
        "NULLABLE",
        "Null",
        "Override",
        "",
    ] {
        assert!(!is_nullability_annotation_name(name), "{name}");
    }
}
