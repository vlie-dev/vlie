// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Nullability and mutability annotation recognition for JVM bytecode stubs.
//!
//! Recognizes nullability and mutability annotations from multiple schemes, as
//! declaration annotations and as type-use annotations on a member's own type,
//! preserving the annotation FQN so Kotlin compilations can apply per-family
//! `strict`/`warn`/`ignore` report modes:
//! - `org.jetbrains.annotations` (`NotNull`, `Nullable`, `Unmodifiable`, `UnmodifiableView`)
//! - JSR-305 (`javax.annotation.Nullable`, `Nonnull`, `CheckForNull`,
//!   `ParametersAreNonnullByDefault`, `ParametersAreNullableByDefault`)
//! - Jakarta (`jakarta.annotation.Nullable`, `Nonnull`, `ParametersAreNonnullByDefault`)
//! - JSpecify (`org.jspecify.annotations.Nullable`, `NonNull`, `NullMarked`)
//! - Android (`android.annotation.NonNull`/`RecentlyNonNull`, `androidx.annotation.*`)
//! - `org.eclipse.jdt.annotation` (`NonNull`, `Nullable`)
//! - Checker Framework (`org.checkerframework.checker.nullness.qual.*`, `compatqual.*`)
//! - FindBugs/SpotBugs (`edu.umd.cs.findbugs.annotations.*`)
//! - RxJava 3 (`io.reactivex.rxjava3.annotations.*`)
//! - Spring (`org.springframework.lang.*`)
//! - Error Prone (`com.google.errorprone.annotations.*`)
//! - Lombok (`lombok.NonNull`)

use cafebabe::attributes::{
    Annotation, AnnotationElementValue, AttributeData, AttributeInfo, TypeAnnotationTarget,
};
use smol_str::SmolStr;

use crate::class_stub::{JavaNullabilityAnnotation, MemberNullability, Nullability};

fn is_nullable_annotation(type_str: &str) -> bool {
    matches!(
        type_str,
        "Ljavax/annotation/Nullable;"
            | "Ljavax/annotation/CheckForNull;"
            | "Ljakarta/annotation/Nullable;"
            | "Landroid/annotation/Nullable;"
            | "Landroid/annotation/RecentlyNullable;"
            | "Landroidx/annotation/Nullable;"
            | "Landroidx/annotation/RecentlyNullable;"
            | "Landroid/support/annotation/Nullable;"
            | "Lorg/jetbrains/annotations/Nullable;"
            | "Lorg/jspecify/annotations/Nullable;"
            | "Lorg/jspecify/nullness/Nullable;"
            | "Ledu/umd/cs/findbugs/annotations/Nullable;"
            | "Ledu/umd/cs/findbugs/annotations/CheckForNull;"
            | "Lorg/eclipse/jdt/annotation/Nullable;"
            | "Lorg/checkerframework/checker/nullness/qual/Nullable;"
            | "Lorg/checkerframework/checker/nullness/compatqual/NullableDecl;"
            | "Lcom/google/errorprone/annotations/Nullable;"
            | "Lio/reactivex/rxjava3/annotations/Nullable;"
            | "Lorg/springframework/lang/Nullable;"
    )
}

fn is_nonnull_annotation(type_str: &str) -> bool {
    matches!(
        type_str,
        "Ljavax/annotation/Nonnull;"
            | "Ljakarta/annotation/Nonnull;"
            | "Landroid/annotation/NonNull;"
            | "Landroid/annotation/RecentlyNonNull;"
            | "Landroidx/annotation/NonNull;"
            | "Landroidx/annotation/RecentlyNonNull;"
            | "Landroid/support/annotation/NonNull;"
            | "Lorg/jetbrains/annotations/NotNull;"
            | "Lorg/jetbrains/annotations/NonNull;"
            | "Lorg/jspecify/annotations/NonNull;"
            | "Lorg/jspecify/nullness/NonNull;"
            | "Ledu/umd/cs/findbugs/annotations/NonNull;"
            | "Lorg/eclipse/jdt/annotation/NonNull;"
            | "Lorg/checkerframework/checker/nullness/qual/NonNull;"
            | "Lorg/checkerframework/checker/nullness/compatqual/NonNullDecl;"
            | "Lcom/google/errorprone/annotations/NonNull;"
            | "Lio/reactivex/rxjava3/annotations/NonNull;"
            | "Lorg/springframework/lang/NonNull;"
            | "Llombok/NonNull;"
    )
}

