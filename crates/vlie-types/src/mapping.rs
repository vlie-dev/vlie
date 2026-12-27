// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cross-language type mapping rules (Java → Vlie `Type`).
//!
//! See the Cross-Language Type Mapping table in the type representation
//! specification (`project/specs/SPC-0500-type-representation.md`).
//!
//! Rules that only need a [`PrimitiveType`]/[`Nullability`]/annotation FQN
//! are implemented here as plain functions. Rules that build a full `Type`
//! for a nominal class (`int[]` → `Applied(IntArray, [])`, raw `List` →
//! `Applied(List, [Star])`) need a resolved `TypeId`, which requires the
//! `DeclProvider`/name-resolution layer above this crate — those rules stay
//! documented in that specification and are implemented where that resolution
//! happens, not here.

use crate::nullability::Nullability;
use crate::primitive::PrimitiveType;

/// A family of third-party nullability annotations recognized at the
/// declaration boundary. Each family contributes a `NonNull`/`Nullable` (or,
/// for Lombok, only `NonNull`) pair under its own package.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum NullabilityAnnotationFamily {
    /// `org.jetbrains.annotations`.
    OrgAnnotations,
    Jsr305,
    AndroidX,
    /// `org.eclipse.jdt.annotation`.
    JdtAnnotation,
    Checker,
    SpotBugs,
    Lombok,
    Spring,
    JSpecify,
}

/// One recognized annotation: its fully-qualified class name, the family it
/// belongs to, and the [`Nullability`] it asserts.
struct AnnotationRule {
    fqn: &'static str,
    family: NullabilityAnnotationFamily,
    nullability: Nullability,
}

use NullabilityAnnotationFamily::*;

const ANNOTATION_RULES: &[AnnotationRule] = &[
    AnnotationRule {
        fqn: "org.jetbrains.annotations.NotNull",
        family: OrgAnnotations,
        nullability: Nullability::NotNull,
    },
    AnnotationRule {
        fqn: "org.jetbrains.annotations.Nullable",
        family: OrgAnnotations,
        nullability: Nullability::Nullable,
    },
    AnnotationRule {
        fqn: "javax.annotation.Nonnull",
        family: Jsr305,
        nullability: Nullability::NotNull,
    },
    AnnotationRule {
        fqn: "javax.annotation.Nullable",
        family: Jsr305,
        nullability: Nullability::Nullable,
    },
    AnnotationRule {
        fqn: "javax.annotation.CheckForNull",
        family: Jsr305,
        nullability: Nullability::Nullable,
    },
    AnnotationRule {
        fqn: "androidx.annotation.NonNull",
        family: AndroidX,
        nullability: Nullability::NotNull,
    },
    AnnotationRule {
        fqn: "androidx.annotation.Nullable",
        family: AndroidX,
        nullability: Nullability::Nullable,
    },
    AnnotationRule {
        fqn: "android.support.annotation.NonNull",
        family: AndroidX,
        nullability: Nullability::NotNull,
    },
    AnnotationRule {
        fqn: "android.support.annotation.Nullable",
        family: AndroidX,
        nullability: Nullability::Nullable,
    },
    AnnotationRule {
        fqn: "org.eclipse.jdt.annotation.NonNull",
        family: JdtAnnotation,
        nullability: Nullability::NotNull,
    },
    AnnotationRule {
        fqn: "org.eclipse.jdt.annotation.Nullable",
        family: JdtAnnotation,
        nullability: Nullability::Nullable,
    },
    AnnotationRule {
        fqn: "org.checkerframework.checker.nullness.qual.NonNull",
        family: Checker,
        nullability: Nullability::NotNull,
    },
    AnnotationRule {
        fqn: "org.checkerframework.checker.nullness.qual.Nullable",
        family: Checker,
        nullability: Nullability::Nullable,
    },
    AnnotationRule {
        fqn: "edu.umd.cs.findbugs.annotations.NonNull",
        family: SpotBugs,
        nullability: Nullability::NotNull,
    },
    AnnotationRule {
        fqn: "edu.umd.cs.findbugs.annotations.Nullable",
        family: SpotBugs,
        nullability: Nullability::Nullable,
    },
    AnnotationRule {
        fqn: "edu.umd.cs.findbugs.annotations.CheckForNull",
        family: SpotBugs,
        nullability: Nullability::Nullable,
    },
    AnnotationRule {
        fqn: "lombok.NonNull",
        family: Lombok,
        nullability: Nullability::NotNull,
    },
    AnnotationRule {
        fqn: "org.springframework.lang.NonNull",
        family: Spring,
        nullability: Nullability::NotNull,
    },
    AnnotationRule {
        fqn: "org.springframework.lang.Nullable",
        family: Spring,
        nullability: Nullability::Nullable,
    },
    AnnotationRule {
        fqn: "org.jspecify.annotations.NonNull",
        family: JSpecify,
        nullability: Nullability::NotNull,
    },
    AnnotationRule {
        fqn: "org.jspecify.annotations.Nullable",
        family: JSpecify,
        nullability: Nullability::Nullable,
    },
];

/// Whether any recognized annotation has this simple name. This is only a
/// lookup prefilter; the name must still be resolved before classification.
pub fn is_nullability_annotation_name(name: &str) -> bool {
    ANNOTATION_RULES.iter().any(|rule| {
        rule.fqn
            .rsplit_once('.')
            .is_some_and(|(_, simple)| simple == name)
    })
}

/// Classifies a fully-qualified annotation class name as asserting
/// `NotNull`/`Nullable`, if it belongs to a recognized family. Returns
/// `None` for unrecognized annotations — callers should leave the
/// declaration's nullability as `Unknown` in that case.
pub fn classify_nullability_annotation(fqn: &str) -> Option<Nullability> {
    ANNOTATION_RULES
        .iter()
        .find(|rule| rule.fqn == fqn)
        .map(|rule| rule.nullability)
}

/// Which family a recognized annotation belongs to, if any.
pub fn nullability_annotation_family(fqn: &str) -> Option<NullabilityAnnotationFamily> {
    ANNOTATION_RULES
        .iter()
        .find(|rule| rule.fqn == fqn)
        .map(|rule| rule.family)
}

/// Maps a Java primitive type keyword (`"int"`, `"boolean"`, …) to a
/// [`PrimitiveType`]. Returns `None` for `"void"`, which maps to
/// `TypeKind::Unit` rather than a primitive — see [`crate::TypeKind`].
pub fn java_primitive_keyword(keyword: &str) -> Option<PrimitiveType> {
    Some(match keyword {
        "boolean" => PrimitiveType::Boolean,
        "byte" => PrimitiveType::Byte,
        "short" => PrimitiveType::Short,
        "int" => PrimitiveType::Int,
        "long" => PrimitiveType::Long,
        "float" => PrimitiveType::Float,
        "double" => PrimitiveType::Double,
        "char" => PrimitiveType::Char,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn java_primitive_keyword_recognizes_all_eight() {
        for kw in [
            "boolean", "byte", "short", "int", "long", "float", "double", "char",
        ] {
            assert!(java_primitive_keyword(kw).is_some(), "{kw} should map");
        }
    }

    #[test]
    fn void_is_not_a_primitive_keyword() {
        assert_eq!(java_primitive_keyword("void"), None);
    }
}
