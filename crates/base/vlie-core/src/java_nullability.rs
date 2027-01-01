// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Effective report modes for Java nullability and mutability annotations as
//! `kotlinc` interprets `-Xjsr305`, `-Xjspecify-annotations`, and
//! `-Xnullability-annotations` per Kotlin language version, and what the
//! annotations of a Java type and its scopes come to under them.

mod qualifiers;

use std::collections::BTreeMap;
use std::str::FromStr;

use smol_str::SmolStr;

use crate::KotlinVersion;

pub use qualifiers::{
    JavaNullness, JavaQualifier, JavaScopeDefault, JavaScopeDefaults, JavaTypePosition,
    JavaTypePositions, is_java_scope_default_fqn, is_mutability_annotation_fqn,
    java_nullness_annotation,
};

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

/// The nullability annotation of Vert.x.
const VERTX_NULLABLE: &str = "io.vertx.codegen.annotations.Nullable";

/// The package whose `-Xnullability-annotations` level JSpecify takes.
const JSPECIFY_PACKAGE: &str = "org.jspecify.annotations";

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
    /// Level of the JSR-305 annotations marked
    /// `@kotlin.annotations.jvm.UnderMigration`, from
    /// `-Xjsr305=under-migration:{ignore|warn|strict}` or else from a global
    /// `ignore` or `strict`. `None` leaves each its own status.
    pub jsr305_migration: Option<JavaAnnotationReportLevel>,
    /// Per-annotation JSR-305 overrides (`-Xjsr305=@<fqn>:{ignore|warn|strict}`).
    pub jsr305_user_defined: BTreeMap<SmolStr, JavaAnnotationReportLevel>,
    /// Explicit JSpecify mode (`-Xjspecify-annotations={ignore|warn|strict}`).
    pub jspecify: Option<JavaAnnotationReportLevel>,
    /// Overrides for one annotation or for the annotations a package
    /// declares itself
    /// (`-Xnullability-annotations=@<fqn-or-pkg>:{ignore|warn|strict}`).
    pub nullability_annotations: BTreeMap<SmolStr, JavaAnnotationReportLevel>,
    /// Whether the compiler reads collection-mutability annotations at all
    /// ([`KotlincChange::JavaMutabilityAnnotations`](crate::KotlincChange::JavaMutabilityAnnotations)).
    pub mutability_annotations: bool,
    /// Whether the compiler reads `jakarta.annotation`
    /// ([`KotlincChange::JakartaAnnotations`](crate::KotlincChange::JakartaAnnotations)).
    pub jakarta_annotations: bool,
    /// Whether the compiler reads the nullability annotation of Vert.x
    /// ([`KotlincChange::VertxAnnotations`](crate::KotlincChange::VertxAnnotations)).
    pub vertx_annotations: bool,
    /// Whether two defaults of one declaration have to agree and
    /// `@NullUnmarked` ends an outer default. Otherwise the last default
    /// written holds
    /// ([`KotlincChange::JavaScopeDefaults`](crate::KotlincChange::JavaScopeDefaults)).
    pub agreeing_scope_defaults: bool,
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
            vertx_annotations: true,
            agreeing_scope_defaults: true,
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
        if settings.jsr305_global != JavaAnnotationReportLevel::Warn {
            settings
                .jsr305_migration
                .get_or_insert(settings.jsr305_global);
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
            || (fqn == VERTX_NULLABLE && !self.vertx_annotations)
        {
            return JavaAnnotationReportLevel::Ignore;
        }

        // JSpecify has one level for all its annotations.
        if is_jspecify_fqn(fqn) || kind == JavaAnnotationKind::JSpecifyDefault {
            return self.jspecify_level();
        }

        // JSR-305 defaults and nicknames answer to `-Xjsr305` alone.
        if kind == JavaAnnotationKind::Jsr305Qualifier {
            if let Some(&level) = self.jsr305_user_defined.get(fqn) {
                return level;
            }
            if let Some(status) = under_migration {
                return self.jsr305_migration.unwrap_or(status);
            }
            return self.jsr305_global;
        }

        if let Some(level) = self.nullability_override(fqn) {
            return level;
        }
        match kind {
            JavaAnnotationKind::Mutability => {
                strict_from(KotlinVersion::V2_5, self.language_version)
            }
            _ => default_direct_report_level(fqn, self.language_version),
        }
    }

    fn jspecify_level(&self) -> JavaAnnotationReportLevel {
        self.jspecify
            .or_else(|| self.nullability_annotations.get(JSPECIFY_PACKAGE).copied())
            .unwrap_or_else(|| strict_from(KotlinVersion::V2_1, self.language_version))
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
        } else if value == "enable" {
            // The deprecated spelling of `strict`, which kotlinc reads for
            // the global level only.
            self.jsr305_global = JavaAnnotationReportLevel::Strict;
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

    /// The `-Xnullability-annotations` level of `fqn`: of its own name, or of
    /// the package that declares it. An outer package doesn't count.
    fn nullability_override(&self, fqn: &str) -> Option<JavaAnnotationReportLevel> {
        self.nullability_annotations
            .get(fqn)
            .or_else(|| {
                let (package, _) = fqn.rsplit_once('.')?;
                self.nullability_annotations.get(package)
            })
            .copied()
    }
}

