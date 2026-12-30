// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Effective report modes for Java nullability and mutability annotations as
//! `kotlinc` interprets `-Xjsr305`, `-Xjspecify-annotations`, and
//! `-Xnullability-annotations` per Kotlin language version.

use std::collections::BTreeMap;
use std::str::FromStr;

use smol_str::SmolStr;

use crate::KotlinVersion;

/// Report level for a Java nullability or mutability annotation set.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum JavaAnnotationReportLevel {
    /// Ignore the annotation completely (leave the Java type flexible).
    Ignore,
    /// Keep the Java type flexible for inference and report a warning on
    /// mismatches against the enhanced type.
    #[default]
    Warn,
    /// Enhance the Java type strictly so mismatches are hard errors.
    Strict,
}

impl FromStr for JavaAnnotationReportLevel {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "ignore" => Ok(Self::Ignore),
            "warn" => Ok(Self::Warn),
            "strict" => Ok(Self::Strict),
            _ => Err(()),
        }
    }
}

/// Which kotlinc annotation category an annotation belongs to when deciding its
/// default report level and which CLI flags govern it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum JavaAnnotationKind {
    /// A direct nullability annotation (`@NotNull`, `@Nullable`, `@Nonnull`,
    /// `@CheckForNull`, `@RecentlyNullable`, JSpecify `@Nullable`/`@NonNull`,
    /// Jakarta `@Nonnull`/`@Nullable`, etc.).
    DirectNullability,
    /// A JSpecify scope default (`@NullMarked` / `@NullUnmarked`).
    JSpecifyDefault,
    /// A JSR-305 `@TypeQualifierDefault` or `@TypeQualifierNickname`
    /// annotation (`@ParametersAreNonnullByDefault`, Spring `@NonNullApi`,
    /// custom nicknames).
    Jsr305Qualifier,
    /// A JetBrains collection-mutability annotation (`@Unmodifiable`,
    /// `@UnmodifiableView`).
    Mutability,
}

/// The package of Jakarta's annotations, with its trailing dot.
const JAKARTA_PACKAGE: &str = "jakarta.annotation.";

/// Per-compilation Java nullability annotation report settings computed from
/// Kotlin language version and compiler arguments (`-Xjsr305`,
/// `-Xjspecify-annotations`, `-Xnullability-annotations`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct JavaNullabilitySettings {
    /// Effective Kotlin language version for default report levels.
    pub language_version: KotlinVersion,
    /// Global JSR-305 level (`-Xjsr305={ignore|warn|strict}`), defaulting to
    /// [`JavaAnnotationReportLevel::Warn`].
    pub jsr305_global: JavaAnnotationReportLevel,
    /// Override for `@kotlin.annotations.jvm.UnderMigration` JSR-305
    /// annotations (`-Xjsr305=under-migration:{ignore|warn|strict}`).
    pub jsr305_migration: Option<JavaAnnotationReportLevel>,
    /// Per-annotation JSR-305 overrides (`-Xjsr305=@<fqn>:{ignore|warn|strict}`).
    pub jsr305_user_defined: BTreeMap<SmolStr, JavaAnnotationReportLevel>,
    /// Explicit JSpecify mode (`-Xjspecify-annotations={ignore|warn|strict}`).
    pub jspecify: Option<JavaAnnotationReportLevel>,
    /// Per-annotation or per-package overrides
    /// (`-Xnullability-annotations=@<fqn-or-pkg>:{ignore|warn|strict}`).
    pub nullability_annotations: BTreeMap<SmolStr, JavaAnnotationReportLevel>,
    /// Whether the compiler reads collection-mutability annotations at all
    /// ([`KotlincChange::JavaMutabilityAnnotations`](crate::KotlincChange::JavaMutabilityAnnotations)).
    pub mutability_annotations: bool,
    /// Whether the compiler reads `jakarta.annotation`
    /// ([`KotlincChange::JakartaAnnotations`](crate::KotlincChange::JakartaAnnotations)).
    pub jakarta_annotations: bool,
}

