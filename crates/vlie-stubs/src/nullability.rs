// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Nullability annotation recognition.
//!
//! Recognizes nullability annotations from multiple schemes, as declaration
//! annotations and as type-use annotations on a member's own type:
//! - `org.jetbrains.annotations` (`NotNull`, `Nullable`)
//! - JSR-305 (`javax.annotation.Nullable`, `Nonnull`, `CheckForNull`)
//! - Jakarta (`jakarta.annotation.Nullable`)
//! - JSpecify (`org.jspecify.annotations.Nullable`, `NonNull`, `NullMarked`)
//! - Android (`android.annotation.NonNull`, `androidx.annotation.NonNull`)
//! - `org.eclipse.jdt.annotation` (`NonNull`)
//! - Checker Framework (`org.checkerframework.checker.nullness.qual.NonNull`)
//! - FindBugs (`edu.umd.cs.findbugs.annotations.Nullable`)
//! - Error Prone (`com.google.errorprone.annotations.Nullable`)

use cafebabe::attributes::{AttributeData, AttributeInfo, TypeAnnotationTarget};

use crate::class_stub::{MemberNullability, Nullability};

pub fn is_nullable_annotation(type_str: &str) -> bool {
    matches!(
        type_str,
        "Ljavax/annotation/Nullable;"
            | "Ljavax/annotation/CheckForNull;"
            | "Ljakarta/annotation/Nullable;"
            | "Landroid/annotation/Nullable;"
            | "Landroidx/annotation/Nullable;"
            | "Lorg/jetbrains/annotations/Nullable;"
            | "Lorg/jspecify/annotations/Nullable;"
            | "Lorg/jspecify/nullness/Nullable;"
            | "Ledu/umd/cs/findbugs/annotations/Nullable;"
            | "Ledu/umd/cs/findbugs/annotations/CheckForNull;"
            | "Lorg/eclipse/jdt/annotation/Nullable;"
            | "Lorg/checkerframework/checker/nullness/qual/Nullable;"
            | "Lcom/google/errorprone/annotations/Nullable;"
    )
}

pub fn is_nonnull_annotation(type_str: &str) -> bool {
    matches!(
        type_str,
        "Ljavax/annotation/Nonnull;"
            | "Ljakarta/annotation/Nonnull;"
            | "Landroid/annotation/NonNull;"
            | "Landroidx/annotation/NonNull;"
            | "Lorg/jetbrains/annotations/NotNull;"
            | "Lorg/jetbrains/annotations/NonNull;"
            | "Lorg/jspecify/annotations/NonNull;"
            | "Lorg/jspecify/nullness/NonNull;"
            | "Ledu/umd/cs/findbugs/annotations/NonNull;"
            | "Lorg/eclipse/jdt/annotation/NonNull;"
            | "Lorg/checkerframework/checker/nullness/qual/NonNull;"
            | "Lcom/google/errorprone/annotations/NonNull;"
            | "Llombok/NonNull;"
    )
}

#[expect(
    non_snake_case,
    reason = "named after the annotation `ParametersAreNonnullByDefault`"
)]
pub fn is_parameters_areNonnullByDefault(type_str: &str) -> bool {
    matches!(
        type_str,
        "Ljavax/annotation/ParametersAreNonnullByDefault;"
            | "Ljakarta/annotation/ParametersAreNonnullByDefault;"
            | "Lorg/jetbrains/annotations/ParametersAreNonnullByDefault;"
    )
}

/// Whether `type_str` marks its scope's unannotated types non-null, as
/// JSpecify's `@NullMarked` does.
pub fn is_null_marked_annotation(type_str: &str) -> bool {
    matches!(
        type_str,
        "Lorg/jspecify/annotations/NullMarked;" | "Lorg/jspecify/nullness/NullMarked;"
    )
}

/// The nullability one annotation descriptor states, if any.
fn annotation_nullability(descriptor: &str) -> MemberNullability {
    if is_nullable_annotation(descriptor) {
        MemberNullability::Nullable
    } else if is_nonnull_annotation(descriptor) {
        MemberNullability::NonNull
    } else {
        MemberNullability::Unknown
    }
}

/// Combine two statements about one type: a nullable one wins, as Kotlin
/// reads conflicting annotations.
fn combine(a: MemberNullability, b: MemberNullability) -> MemberNullability {
    match (a, b) {
        (MemberNullability::Nullable, _) | (_, MemberNullability::Nullable) => {
            MemberNullability::Nullable
        }
        (MemberNullability::Unknown, other) | (other, MemberNullability::Unknown) => other,
        (a, _) => a,
    }
}

