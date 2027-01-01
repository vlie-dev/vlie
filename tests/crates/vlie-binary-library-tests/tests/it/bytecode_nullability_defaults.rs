// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use cafebabe::attributes::{Annotation, AttributeData, AttributeInfo};
use smol_str::SmolStr;
use vlie_binary_declarations::{JavaTypeAnnotation, MemberNullability};
use vlie_class_file::nullability::*;

fn annotation(fqn: &str, when: Option<&str>) -> JavaTypeAnnotation {
    JavaTypeAnnotation {
        fqn: SmolStr::new(fqn),
        when: when.map(SmolStr::new),
    }
}

#[test]
fn a_reader_without_options_takes_the_agreed_nullability() {
    use MemberNullability::{NonNull, Nullable, Unknown};
    const NULLABLE: &str = "org.jetbrains.annotations.Nullable";
    const NOT_NULL: &str = "org.jetbrains.annotations.NotNull";
    const NONNULL: &str = "javax.annotation.Nonnull";
    for (annotations, expected) in [
        (vec![], Unknown),
        (vec![annotation(NOT_NULL, None)], NonNull),
        (
            vec![annotation(NOT_NULL, None), annotation(NULLABLE, None)],
            Unknown,
        ),
        (
            vec![
                annotation("androidx.annotation.RecentlyNonNull", None),
                annotation(NULLABLE, None),
            ],
            Nullable,
        ),
        (vec![annotation(NONNULL, Some("MAYBE"))], Nullable),
        (vec![annotation(NONNULL, Some("UNKNOWN"))], Unknown),
    ] {
        assert_eq!(
            default_nullability(&annotations),
            expected,
            "{annotations:?}"
        );
    }
}

#[test]
fn a_parameter_without_an_annotation_takes_the_default_of_its_class() {
    use MemberNullability::{NonNull, Nullable};
    let nullable = vec![annotation("javax.annotation.CheckForNull", None)];
    let scope = [SmolStr::new_static(
        "javax.annotation.ParametersAreNonnullByDefault",
    )];
    assert_eq!(
        default_parameter_nullability(&[Vec::new(), nullable], 2, &scope),
        [NonNull, Nullable]
    );
    assert_eq!(default_parameter_nullability(&[], 1, &scope), [NonNull]);
    assert_eq!(default_parameter_nullability(&[], 1, &[]), []);
}

#[test]
fn annotations_that_come_to_no_nullability_leave_the_default() {
    use MemberNullability::{NonNull, Unknown};
    let mutability = annotation("org.jetbrains.annotations.Unmodifiable", None);
    let nullable = annotation("org.jetbrains.annotations.Nullable", None);
    let not_null = annotation("org.jetbrains.annotations.NotNull", None);
    let unspecified = annotation("javax.annotation.Nonnull", Some("UNKNOWN"));
    let scope = [SmolStr::new_static(
        "javax.annotation.ParametersAreNonnullByDefault",
    )];
    assert_eq!(
        default_parameter_nullability(
            &[
                vec![mutability.clone()],
                vec![not_null, nullable],
                vec![unspecified],
            ],
            3,
            &scope
        ),
        [NonNull, NonNull, Unknown]
    );
    assert_eq!(
        default_parameter_nullability(&[vec![mutability]], 1, &[]),
        []
    );
}

#[test]
fn nullness_unspecified_keeps_its_provenance_under_a_parameter_default() {
    use cafebabe::attributes::ParameterAnnotation;
    use cafebabe::descriptors::{ClassName, FieldDescriptor, FieldType};
    use std::borrow::Cow;

    let annotation = Annotation {
        type_descriptor: FieldDescriptor {
            dimensions: 0,
            field_type: FieldType::Object(
                ClassName::try_from(Cow::Borrowed(
                    "org/jspecify/annotations/NullnessUnspecified",
                ))
                .unwrap(),
            ),
        },
        elements: Vec::new(),
    };
    let attrs = [AttributeInfo {
        name: Cow::Borrowed("RuntimeVisibleParameterAnnotations"),
        data: AttributeData::RuntimeVisibleParameterAnnotations(vec![ParameterAnnotation {
            annotations: vec![annotation],
        }]),
    }];
    let default = SmolStr::new("javax.annotation.ParametersAreNonnullByDefault");
    let annotations = parameter_annotations(&attrs, 1, |_| vec![Some(0)]);
    assert!(default_parameter_nullability(&annotations, 1, &[default]).is_empty());
    assert!(is_explicitly_unspecified(&annotations[0]));
    assert!(!is_explicitly_unspecified(&[]));
}

/// The defaults of one class are weighed together. Where the prevailing
/// one is JSpecify's, the class default states it, and no parameter does.
#[test]
fn a_parameter_default_yields_to_a_stricter_one_of_its_class() {
    const NULL_MARKED: &str = "org.jspecify.annotations.NullMarked";
    const NULL_UNMARKED: &str = "org.jspecify.annotations.NullUnmarked";
    const NULLABLE: &str = "javax.annotation.ParametersAreNullableByDefault";
    const NONNULL: &str = "javax.annotation.ParametersAreNonnullByDefault";
    for scope in [
        [NULL_MARKED, NULLABLE],
        [NULLABLE, NULL_MARKED],
        [NULL_UNMARKED, NONNULL],
        [NONNULL, NULLABLE],
    ] {
        assert_eq!(
            default_parameter_nullability(&[], 1, &scope.map(SmolStr::new_static)),
            [],
            "{scope:?}"
        );
    }
}