impl Default for JavaNullabilitySettings {
    fn default() -> Self {
        Self::for_version(KotlinVersion::LATEST)
    }
}

impl JavaNullabilitySettings {
    /// Default settings for `language_version` with no explicit CLI overrides.
    pub fn for_version(language_version: KotlinVersion) -> Self {
        Self {
            language_version,
            jsr305_global: JavaAnnotationReportLevel::Warn,
            jsr305_migration: None,
            jsr305_user_defined: BTreeMap::new(),
            jspecify: None,
            nullability_annotations: BTreeMap::new(),
            mutability_annotations: true,
            jakarta_annotations: true,
        }
    }

    /// Build settings from parsed `-Xjsr305`, `-Xjspecify-annotations`, and
    /// `-Xnullability-annotations` values at `language_version`.
    pub fn from_options(
        language_version: KotlinVersion,
        jsr305: &[SmolStr],
        jspecify: Option<&str>,
        nullability_annotations: &[SmolStr],
    ) -> Self {
        let mut settings = Self::for_version(language_version);
        for entry in jsr305 {
            for part in entry.split(',') {
                settings.apply_jsr305(part);
            }
        }
        if let Some(level) = jspecify.and_then(|s| s.parse().ok()) {
            settings.jspecify = Some(level);
        }
        for entry in nullability_annotations {
            for part in entry.split(',') {
                settings.apply_nullability_annotation(part);
            }
        }
        settings
    }

    /// Effective report level for the annotation `fqn` of `kind`, with
    /// optional `@UnderMigration(status = ...)` level on the annotation class.
    pub fn report_level_for(
        &self,
        fqn: &str,
        kind: JavaAnnotationKind,
        under_migration: Option<JavaAnnotationReportLevel>,
    ) -> JavaAnnotationReportLevel {
        if (kind == JavaAnnotationKind::Mutability && !self.mutability_annotations)
            || (fqn.starts_with(JAKARTA_PACKAGE) && !self.jakarta_annotations)
        {
            return JavaAnnotationReportLevel::Ignore;
        }

        // 1. Explicit `-Xnullability-annotations` (exact FQN or longest enclosing package).
        if let Some(level) = self.match_nullability_override(fqn) {
            return level;
        }

        // 2. JSpecify annotations and `@NullMarked`/`@NullUnmarked`.
        if is_jspecify_fqn(fqn) || kind == JavaAnnotationKind::JSpecifyDefault {
            return self.jspecify.unwrap_or_else(|| {
                if self.language_version >= KotlinVersion::V2_1 {
                    JavaAnnotationReportLevel::Strict
                } else {
                    JavaAnnotationReportLevel::Warn
                }
            });
        }

        // 3. JSR-305 `@TypeQualifierDefault` / `@TypeQualifierNickname`.
        if kind == JavaAnnotationKind::Jsr305Qualifier {
            if let Some(&level) = self.jsr305_user_defined.get(fqn) {
                return level;
            }
            if let Some(migration_default) = under_migration {
                return self.jsr305_migration.unwrap_or(migration_default);
            }
            return self.jsr305_global;
        }

        // 4. JetBrains mutability annotations (`@Unmodifiable`, `@UnmodifiableView`)
        // default to `Warn` before Kotlin 2.5 and `Strict` from it on
        // (overridable via `-Xnullability-annotations`).
        if kind == JavaAnnotationKind::Mutability {
            return if self.language_version >= KotlinVersion::V2_5 {
                JavaAnnotationReportLevel::Strict
            } else {
                JavaAnnotationReportLevel::Warn
            };
        }

        // 5. Direct nullability annotations — defaults per family and version.
        default_direct_report_level(fqn, self.language_version)
    }