/// `strict` from the language version `since` on, and `warn` before it.
fn strict_from(since: KotlinVersion, language: KotlinVersion) -> JavaAnnotationReportLevel {
    if language >= since {
        JavaAnnotationReportLevel::Strict
    } else {
        JavaAnnotationReportLevel::Warn
    }
}

/// Whether `fqn` belongs to the JSpecify annotation packages.
fn is_jspecify_fqn(fqn: &str) -> bool {
    fqn.starts_with("org.jspecify.annotations.") || fqn.starts_with("org.jspecify.nullness.")
}

/// Default report level for a direct nullability annotation `fqn` at
/// `language_version`, matching `kotlinc`'s `JavaNullabilityAnnotationSettings`.
fn default_direct_report_level(
    fqn: &str,
    language_version: KotlinVersion,
) -> JavaAnnotationReportLevel {
    if fqn.starts_with(JAKARTA_PACKAGE) {
        return strict_from(KotlinVersion::V2_4, language_version);
    }
    match fqn {
        "androidx.annotation.RecentlyNullable" | "androidx.annotation.RecentlyNonNull" => {
            JavaAnnotationReportLevel::Warn
        }
        VERTX_NULLABLE => strict_from(KotlinVersion::V2_5, language_version),
        _ => JavaAnnotationReportLevel::Strict,
    }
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
        settings.vertx_annotations = false;
        settings.mutability_annotations = false;
        assert_eq!(level(&settings, jakarta, direct), ignored);
        assert_eq!(level(&settings, VERTX_NULLABLE, direct), ignored);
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
    fn the_vertx_annotation_is_strict_from_2_5() {
        for (version, expected) in [
            (KotlinVersion::V2_4, JavaAnnotationReportLevel::Warn),
            (KotlinVersion::V2_5, JavaAnnotationReportLevel::Strict),
        ] {
            assert_eq!(
                JavaNullabilitySettings::for_version(version).report_level_for(
                    VERTX_NULLABLE,
                    JavaAnnotationKind::DirectNullability,
                    None
                ),
                expected,
                "{version}"
            );
        }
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
    fn nullability_annotations_override_a_package_and_an_exact_name() {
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
    fn androidx_recently_annotations_warn_and_jakarta_is_strict_from_2_4() {
        let v2_3 = JavaNullabilitySettings::for_version(KotlinVersion::V2_3);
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
            v2_3.report_level_for(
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

    /// The level `fqn` of `kind` gets at Kotlin 2.4 under the three options.
    fn level_with(
        (jsr305, jspecify, nullability): (&[&str], Option<&str>, &[&str]),
        fqn: &str,
        kind: JavaAnnotationKind,
        under_migration: Option<JavaAnnotationReportLevel>,
    ) -> JavaAnnotationReportLevel {
        let words = |values: &[&str]| values.iter().map(SmolStr::new).collect::<Vec<_>>();
        JavaNullabilitySettings::from_options(
            KotlinVersion::V2_4,
            &words(jsr305),
            jspecify,
            &words(nullability),
        )
        .report_level_for(fqn, kind, under_migration)
    }

    /// kotlinc has no entry for these annotations, so no option makes them
    /// say anything.
    #[test]
    fn an_annotation_kotlinc_never_reads_stays_ignored_under_every_option() {
        for (package, name) in [
            ("android.annotation", "RecentlyNullable"),
            ("android.annotation", "RecentlyNonNull"),
            ("org.jetbrains.annotations", "NonNull"),
            ("org.jspecify.nullness", "NonNull"),
            ("com.google.errorprone.annotations", "Nullable"),
        ] {
            let strict = format!("@{package}:strict");
            let settings = JavaNullabilitySettings::from_options(
                KotlinVersion::V2_4,
                &[],
                Some("strict"),
                &[SmolStr::new(&strict)],
            );
            assert_eq!(
                settings.nullness_of(&format!("{package}.{name}"), None),
                None,
                "{package}.{name}"
            );
        }
    }

    /// An override names an annotation or the package that declares it; one
    /// for an outer package reaches nothing below it.
    #[test]
    fn a_package_override_covers_only_the_package_it_names() {
        for (target, level) in [
            (
                "@javax.annotation:ignore",
                JavaAnnotationReportLevel::Ignore,
            ),
            ("@javax:ignore", JavaAnnotationReportLevel::Strict),
        ] {
            assert_eq!(
                level_with(
                    (&[], None, &[target]),
                    "javax.annotation.Nonnull",
                    JavaAnnotationKind::DirectNullability,
                    None
                ),
                level,
                "{target}"
            );
        }
    }

    /// `-Xjspecify-annotations` beats an override of the JSpecify package,
    /// and an override of one of its annotations has no effect.
    #[test]
    fn jspecify_has_one_level_for_the_whole_package() {
        let package: &[&str] = &["@org.jspecify.annotations:ignore"];
        let single: &[&str] = &["@org.jspecify.annotations.NonNull:ignore"];
        for (jspecify, overrides, level) in [
            (None, package, JavaAnnotationReportLevel::Ignore),
            (Some("strict"), package, JavaAnnotationReportLevel::Strict),
            (Some("warn"), single, JavaAnnotationReportLevel::Warn),
            (None, single, JavaAnnotationReportLevel::Strict),
        ] {
            assert_eq!(
                level_with(
                    (&[], jspecify, overrides),
                    "org.jspecify.annotations.NonNull",
                    JavaAnnotationKind::DirectNullability,
                    None
                ),
                level,
                "{jspecify:?} {overrides:?}"
            );
        }
    }

    /// Only `-Xjsr305` decides the level of a JSR-305 default or nickname.
    #[test]
    fn a_nullability_override_leaves_jsr305_qualifiers_alone() {
        assert_eq!(
            level_with(
                (&[], None, &["@javax.annotation:ignore"]),
                "javax.annotation.ParametersAreNonnullByDefault",
                JavaAnnotationKind::Jsr305Qualifier,
                None
            ),
            JavaAnnotationReportLevel::Warn
        );
    }

    /// Without `under-migration:`, a global `strict` or `ignore` also sets
    /// the level of `@UnderMigration` annotations, and `warn` leaves them
    /// their own status.
    #[test]
    fn a_global_jsr305_level_reaches_annotations_under_migration() {
        for (jsr305, level) in [
            (&["strict"][..], JavaAnnotationReportLevel::Strict),
            (&["ignore"], JavaAnnotationReportLevel::Ignore),
            (&["warn"], JavaAnnotationReportLevel::Strict),
            (
                &["ignore", "under-migration:warn"],
                JavaAnnotationReportLevel::Warn,
            ),
        ] {
            assert_eq!(
                level_with(
                    (jsr305, None, &[]),
                    "com.example.NonNullApi",
                    JavaAnnotationKind::Jsr305Qualifier,
                    Some(if jsr305 == ["warn"] {
                        JavaAnnotationReportLevel::Strict
                    } else {
                        JavaAnnotationReportLevel::Warn
                    })
                ),
                level,
                "{jsr305:?}"
            );
        }
    }

    /// kotlinc still reads `-Xjsr305=enable`, its old spelling of `strict`,
    /// as the global level only.
    #[test]
    fn the_enable_spelling_of_the_jsr305_level_is_strict() {
        for (jsr305, level) in [
            ("enable", JavaAnnotationReportLevel::Strict),
            (
                "@com.example.NonNullApi:enable",
                JavaAnnotationReportLevel::Warn,
            ),
        ] {
            assert_eq!(
                level_with(
                    (&[jsr305], None, &[]),
                    "com.example.NonNullApi",
                    JavaAnnotationKind::Jsr305Qualifier,
                    None
                ),
                level,
                "{jsr305}"
            );
        }
    }

    fn at_2_4(options: (&[&str], Option<&str>, &[&str])) -> JavaNullabilitySettings {
        let words = |values: &[&str]| values.iter().map(SmolStr::new).collect::<Vec<_>>();
        JavaNullabilitySettings::from_options(
            KotlinVersion::V2_4,
            &words(options.0),
            options.1,
            &words(options.2),
        )
    }

    /// What `annotations` on one type come to under `settings`, as the
    /// nullness and whether it only warns.
    fn agreed(
        settings: &JavaNullabilitySettings,
        annotations: &[&str],
    ) -> Option<(JavaNullness, bool)> {
        JavaQualifier::agreed(
            annotations
                .iter()
                .filter_map(|fqn| settings.nullness_of(fqn, None)),
        )
        .map(|qualifier| (qualifier.value, qualifier.for_warning))
    }

    /// An ignored annotation says nothing, a strict one prevails over a
    /// warning, and two of one strength that contradict each other cancel.
    #[test]
    fn the_annotations_of_a_type_have_to_agree() {
        const NULLABLE: &str = "org.jetbrains.annotations.Nullable";
        const NOT_NULL: &str = "org.jetbrains.annotations.NotNull";
        const RECENTLY: &str = "androidx.annotation.RecentlyNullable";
        let settings = at_2_4((&[], None, &[]));
        let non_null = Some((JavaNullness::NonNull, false));
        assert_eq!(agreed(&settings, &[NOT_NULL, NOT_NULL]), non_null);
        assert_eq!(agreed(&settings, &[NOT_NULL, NULLABLE]), None);
        assert_eq!(agreed(&settings, &[VERTX_NULLABLE, NOT_NULL]), non_null);
        assert_eq!(agreed(&settings, &[NOT_NULL, RECENTLY]), non_null);
        assert_eq!(
            agreed(&settings, &[VERTX_NULLABLE, RECENTLY]),
            Some((JavaNullness::Nullable, true))
        );

        let warned = at_2_4((&[], None, &["@org.jetbrains.annotations:warn"]));
        assert_eq!(agreed(&warned, &[VERTX_NULLABLE, NOT_NULL]), None);
        let ignored = at_2_4((&[], None, &["@org.jetbrains.annotations.Nullable:ignore"]));
        assert_eq!(agreed(&ignored, &[NOT_NULL, NULLABLE]), non_null);
    }

    /// The default at a parameter under the scopes `scopes`, outermost
    /// first, as the nullness and whether it only warns.
    fn parameter_default(
        settings: &JavaNullabilitySettings,
        scopes: &[&[&str]],
    ) -> Option<(JavaNullness, bool)> {
        let mut defaults = JavaScopeDefaults::default();
        for scope in scopes {
            defaults.enter(
                settings,
                scope
                    .iter()
                    .filter_map(|fqn| settings.scope_default_of(fqn)),
            );
        }
        defaults
            .get(JavaTypePosition::Parameter)
            .map(|default| (default.nullness.value, default.nullness.for_warning))
    }

    const MARKED: &str = "org.jspecify.annotations.NullMarked";
    const UNMARKED: &str = "org.jspecify.annotations.NullUnmarked";
    const NON_NULL_PARAMETERS: &str = "javax.annotation.ParametersAreNonnullByDefault";
    const NULLABLE_PARAMETERS: &str = "javax.annotation.ParametersAreNullableByDefault";

    /// The innermost scope that says something decides, and in one scope a
    /// strict default prevails and contradicting ones cancel.
    #[test]
    fn the_innermost_scope_gives_the_default() {
        let settings = at_2_4((&[], None, &[]));
        let marked = Some((JavaNullness::NonNull, false));
        let nullable = Some((JavaNullness::Nullable, true));
        for (scopes, expected) in [
            (&[&[NON_NULL_PARAMETERS][..], &[MARKED]][..], marked),
            (
                &[&[MARKED], &[NON_NULL_PARAMETERS]],
                Some((JavaNullness::NonNull, true)),
            ),
            (&[&[MARKED], &[NULLABLE_PARAMETERS]], nullable),
            (&[&[NULLABLE_PARAMETERS, MARKED]], marked),
            (&[&[MARKED, NULLABLE_PARAMETERS]], marked),
            (&[&[NON_NULL_PARAMETERS, NULLABLE_PARAMETERS]], None),
            (
                &[&[MARKED], &[NON_NULL_PARAMETERS, NULLABLE_PARAMETERS]],
                marked,
            ),
            (
                &[&[NON_NULL_PARAMETERS], &[UNMARKED]],
                Some((JavaNullness::Unspecified, false)),
            ),
        ] {
            assert_eq!(parameter_default(&settings, scopes), expected, "{scopes:?}");
        }

        let mut before = settings;
        before.agreeing_scope_defaults = false;
        assert_eq!(
            parameter_default(&before, &[&[MARKED, NULLABLE_PARAMETERS]]),
            nullable
        );
        assert_eq!(
            parameter_default(&before, &[&[MARKED], &[UNMARKED]]),
            marked
        );
    }

    /// kotlinc reads no default at all once JSpecify or all of JSR-305 is
    /// ignored.
    #[test]
    fn ignoring_one_family_turns_every_scope_default_off() {
        for (options, marked, parameters) in [
            ((&["ignore"][..], None, &[][..]), false, false),
            ((&[], Some("ignore"), &[]), false, false),
            (
                (&[], None, &["@org.jspecify.annotations:ignore"]),
                false,
                false,
            ),
            ((&["ignore,under-migration:warn"], None, &[]), true, false),
            ((&["ignore,@a.B:warn"], None, &[]), true, false),
            ((&[], None, &[]), true, true),
        ] {
            let settings = at_2_4(options);
            assert_eq!(
                parameter_default(&settings, &[&[MARKED]]).is_some(),
                marked,
                "{options:?}"
            );
            assert_eq!(
                parameter_default(&settings, &[&[NON_NULL_PARAMETERS]]).is_some(),
                parameters,
                "{options:?}"
            );
        }
    }
}
