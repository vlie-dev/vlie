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
