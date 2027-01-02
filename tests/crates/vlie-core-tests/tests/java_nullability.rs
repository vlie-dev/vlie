// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use smol_str::SmolStr;
use vlie_core::{
    JavaAnnotationKind, JavaAnnotationReportLevel, JavaNullabilitySettings, JavaNullness,
    JavaQualifier, JavaScopeDefault, JavaScopeDefaults, JavaTypePosition, JavaTypePositions,
    KotlinVersion, is_java_scope_default_fqn, is_mutability_annotation_fqn,
    java_nullness_annotation,
};

const VERTX_NULLABLE: &str = "io.vertx.codegen.annotations.Nullable";

#[test]
fn annotations_the_compiler_does_not_read_are_ignored() {
    let mut settings = JavaNullabilitySettings::for_version(KotlinVersion::V2_1);
    let level =
        |settings: &JavaNullabilitySettings, fqn, kind| settings.report_level_for(fqn, kind, None);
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

/// An option value that kotlinc rejects leaves the settings as they are, and
/// the valid one beside it counts.
#[test]
fn a_malformed_option_changes_nothing() {
    let unset = JavaNullabilitySettings::for_version(KotlinVersion::V2_4);
    for value in [
        "",
        "Strict",
        "error",
        " strict",
        "under-migration",
        "under-migration:",
        "under-migration:enable",
        "@a.B",
        "@:strict",
        "@a.B:",
        "@a.B:error",
        "a.B:strict",
    ] {
        assert_eq!(at_2_4((&[value], None, &[])), unset, "-Xjsr305={value}");
    }
    for value in ["", "enable", "STRICT"] {
        assert_eq!(at_2_4((&[], Some(value), &[])), unset, "jspecify {value}");
    }
    for value in [
        "", "strict", "a.b:warn", "@a.b", "@:warn", "@a.b:", "@a.b:no",
    ] {
        assert_eq!(at_2_4((&[], None, &[value])), unset, "nullability {value}");
    }
    let warn = JavaAnnotationReportLevel::Warn;
    let named = [(SmolStr::new("a.b"), warn)];
    let settings = at_2_4((&["@a.b:warn,@c"], None, &["@d,@a.b:warn"]));
    assert_eq!(settings.jsr305_user_defined, named.clone().into());
    assert_eq!(settings.nullability_annotations, named.into());
}

/// The last setting of one target holds.
#[test]
fn a_later_option_replaces_an_earlier_one() {
    let settings = at_2_4((
        &["strict", "@a.B:warn", "ignore,@a.B:strict"],
        None,
        &["@a:warn", "@a:ignore"],
    ));
    let strict = JavaAnnotationReportLevel::Strict;
    let ignore = JavaAnnotationReportLevel::Ignore;
    assert_eq!(settings.jsr305_global, ignore);
    assert_eq!(settings.jsr305_migration, Some(ignore));
    assert_eq!(settings.jsr305_user_defined["a.B"], strict);
    assert_eq!(settings.nullability_annotations["a"], ignore);
}

/// An annotation in no package has no package to be overridden by.
#[test]
fn an_annotation_without_a_package_is_overridden_by_its_name_alone() {
    let level = |target| {
        level_with(
            (&[], None, &[target]),
            "NonNull",
            JavaAnnotationKind::DirectNullability,
            None,
        )
    };
    assert_eq!(level("@NonNull:warn"), JavaAnnotationReportLevel::Warn);
    assert_eq!(level("@Non:warn"), JavaAnnotationReportLevel::Strict);
}

/// The constants of `javax.annotation.meta.When`.
#[test]
fn a_jsr305_annotation_says_what_its_when_says() {
    const NONNULL: &str = "javax.annotation.Nonnull";
    let settings = at_2_4((&[], None, &[]));
    for (when, nullness) in [
        (None, Some(JavaNullness::NonNull)),
        (Some("ALWAYS"), Some(JavaNullness::NonNull)),
        (Some("MAYBE"), Some(JavaNullness::Nullable)),
        (Some("NEVER"), Some(JavaNullness::Nullable)),
        (Some("UNKNOWN"), Some(JavaNullness::Unspecified)),
        (Some("always"), None),
        (Some(""), None),
    ] {
        assert_eq!(
            java_nullness_annotation(NONNULL, when),
            nullness,
            "{when:?}"
        );
        assert_eq!(
            settings.nullness_of(NONNULL, when).map(|q| q.value),
            nullness,
            "{when:?}"
        );
    }
    // No other annotation has the argument.
    assert_eq!(
        java_nullness_annotation("org.jetbrains.annotations.NotNull", Some("MAYBE")),
        Some(JavaNullness::NonNull)
    );
}

/// The annotations that kotlinc knows by name, each package with its names.
#[test]
fn kotlinc_knows_these_annotations_by_name() {
    use JavaNullness::{NonNull, Nullable, Unspecified};
    for (package, names) in [
        (
            "android.annotation",
            &[("Nullable", Nullable), ("NonNull", NonNull)][..],
        ),
        (
            "android.support.annotation",
            &[("Nullable", Nullable), ("NonNull", NonNull)],
        ),
        (
            "androidx.annotation",
            &[
                ("Nullable", Nullable),
                ("NonNull", NonNull),
                ("RecentlyNullable", Nullable),
                ("RecentlyNonNull", NonNull),
            ],
        ),
        (
            "com.android.annotations",
            &[("Nullable", Nullable), ("NonNull", NonNull)],
        ),
        (
            "edu.umd.cs.findbugs.annotations",
            &[
                ("Nullable", Nullable),
                ("CheckForNull", Nullable),
                ("PossiblyNull", Nullable),
                ("NonNull", NonNull),
            ],
        ),
        (
            "io.reactivex.annotations",
            &[("Nullable", Nullable), ("NonNull", NonNull)],
        ),
        (
            "io.reactivex.rxjava3.annotations",
            &[("Nullable", Nullable), ("NonNull", NonNull)],
        ),
        ("io.vertx.codegen.annotations", &[("Nullable", Nullable)]),
        (
            "jakarta.annotation",
            &[("Nullable", Nullable), ("Nonnull", NonNull)],
        ),
        (
            "javax.annotation",
            &[
                ("Nullable", Nullable),
                ("CheckForNull", Nullable),
                ("Nonnull", NonNull),
            ],
        ),
        ("lombok", &[("NonNull", NonNull)]),
        (
            "org.checkerframework.checker.nullness.compatqual",
            &[("NullableDecl", Nullable), ("NonNullDecl", NonNull)],
        ),
        (
            "org.checkerframework.checker.nullness.qual",
            &[("Nullable", Nullable), ("NonNull", NonNull)],
        ),
        (
            "org.eclipse.jdt.annotation",
            &[("Nullable", Nullable), ("NonNull", NonNull)],
        ),
        (
            "org.jetbrains.annotations",
            &[("Nullable", Nullable), ("NotNull", NonNull)],
        ),
        (
            "org.jspecify.annotations",
            &[
                ("Nullable", Nullable),
                ("NonNull", NonNull),
                ("NullnessUnspecified", Unspecified),
            ],
        ),
        (
            "org.jspecify.nullness",
            &[("Nullable", Nullable), ("NullnessUnspecified", Unspecified)],
        ),
        (
            "org.springframework.lang",
            &[("Nullable", Nullable), ("NonNull", NonNull)],
        ),
    ] {
        for (name, nullness) in names {
            let fqn = format!("{package}.{name}");
            assert_eq!(
                java_nullness_annotation(&fqn, None),
                Some(*nullness),
                "{fqn}"
            );
        }
        let fqn = format!("{package}.Other");
        assert_eq!(java_nullness_annotation(&fqn, None), None, "{fqn}");
    }
    for fqn in [
        "",
        "Nullable",
        "lombok.Nonnull",
        "org.jetbrains.annotations",
    ] {
        assert_eq!(java_nullness_annotation(fqn, None), None, "{fqn:?}");
    }
}

/// Spring's annotations are nicknames of JSR-305, so its option alone sets
/// their level.
#[test]
fn a_spring_annotation_answers_to_the_jsr305_option() {
    const SPRING: &str = "org.springframework.lang.Nullable";
    for (options, expected) in [
        (
            (&[][..], None, &[][..]),
            Some(JavaAnnotationReportLevel::Warn),
        ),
        (
            (&["strict"], None, &[]),
            Some(JavaAnnotationReportLevel::Strict),
        ),
        ((&["ignore"], None, &[]), None),
        (
            (&[], None, &["@org.springframework.lang:ignore"]),
            Some(JavaAnnotationReportLevel::Warn),
        ),
    ] {
        let qualifier = at_2_4(options).nullness_of(SPRING, None);
        assert_eq!(qualifier.map(|q| q.level()), expected, "{options:?}");
    }
}

#[test]
fn a_mutability_annotation_makes_a_collection_read_only() {
    for (fqn, known) in [
        ("org.jetbrains.annotations.Unmodifiable", true),
        ("org.jetbrains.annotations.UnmodifiableView", true),
        ("org.jetbrains.annotations.NotNull", false),
        ("org.jetbrains.annotations.UnmodifiableViews", false),
        ("Unmodifiable", false),
    ] {
        assert_eq!(is_mutability_annotation_fqn(fqn), known, "{fqn}");
        let warning = known.then_some(JavaQualifier {
            value: (),
            for_warning: true,
        });
        assert_eq!(at_2_4((&[], None, &[])).read_only_of(fqn), warning, "{fqn}");
        let package = "@org.jetbrains.annotations:ignore";
        assert_eq!(
            at_2_4((&[], None, &[package])).read_only_of(fqn),
            None,
            "{fqn}"
        );
    }
}

/// A level and the qualifier read at it lead to each other.
#[test]
fn a_qualifier_keeps_the_level_it_was_read_at() {
    for level in [
        JavaAnnotationReportLevel::Warn,
        JavaAnnotationReportLevel::Strict,
    ] {
        let qualifier = JavaQualifier::at_level((), level).unwrap();
        assert_eq!(qualifier.level(), level);
    }
    assert_eq!(
        JavaQualifier::at_level((), JavaAnnotationReportLevel::Ignore),
        None
    );
    assert_eq!(JavaQualifier::<()>::agreed([]), None);
}

const POSITIONS: [JavaTypePosition; 4] = [
    JavaTypePosition::Parameter,
    JavaTypePosition::MethodReturn,
    JavaTypePosition::Field,
    JavaTypePosition::Nested,
];

/// The positions at which a default that applies to `positions` is found.
fn reached(positions: JavaTypePositions) -> Vec<JavaTypePosition> {
    let mut defaults = JavaScopeDefaults::default();
    defaults.enter(
        &at_2_4((&[], None, &[])),
        [JavaScopeDefault {
            nullness: JavaQualifier {
                value: JavaNullness::NonNull,
                for_warning: false,
            },
            positions,
            keeps_type_variables: false,
        }],
    );
    POSITIONS
        .into_iter()
        .filter(|position| defaults.get(*position).is_some())
        .collect()
}

/// A `@TypeQualifierDefault` names its positions by the constants of
/// `ElementType`, of which the others give none.
#[test]
fn an_element_type_names_the_positions_it_reaches() {
    use JavaTypePosition::{Field, MethodReturn, Parameter};
    for (names, expected) in [
        (&[][..], &[][..]),
        (&["PARAMETER"], &[Parameter]),
        (&["METHOD"], &[MethodReturn]),
        (&["FIELD"], &[Field]),
        (&["FIELD", "PARAMETER", "FIELD"], &[Parameter, Field]),
        (&["TYPE_USE"], &POSITIONS),
        (&["METHOD", "TYPE_USE"], &POSITIONS),
        (&["TYPE_USE", "METHOD"], &POSITIONS),
        (
            &["TYPE", "LOCAL_VARIABLE", "TYPE_PARAMETER", "parameter", ""],
            &[],
        ),
    ] {
        let mut positions = JavaTypePositions::default();
        for name in names {
            positions.insert_element_type(name);
        }
        assert_eq!(reached(positions), expected, "{names:?}");
        assert_eq!(positions.is_empty(), expected.is_empty(), "{names:?}");
        assert_eq!(positions, JavaTypePositions::of(expected), "{names:?}");
    }
}

/// Each known default with the positions it reaches, its nullness, and
/// whether a type variable keeps the nullability of its argument under it.
#[test]
fn a_scope_annotation_reaches_its_own_positions() {
    use JavaNullness::{NonNull, Nullable, Unspecified};
    use JavaTypePosition::{Field, MethodReturn, Parameter};
    let settings = at_2_4((&[], None, &[]));
    for (fqn, positions, nullness, jspecify) in [
        (MARKED, &POSITIONS[..], NonNull, true),
        (
            "org.jspecify.nullness.NullMarked",
            &POSITIONS[..],
            NonNull,
            true,
        ),
        (UNMARKED, &POSITIONS[..], Unspecified, true),
        (NON_NULL_PARAMETERS, &[Parameter], NonNull, false),
        (NULLABLE_PARAMETERS, &[Parameter], Nullable, false),
        (
            "org.springframework.lang.NonNullApi",
            &[Parameter, MethodReturn],
            NonNull,
            false,
        ),
        (
            "org.springframework.lang.NonNullFields",
            &[Field],
            NonNull,
            false,
        ),
    ] {
        assert!(is_java_scope_default_fqn(fqn), "{fqn}");
        let default = settings.scope_default_of(fqn).unwrap();
        assert_eq!(reached(default.positions), positions, "{fqn}");
        assert_eq!(default.nullness.value, nullness, "{fqn}");
        // JSR-305 only warns unless an option says otherwise.
        assert_eq!(default.nullness.for_warning, !jspecify, "{fqn}");
        assert_eq!(default.keeps_type_variables, jspecify, "{fqn}");
    }
    for fqn in [
        "",
        "NullMarked",
        "org.jspecify.nullness.NullUnmarked",
        "org.jspecify.annotations.NonNull",
        "javax.annotation.Nonnull",
        "org.springframework.lang.NonNull",
    ] {
        assert!(!is_java_scope_default_fqn(fqn), "{fqn:?}");
        assert!(settings.scope_default_of(fqn).is_none(), "{fqn:?}");
    }
}

/// A default of one position leaves the outer default at the others, and two
/// that cancel out stay cancelled whatever follows them.
#[test]
fn defaults_are_decided_for_each_position_alone() {
    let settings = at_2_4((&[], None, &[]));
    let mut defaults = JavaScopeDefaults::default();
    defaults.enter(&settings, settings.scope_default_of(MARKED));
    defaults.enter(&settings, settings.scope_default_of(NULLABLE_PARAMETERS));
    let nullness = |defaults: &JavaScopeDefaults, position| {
        defaults.get(position).map(|default| default.nullness.value)
    };
    for position in POSITIONS {
        let expected = if position == JavaTypePosition::Parameter {
            JavaNullness::Nullable
        } else {
            JavaNullness::NonNull
        };
        assert_eq!(
            nullness(&defaults, position),
            Some(expected),
            "{position:?}"
        );
    }
    // The third default agrees with the first, which the second cancelled.
    assert_eq!(
        parameter_default(
            &settings,
            &[&[
                NON_NULL_PARAMETERS,
                NULLABLE_PARAMETERS,
                NON_NULL_PARAMETERS
            ]]
        ),
        None
    );
    // Entering a scope that declares nothing changes nothing.
    let before = defaults;
    defaults.enter(&settings, []);
    assert_eq!(defaults, before);
}