fn is_parameters_are_nonnull_by_default(type_str: &str) -> bool {
    matches!(
        type_str,
        "Ljavax/annotation/ParametersAreNonnullByDefault;"
            | "Ljakarta/annotation/ParametersAreNonnullByDefault;"
            | "Lorg/jetbrains/annotations/ParametersAreNonnullByDefault;"
    )
}

/// Whether `type_str` marks its scope's unannotated types non-null, as
/// JSpecify's `@NullMarked` does.
fn is_null_marked_annotation(type_str: &str) -> bool {
    matches!(
        type_str,
        "Lorg/jspecify/annotations/NullMarked;" | "Lorg/jspecify/nullness/NullMarked;"
    )
}

/// Whether `type_str` opts its scope out of an enclosing `@NullMarked`
/// default, as JSpecify's `@NullUnmarked` does.
fn is_null_unmarked_annotation(type_str: &str) -> bool {
    matches!(
        type_str,
        "Lorg/jspecify/annotations/NullUnmarked;" | "Lorg/jspecify/nullness/NullUnmarked;"
    )
}

/// Whether dotted FQN `fqn` names JSpecify's `@NullUnmarked`.
pub fn is_null_unmarked_fqn(fqn: &str) -> bool {
    matches!(
        fqn,
        "org.jspecify.annotations.NullUnmarked" | "org.jspecify.nullness.NullUnmarked"
    )
}

fn is_mutability_annotation(type_str: &str) -> bool {
    matches!(
        type_str,
        "Lorg/jetbrains/annotations/Unmodifiable;" | "Lorg/jetbrains/annotations/UnmodifiableView;"
    )
}

fn descriptor_to_fqn(descriptor: &str) -> SmolStr {
    let trimmed = descriptor
        .strip_prefix('L')
        .and_then(|s| s.strip_suffix(';'))
        .unwrap_or(descriptor);
    SmolStr::new(trimmed.replace('/', "."))
}

/// The nullability one bytecode annotation states, accounting for JSR-305
/// `@Nonnull(when = When.MAYBE | When.NEVER | When.UNKNOWN)`.
fn annotation_nullability(annotation: &Annotation<'_>, descriptor: &str) -> MemberNullability {
    if descriptor == "Ljavax/annotation/Nonnull;" {
        for elem in &annotation.elements {
            if elem.name == "when"
                && let AnnotationElementValue::EnumConstant { const_name, .. } = &elem.value
            {
                return match const_name.as_ref() {
                    "MAYBE" | "NEVER" => MemberNullability::Nullable,
                    "UNKNOWN" => MemberNullability::Unknown,
                    _ => MemberNullability::NonNull,
                };
            }
        }
        return MemberNullability::NonNull;
    }
    if is_nullable_annotation(descriptor) {
        MemberNullability::Nullable
    } else if is_nonnull_annotation(descriptor) {
        MemberNullability::NonNull
    } else {
        MemberNullability::Unknown
    }
}

fn merge_annotation(slot: &mut Option<JavaNullabilityAnnotation>, annotation: &Annotation<'_>) {
    let descriptor = annotation.type_descriptor.to_string();
    let nullability = annotation_nullability(annotation, &descriptor);
    let has_mutability = is_mutability_annotation(&descriptor);
    let has_nullability = nullability != MemberNullability::Unknown
        || matches!(
            descriptor.as_str(),
            "Ljavax/annotation/Nonnull;"
                | "Lorg/jspecify/annotations/NullnessUnspecified;"
                | "Lorg/jspecify/nullness/NullnessUnspecified;"
        );
    if !has_nullability && !has_mutability {
        return;
    }
    let fqn = descriptor_to_fqn(&descriptor);
    let mutability = has_mutability.then(|| fqn.clone());
    let is_jsr305_qualifier = vlie_common::is_known_jsr305_qualifier_fqn(&fqn);
    match slot {
        None => {
            *slot = Some(JavaNullabilityAnnotation {
                nullability,
                fqn: if has_nullability {
                    fqn
                } else {
                    SmolStr::default()
                },
                is_jsr305_qualifier,
                mutability_fqn: mutability,
            });
        }
        Some(existing) => {
            if let Some(m) = mutability {
                existing.mutability_fqn = Some(m);
            }
            if nullability == MemberNullability::Nullable
                || (existing.nullability == MemberNullability::Unknown
                    && has_nullability
                    && (nullability != MemberNullability::Unknown || existing.fqn.is_empty()))
            {
                existing.nullability = nullability;
                existing.fqn = fqn;
                existing.is_jsr305_qualifier = is_jsr305_qualifier;
            }
        }
    }
}