    fn apply_jsr305(&mut self, value: &str) {
        if let Some(rest) = value.strip_prefix("under-migration:") {
            if let Ok(level) = rest.parse() {
                self.jsr305_migration = Some(level);
            }
        } else if let Some(rest) = value.strip_prefix('@') {
            if let Some((fqn, mode)) = rest.split_once(':')
                && !fqn.is_empty()
                && let Ok(level) = mode.parse()
            {
                self.jsr305_user_defined.insert(SmolStr::new(fqn), level);
            }
        } else if let Ok(level) = value.parse() {
            self.jsr305_global = level;
        }
    }

    fn apply_nullability_annotation(&mut self, value: &str) {
        let Some(rest) = value.strip_prefix('@') else {
            return;
        };
        let Some((target, mode)) = rest.split_once(':') else {
            return;
        };
        if !target.is_empty()
            && let Ok(level) = mode.parse()
        {
            self.nullability_annotations
                .insert(SmolStr::new(target), level);
        }
    }

    /// Match `fqn` against `-Xnullability-annotations` entries, preferring
    /// exact FQN matches and then the longest matching package prefix.
    fn match_nullability_override(&self, fqn: &str) -> Option<JavaAnnotationReportLevel> {
        if self.nullability_annotations.is_empty() {
            return None;
        }
        if let Some(&exact) = self.nullability_annotations.get(fqn) {
            return Some(exact);
        }
        let mut cursor = fqn;
        while let Some((prefix, _)) = cursor.rsplit_once('.') {
            if let Some(&level) = self.nullability_annotations.get(prefix) {
                return Some(level);
            }
            cursor = prefix;
        }
        None
    }
}

/// Whether `fqn` belongs to the JSpecify annotation packages.
pub fn is_jspecify_fqn(fqn: &str) -> bool {
    fqn.starts_with("org.jspecify.annotations.") || fqn.starts_with("org.jspecify.nullness.")
}

/// Whether `fqn` is one of JetBrains' collection-mutability annotations.
pub fn is_mutability_annotation_fqn(fqn: &str) -> bool {
    matches!(
        fqn,
        "org.jetbrains.annotations.Unmodifiable" | "org.jetbrains.annotations.UnmodifiableView"
    )
}

/// Whether `fqn` is a known built-in JSR-305 default/nickname qualifier whose
/// report level is governed by `-Xjsr305` (default `Warn`).
pub fn is_known_jsr305_qualifier_fqn(fqn: &str) -> bool {
    matches!(
        fqn,
        "javax.annotation.ParametersAreNonnullByDefault"
            | "javax.annotation.ParametersAreNullableByDefault"
            | "org.springframework.lang.NonNullApi"
            | "org.springframework.lang.NonNullFields"
            | "org.springframework.lang.NonNull"
            | "org.springframework.lang.Nullable"
    )
}