/// The nullability a field's or method's own annotations give its type:
/// declaration annotations, and type-use annotations on the field type or
/// return type with an empty type path.
pub(crate) fn declared_nullability(attributes: &[AttributeInfo<'_>]) -> MemberNullability {
    let mut out = MemberNullability::Unknown;
    for attr in attributes {
        match &attr.data {
            AttributeData::RuntimeVisibleAnnotations(annotations)
            | AttributeData::RuntimeInvisibleAnnotations(annotations) => {
                for a in annotations {
                    out = combine(out, annotation_nullability(&a.type_descriptor.to_string()));
                }
            }
            AttributeData::RuntimeVisibleTypeAnnotations(annotations)
            | AttributeData::RuntimeInvisibleTypeAnnotations(annotations) => {
                for a in annotations {
                    if matches!(a.target_type, TypeAnnotationTarget::Empty)
                        && a.target_path.is_empty()
                    {
                        let d = a.annotation.type_descriptor.to_string();
                        out = combine(out, annotation_nullability(&d));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Per parameter of a method with `arity` parameters, the nullability its
/// annotations give it: declaration annotations placed by `slots`, the
/// parameter annotation entry each member parameter's annotations are in,
/// and type-use annotations on the parameter's own type. Empty when no
/// parameter is annotated and `params_nonnull` doesn't default them.
pub(crate) fn parameter_nullability(
    attributes: &[AttributeInfo<'_>],
    arity: usize,
    slots: impl Fn(usize) -> Vec<Option<usize>>,
    params_nonnull: bool,
) -> Vec<MemberNullability> {
    let mut out = vec![MemberNullability::Unknown; arity];
    for attr in attributes {
        match &attr.data {
            AttributeData::RuntimeVisibleParameterAnnotations(params)
            | AttributeData::RuntimeInvisibleParameterAnnotations(params) => {
                for (entry, target) in params.iter().zip(slots(params.len())) {
                    let Some(slot) = target.and_then(|t| out.get_mut(t)) else {
                        continue;
                    };
                    for a in &entry.annotations {
                        *slot = combine(
                            *slot,
                            annotation_nullability(&a.type_descriptor.to_string()),
                        );
                    }
                }
            }
            AttributeData::RuntimeVisibleTypeAnnotations(annotations)
            | AttributeData::RuntimeInvisibleTypeAnnotations(annotations) => {
                for a in annotations {
                    if let TypeAnnotationTarget::FormalParameter { index } = a.target_type
                        && a.target_path.is_empty()
                        && let Some(slot) = out.get_mut(usize::from(index))
                    {
                        let d = a.annotation.type_descriptor.to_string();
                        *slot = combine(*slot, annotation_nullability(&d));
                    }
                }
            }
            _ => {}
        }
    }
    if params_nonnull {
        for slot in &mut out {
            if *slot == MemberNullability::Unknown {
                *slot = MemberNullability::NonNull;
            }
        }
    }
    if out.iter().all(|n| *n == MemberNullability::Unknown) {
        return Vec::new();
    }
    out
}

/// What a class's own annotations default its members' types to: its
/// `nullability_default` (`NonNull` under `@NullMarked`), and whether
/// `@ParametersAreNonnullByDefault` makes unannotated parameters non-null.
pub(crate) fn class_defaults(attributes: &[AttributeInfo<'_>]) -> (Nullability, bool) {
    let mut default = Nullability::Unknown;
    let mut params_nonnull = false;
    for attr in attributes {
        if let AttributeData::RuntimeVisibleAnnotations(annotations)
        | AttributeData::RuntimeInvisibleAnnotations(annotations) = &attr.data
        {
            for a in annotations {
                let d = a.type_descriptor.to_string();
                if is_null_marked_annotation(&d) {
                    default = Nullability::NonNull;
                }
                if is_parameters_areNonnullByDefault(&d) {
                    params_nonnull = true;
                }
            }
        }
    }
    (default, params_nonnull)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nullable_annotation_is_recognized() {
        for d in [
            "Ljavax/annotation/Nullable;",
            "Ljavax/annotation/CheckForNull;",
            "Ljakarta/annotation/Nullable;",
            "Landroid/annotation/Nullable;",
            "Landroidx/annotation/Nullable;",
            "Lorg/jetbrains/annotations/Nullable;",
            "Lorg/jspecify/annotations/Nullable;",
            "Ledu/umd/cs/findbugs/annotations/Nullable;",
            "Lorg/eclipse/jdt/annotation/Nullable;",
            "Lorg/checkerframework/checker/nullness/qual/Nullable;",
            "Lcom/google/errorprone/annotations/Nullable;",
        ] {
            assert!(is_nullable_annotation(d), "{d}");
        }
        assert!(!is_nullable_annotation("Ljavax/annotation/Nonnull;"));
        assert!(!is_nullable_annotation("Ljava/lang/Object;"));
    }

    #[test]
    fn nonnull_annotation_is_recognized() {
        for d in [
            "Ljavax/annotation/Nonnull;",
            "Ljakarta/annotation/Nonnull;",
            "Landroid/annotation/NonNull;",
            "Landroidx/annotation/NonNull;",
            "Lorg/jetbrains/annotations/NotNull;",
            "Lorg/jspecify/annotations/NonNull;",
            "Ledu/umd/cs/findbugs/annotations/NonNull;",
            "Lorg/eclipse/jdt/annotation/NonNull;",
            "Lorg/checkerframework/checker/nullness/qual/NonNull;",
            "Lcom/google/errorprone/annotations/NonNull;",
        ] {
            assert!(is_nonnull_annotation(d), "{d}");
        }
        assert!(!is_nonnull_annotation("Ljavax/annotation/Nullable;"));
    }

    #[test]
    #[expect(
        non_snake_case,
        reason = "named after the annotation `ParametersAreNonnullByDefault`"
    )]
    fn parameters_areNonnullByDefault_is_recognized() {
        assert!(!is_parameters_areNonnullByDefault(
            "Ledu/umd/cs/findbugs/annotations/DefaultAnnotationForParameters;"
        ));
        assert!(is_parameters_areNonnullByDefault(
            "Ljavax/annotation/ParametersAreNonnullByDefault;"
        ));
        assert!(!is_parameters_areNonnullByDefault(
            "Ljavax/annotation/Nullable;"
        ));
    }

    #[test]
    fn a_nullable_statement_wins() {
        assert_eq!(
            combine(MemberNullability::NonNull, MemberNullability::Nullable),
            MemberNullability::Nullable
        );
        assert_eq!(
            combine(MemberNullability::Unknown, MemberNullability::NonNull),
            MemberNullability::NonNull
        );
    }

    #[test]
    fn null_marked_is_recognized() {
        assert!(is_null_marked_annotation(
            "Lorg/jspecify/annotations/NullMarked;"
        ));
        assert!(!is_null_marked_annotation(
            "Lorg/jspecify/annotations/Nullable;"
        ));
    }
}