/// The nullability and annotation provenance a field's or method's own
/// annotations give its type: declaration annotations, and type-use
/// annotations on the field type or return type with an empty type path.
pub(crate) fn declared_nullability_info(
    attributes: &[AttributeInfo<'_>],
) -> (MemberNullability, Option<JavaNullabilityAnnotation>) {
    let mut info: Option<JavaNullabilityAnnotation> = None;
    for attr in attributes {
        match &attr.data {
            AttributeData::RuntimeVisibleAnnotations(annotations)
            | AttributeData::RuntimeInvisibleAnnotations(annotations) => {
                for a in annotations {
                    merge_annotation(&mut info, a);
                }
            }
            AttributeData::RuntimeVisibleTypeAnnotations(annotations)
            | AttributeData::RuntimeInvisibleTypeAnnotations(annotations) => {
                for a in annotations {
                    if matches!(a.target_type, TypeAnnotationTarget::Empty)
                        && a.target_path.is_empty()
                    {
                        merge_annotation(&mut info, &a.annotation);
                    }
                }
            }
            _ => {}
        }
    }
    let nullability = info
        .as_ref()
        .map_or(MemberNullability::Unknown, |i| i.nullability);
    (nullability, info)
}

/// Per parameter of a method with `arity` parameters, the nullability and
/// annotation provenance its annotations give it.
pub(crate) fn parameter_nullability_info(
    attributes: &[AttributeInfo<'_>],
    arity: usize,
    slots: impl Fn(usize) -> Vec<Option<usize>>,
    params_default: Option<&SmolStr>,
) -> (
    Vec<MemberNullability>,
    Vec<Option<JavaNullabilityAnnotation>>,
) {
    let mut infos: Vec<Option<JavaNullabilityAnnotation>> = vec![None; arity];
    for attr in attributes {
        match &attr.data {
            AttributeData::RuntimeVisibleParameterAnnotations(params)
            | AttributeData::RuntimeInvisibleParameterAnnotations(params) => {
                for (entry, target) in params.iter().zip(slots(params.len())) {
                    let Some(slot) = target.and_then(|t| infos.get_mut(t)) else {
                        continue;
                    };
                    for a in &entry.annotations {
                        merge_annotation(slot, a);
                    }
                }
            }
            AttributeData::RuntimeVisibleTypeAnnotations(annotations)
            | AttributeData::RuntimeInvisibleTypeAnnotations(annotations) => {
                for a in annotations {
                    if let TypeAnnotationTarget::FormalParameter { index } = a.target_type
                        && a.target_path.is_empty()
                        && let Some(slot) = infos.get_mut(usize::from(index))
                    {
                        merge_annotation(slot, &a.annotation);
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(default_fqn) = params_default {
        let is_jsr305_qualifier = vlie_common::is_known_jsr305_qualifier_fqn(default_fqn);
        let default_null = if default_fqn == "javax.annotation.ParametersAreNullableByDefault" {
            MemberNullability::Nullable
        } else {
            MemberNullability::NonNull
        };
        for slot in &mut infos {
            match slot {
                None => {
                    *slot = Some(JavaNullabilityAnnotation {
                        nullability: default_null,
                        fqn: default_fqn.clone(),
                        is_jsr305_qualifier,
                        mutability_fqn: None,
                    });
                }
                Some(existing) if existing.fqn.is_empty() => {
                    existing.nullability = default_null;
                    existing.fqn = default_fqn.clone();
                    existing.is_jsr305_qualifier = is_jsr305_qualifier;
                }
                _ => {}
            }
        }
    }
    if infos.iter().all(Option::is_none) {
        return (Vec::new(), Vec::new());
    }
    let flat: Vec<MemberNullability> = infos
        .iter()
        .map(|i| {
            i.as_ref()
                .map_or(MemberNullability::Unknown, |a| a.nullability)
        })
        .collect();
    let flat = if flat.iter().all(|n| *n == MemberNullability::Unknown) {
        Vec::new()
    } else {
        flat
    };
    (flat, infos)
}

/// Class-level nullability defaults extracted from a class file's attributes.
pub(crate) struct ClassNullabilityDefaults {
    /// Class-wide default nullability (`NonNull` under `@NullMarked`).
    pub nullability_default: Nullability,
    /// FQN of the annotation that set `nullability_default`, if any.
    pub nullability_default_annotation: Option<SmolStr>,
    /// FQN of a parameter-default annotation (`@ParametersAreNonnullByDefault`),
    /// if present.
    pub params_default_annotation: Option<SmolStr>,
}

/// What a class's own annotations default its members' types to: its
/// `nullability_default` (`NonNull` under `@NullMarked`), and any
/// `@ParametersAreNonnullByDefault` annotation making unannotated parameters
/// non-null, with the originating annotation FQNs preserved.
pub(crate) fn class_defaults(attributes: &[AttributeInfo<'_>]) -> ClassNullabilityDefaults {
    let mut out = ClassNullabilityDefaults {
        nullability_default: Nullability::Unknown,
        nullability_default_annotation: None,
        params_default_annotation: None,
    };
    for attr in attributes {
        if let AttributeData::RuntimeVisibleAnnotations(annotations)
        | AttributeData::RuntimeInvisibleAnnotations(annotations) = &attr.data
        {
            for a in annotations {
                let d = a.type_descriptor.to_string();
                if is_null_unmarked_annotation(&d) {
                    out.nullability_default = Nullability::Unknown;
                    out.nullability_default_annotation = Some(descriptor_to_fqn(&d));
                } else if is_null_marked_annotation(&d)
                    && out
                        .nullability_default_annotation
                        .as_deref()
                        .is_none_or(|f| !is_null_unmarked_fqn(f))
                {
                    out.nullability_default = Nullability::NonNull;
                    out.nullability_default_annotation = Some(descriptor_to_fqn(&d));
                }
                if is_parameters_are_nonnull_by_default(&d)
                    || d == "Ljavax/annotation/ParametersAreNullableByDefault;"
                {
                    out.params_default_annotation = Some(descriptor_to_fqn(&d));
                }
            }
        }
    }
    out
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
            "Landroid/annotation/RecentlyNullable;",
            "Landroidx/annotation/Nullable;",
            "Landroidx/annotation/RecentlyNullable;",
            "Lorg/jetbrains/annotations/Nullable;",
            "Lorg/jspecify/annotations/Nullable;",
            "Ledu/umd/cs/findbugs/annotations/Nullable;",
            "Lorg/eclipse/jdt/annotation/Nullable;",
            "Lorg/checkerframework/checker/nullness/qual/Nullable;",
            "Lcom/google/errorprone/annotations/Nullable;",
            "Lio/reactivex/rxjava3/annotations/Nullable;",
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
            "Landroid/annotation/RecentlyNonNull;",
            "Landroidx/annotation/NonNull;",
            "Landroidx/annotation/RecentlyNonNull;",
            "Lorg/jetbrains/annotations/NotNull;",
            "Lorg/jspecify/annotations/NonNull;",
            "Ledu/umd/cs/findbugs/annotations/NonNull;",
            "Lorg/eclipse/jdt/annotation/NonNull;",
            "Lorg/checkerframework/checker/nullness/qual/NonNull;",
            "Lcom/google/errorprone/annotations/NonNull;",
            "Lio/reactivex/rxjava3/annotations/NonNull;",
        ] {
            assert!(is_nonnull_annotation(d), "{d}");
        }
        assert!(!is_nonnull_annotation("Ljavax/annotation/Nullable;"));
    }

    #[test]
    fn parameters_are_nonnull_by_default_is_recognized() {
        assert!(!is_parameters_are_nonnull_by_default(
            "Ledu/umd/cs/findbugs/annotations/DefaultAnnotationForParameters;"
        ));
        assert!(is_parameters_are_nonnull_by_default(
            "Ljavax/annotation/ParametersAreNonnullByDefault;"
        ));
        assert!(!is_parameters_are_nonnull_by_default(
            "Ljavax/annotation/Nullable;"
        ));
    }

    #[test]
    fn a_nullable_statement_wins() {
        use cafebabe::descriptors::{ClassName, FieldDescriptor, FieldType};
        use std::borrow::Cow;

        let annotation = |name| Annotation {
            type_descriptor: FieldDescriptor {
                dimensions: 0,
                field_type: FieldType::Object(ClassName::try_from(Cow::Borrowed(name)).unwrap()),
            },
            elements: Vec::new(),
        };
        let nullable = annotation("org/jetbrains/annotations/Nullable");
        let nonnull = annotation("org/jetbrains/annotations/NotNull");
        for (first, second) in [(&nullable, &nonnull), (&nonnull, &nullable)] {
            let mut slot = None;
            merge_annotation(&mut slot, first);
            merge_annotation(&mut slot, second);
            let info = slot.unwrap();
            assert_eq!(info.nullability, MemberNullability::Nullable);
            assert_eq!(info.fqn, "org.jetbrains.annotations.Nullable");
        }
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
        let (flat, info) = parameter_nullability_info(&attrs, 1, |_| vec![Some(0)], Some(&default));
        assert!(flat.is_empty());
        assert!(info[0].as_ref().unwrap().explicitly_unspecified());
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