/// Default report level for a direct nullability annotation `fqn` at
/// `language_version`, matching `kotlinc`'s `JavaNullabilityAnnotationSettings`.
fn default_direct_report_level(
    fqn: &str,
    language_version: KotlinVersion,
) -> JavaAnnotationReportLevel {
    if fqn.starts_with(JAKARTA_PACKAGE) {
        return if language_version >= KotlinVersion::V2_1 {
            JavaAnnotationReportLevel::Strict
        } else {
            JavaAnnotationReportLevel::Warn
        };
    }
    if matches!(
        fqn,
        "androidx.annotation.RecentlyNullable"
            | "androidx.annotation.RecentlyNonNull"
            | "android.annotation.RecentlyNullable"
            | "android.annotation.RecentlyNonNull"
    ) {
        return JavaAnnotationReportLevel::Warn;
    }
    if fqn.starts_with("io.reactivex.rxjava3.annotations.") {
        return JavaAnnotationReportLevel::Strict;
    }
    if fqn.starts_with("com.google.errorprone.annotations.") {
        return JavaAnnotationReportLevel::Ignore;
    }
    JavaAnnotationReportLevel::Strict
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annotations_the_compiler_does_not_read_are_ignored() {
        let mut settings = JavaNullabilitySettings::for_version(KotlinVersion::V2_1);
        let level = |settings: &JavaNullabilitySettings, fqn, kind| {
            settings.report_level_for(fqn, kind, None)
        };
        let jakarta = "jakarta.annotation.Nullable";
        let unmodifiable = "org.jetbrains.annotations.Unmodifiable";
        let direct = JavaAnnotationKind::DirectNullability;
        let ignored = JavaAnnotationReportLevel::Ignore;
        assert_ne!(level(&settings, jakarta, direct), ignored);
        assert_ne!(
            level(&settings, unmodifiable, JavaAnnotationKind::Mutability),
            ignored
        );

        settings.jakarta_annotations = false;
        settings.mutability_annotations = false;
        assert_eq!(level(&settings, jakarta, direct), ignored);
        assert_eq!(
            level(&settings, unmodifiable, JavaAnnotationKind::Mutability),
            ignored
        );
        assert_ne!(
            level(&settings, "javax.annotation.Nullable", direct),
            ignored
        );
    }

    #[test]
    fn jspecify_defaults_warn_before_2_1_and_strict_from_2_1() {
        let v2_0 = JavaNullabilitySettings::for_version(KotlinVersion::V2_0);
        assert_eq!(
            v2_0.report_level_for(
                "org.jspecify.annotations.Nullable",
                JavaAnnotationKind::DirectNullability,
                None
            ),
            JavaAnnotationReportLevel::Warn
        );
        assert_eq!(
            v2_0.report_level_for(
                "org.jspecify.annotations.NullMarked",
                JavaAnnotationKind::JSpecifyDefault,
                None
            ),
            JavaAnnotationReportLevel::Warn
        );

        let v2_1 = JavaNullabilitySettings::for_version(KotlinVersion::V2_1);
        assert_eq!(
            v2_1.report_level_for(
                "org.jspecify.annotations.Nullable",
                JavaAnnotationKind::DirectNullability,
                None
            ),
            JavaAnnotationReportLevel::Strict
        );
        assert_eq!(
            v2_1.report_level_for(
                "org.jspecify.annotations.NullMarked",
                JavaAnnotationKind::JSpecifyDefault,
                None
            ),
            JavaAnnotationReportLevel::Strict
        );
    }

    #[test]
    fn jsr305_qualifiers_default_to_warn_and_honor_flags() {
        let defaults = JavaNullabilitySettings::for_version(KotlinVersion::V2_4);
        assert_eq!(
            defaults.report_level_for(
                "javax.annotation.ParametersAreNonnullByDefault",
                JavaAnnotationKind::Jsr305Qualifier,
                None
            ),
            JavaAnnotationReportLevel::Warn
        );

        let strict = JavaNullabilitySettings::from_options(
            KotlinVersion::V2_4,
            &[SmolStr::new("strict")],
            None,
            &[],
        );
        assert_eq!(
            strict.report_level_for(
                "javax.annotation.ParametersAreNonnullByDefault",
                JavaAnnotationKind::Jsr305Qualifier,
                None
            ),
            JavaAnnotationReportLevel::Strict
        );

        let specific = JavaNullabilitySettings::from_options(
            KotlinVersion::V2_4,
            &[
                SmolStr::new("strict"),
                SmolStr::new("@javax.annotation.ParametersAreNonnullByDefault:ignore"),
            ],
            None,
            &[],
        );
        assert_eq!(
            specific.report_level_for(
                "javax.annotation.ParametersAreNonnullByDefault",
                JavaAnnotationKind::Jsr305Qualifier,
                None
            ),
            JavaAnnotationReportLevel::Ignore
        );

        let comma_joined = JavaNullabilitySettings::from_options(
            KotlinVersion::V2_4,
            &[SmolStr::new(
                "strict,under-migration:warn,@javax.annotation.ParametersAreNonnullByDefault:ignore",
            )],
            None,
            &[],
        );
        assert_eq!(
            comma_joined.report_level_for(
                "javax.annotation.ParametersAreNonnullByDefault",
                JavaAnnotationKind::Jsr305Qualifier,
                None
            ),
            JavaAnnotationReportLevel::Ignore
        );
        assert_eq!(
            comma_joined.report_level_for(
                "com.example.CustomJsr305",
                JavaAnnotationKind::Jsr305Qualifier,
                Some(JavaAnnotationReportLevel::Ignore)
            ),
            JavaAnnotationReportLevel::Warn
        );
        assert_eq!(
            comma_joined.report_level_for(
                "com.example.CustomJsr305",
                JavaAnnotationKind::Jsr305Qualifier,
                None
            ),
            JavaAnnotationReportLevel::Strict
        );
    }

    #[test]
    fn nullability_annotations_override_longest_package_and_exact_fqn() {
        let settings = JavaNullabilitySettings::from_options(
            KotlinVersion::V2_4,
            &[],
            Some("strict"),
            &[
                SmolStr::new("@javax.annotation:warn"),
                SmolStr::new("@javax.annotation.Nonnull:ignore"),
                SmolStr::new("@org.jetbrains.annotations.Unmodifiable:ignore"),
                SmolStr::new("@org.jetbrains.annotations.UnmodifiableView:strict"),
            ],
        );
        let defaults = JavaNullabilitySettings::for_version(KotlinVersion::V2_4);
        assert_eq!(
            defaults.report_level_for(
                "org.jetbrains.annotations.Unmodifiable",
                JavaAnnotationKind::Mutability,
                None
            ),
            JavaAnnotationReportLevel::Warn
        );
        assert_eq!(
            settings.report_level_for(
                "javax.annotation.Nullable",
                JavaAnnotationKind::DirectNullability,
                None
            ),
            JavaAnnotationReportLevel::Warn
        );
        assert_eq!(
            settings.report_level_for(
                "javax.annotation.Nonnull",
                JavaAnnotationKind::DirectNullability,
                None
            ),
            JavaAnnotationReportLevel::Ignore
        );
        assert_eq!(
            settings.report_level_for(
                "org.jetbrains.annotations.Unmodifiable",
                JavaAnnotationKind::Mutability,
                None
            ),
            JavaAnnotationReportLevel::Ignore
        );
        assert_eq!(
            settings.report_level_for(
                "org.jetbrains.annotations.UnmodifiableView",
                JavaAnnotationKind::Mutability,
                None
            ),
            JavaAnnotationReportLevel::Strict
        );
    }

    #[test]
    fn mutability_annotations_are_strict_from_2_5() {
        for (version, level) in [
            (KotlinVersion::V2_4, JavaAnnotationReportLevel::Warn),
            (KotlinVersion::V2_5, JavaAnnotationReportLevel::Strict),
        ] {
            for fqn in [
                "org.jetbrains.annotations.Unmodifiable",
                "org.jetbrains.annotations.UnmodifiableView",
            ] {
                assert_eq!(
                    JavaNullabilitySettings::for_version(version).report_level_for(
                        fqn,
                        JavaAnnotationKind::Mutability,
                        None
                    ),
                    level
                );
            }
        }
    }

    #[test]
    fn android_recently_defaults_warn_and_jakarta_tracks_2_1() {
        let v2_0 = JavaNullabilitySettings::for_version(KotlinVersion::V2_0);
        let v2_4 = JavaNullabilitySettings::for_version(KotlinVersion::V2_4);
        assert_eq!(
            v2_4.report_level_for(
                "androidx.annotation.RecentlyNullable",
                JavaAnnotationKind::DirectNullability,
                None
            ),
            JavaAnnotationReportLevel::Warn
        );
        assert_eq!(
            v2_0.report_level_for(
                "jakarta.annotation.Nonnull",
                JavaAnnotationKind::DirectNullability,
                None
            ),
            JavaAnnotationReportLevel::Warn
        );
        assert_eq!(
            v2_4.report_level_for(
                "jakarta.annotation.Nonnull",
                JavaAnnotationKind::DirectNullability,
                None
            ),
            JavaAnnotationReportLevel::Strict
        );
    }
}
