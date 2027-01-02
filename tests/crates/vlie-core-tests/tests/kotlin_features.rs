// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use vlie_core::{KOTLIN_FEATURES, KotlinFeatures, KotlinVersion};

#[test]
fn compiler_arguments_turn_kotlin_features_on_and_off() {
    let feature = "ForbidParenthesizedLhsInAssignments";
    let on =
        KotlinFeatures::from_compiler_args(&["-XXLanguage:+ForbidParenthesizedLhsInAssignments"]);
    assert!(on.enabled(feature, KotlinVersion::LATEST));
    let off_again = KotlinFeatures::from_compiler_args(&[
        "-XXLanguage:+ForbidParenthesizedLhsInAssignments",
        "-XXLanguage:-ForbidParenthesizedLhsInAssignments",
    ]);
    assert!(!off_again.enabled(feature, KotlinVersion::LATEST));
    let progressive = KotlinFeatures::from_compiler_args(&["-progressive"]);
    assert!(!progressive.enabled(feature, KotlinVersion::LATEST));
    assert!(progressive.enabled("ProhibitNothingAsCatchParameter", KotlinVersion::V2_0));
    let explicit = KotlinFeatures::from_compiler_args(&[
        "-XXLanguage:+ForbidParenthesizedLhsInAssignments",
        "-progressive",
    ]);
    assert!(explicit.enabled(feature, KotlinVersion::LATEST));
    let unrelated =
        KotlinFeatures::from_compiler_args(&["-XXLanguage:+NoSuchFeature", "-progressive"]);
    assert_eq!(unrelated, progressive);
    assert_eq!(
        KotlinFeatures::from_compiler_args(&["-XXLanguage:+NoSuchFeature"]),
        KotlinFeatures::default()
    );
}

/// kotlinc's own table keeps this change out of `-progressive`, so only
/// its language version or its name turns it on.
#[test]
fn progressive_leaves_the_flexible_type_argument_change_off() {
    let feature = "DontMakeExplicitNullableJavaTypeArgumentsFlexible";
    let progressive = KotlinFeatures::from_compiler_args(&["-progressive"]);
    assert!(!progressive.enabled(feature, KotlinVersion::V2_3));
    assert!(progressive.enabled(feature, KotlinVersion::V2_4));
}

/// A named switch beats the opt-in flag of the same feature wherever the
/// two stand, and the last of two named switches wins.
#[test]
fn a_named_switch_beats_an_opt_in_flag_in_either_order() {
    for args in [
        ["-Xwhen-guards", "-XXLanguage:-WhenGuards"],
        ["-XXLanguage:-WhenGuards", "-Xwhen-guards"],
    ] {
        let features = KotlinFeatures::from_compiler_args(&args);
        assert!(
            !features.enabled("WhenGuards", KotlinVersion::V2_5),
            "{args:?}"
        );
    }
    let last =
        KotlinFeatures::from_compiler_args(&["-XXLanguage:-WhenGuards", "-XXLanguage:+WhenGuards"]);
    assert!(last.enabled("WhenGuards", KotlinVersion::V2_1));
}

#[test]
fn the_intrinsic_const_evaluation_flag_opts_in() {
    let features = KotlinFeatures::from_compiler_args(&["-Xintrinsic-const-evaluation"]);
    assert!(features.enabled("IntrinsicConstEvaluation", KotlinVersion::V2_4));
}

/// An opt-in flag enables its feature below the release that makes it
/// stable; `-progressive` enables no language feature.
#[test]
fn opt_in_flags_enable_language_features_early() {
    let at_2_1 = KotlinVersion::new(2, 1);
    let guards = KotlinFeatures::from_compiler_args(&["-Xwhen-guards"]);
    assert!(guards.enabled("WhenGuards", at_2_1));
    assert!(guards.explicitly_enabled("WhenGuards"));
    assert!(!KotlinFeatures::default().enabled("WhenGuards", at_2_1));
    assert!(KotlinFeatures::default().enabled("WhenGuards", KotlinVersion::V2_2));
    let progressive = KotlinFeatures::from_compiler_args(&["-progressive"]);
    assert!(!progressive.enabled("WhenGuards", at_2_1));
    let named = KotlinFeatures::from_compiler_args(&["-XXLanguage:+ContextParameters"]);
    assert!(named.enabled("ContextParameters", at_2_1));
    let receivers = KotlinFeatures::from_compiler_args(&["-Xcontext-receivers"]);
    assert!(receivers.explicitly_enabled("ContextReceivers"));
    assert!(!receivers.enabled("ContextParameters", at_2_1));
    assert!(!KotlinFeatures::default().enabled("IntrinsicConstEvaluation", KotlinVersion::V2_4));
    assert!(KotlinFeatures::default().enabled("IntrinsicConstEvaluation", KotlinVersion::V2_5));
    let intrinsic = KotlinFeatures::from_compiler_args(&["-XXLanguage:+IntrinsicConstEvaluation"]);
    assert!(intrinsic.enabled("IntrinsicConstEvaluation", KotlinVersion::V2_4));
    let disabled = KotlinFeatures::from_compiler_args(&["-XXLanguage:-IntrinsicConstEvaluation"]);
    assert!(!disabled.enabled("IntrinsicConstEvaluation", KotlinVersion::V2_5));
}

#[test]
fn explicit_backing_fields_and_name_based_destructuring_flags() {
    assert!(!KotlinFeatures::default().enabled("ExplicitBackingFields", KotlinVersion::V2_3));
    assert!(KotlinFeatures::default().enabled("ExplicitBackingFields", KotlinVersion::V2_4));
    let ebf = KotlinFeatures::from_compiler_args(&["-Xexplicit-backing-fields"]);
    assert!(ebf.enabled("ExplicitBackingFields", KotlinVersion::V2_3));
    assert!(ebf.explicitly_enabled("ExplicitBackingFields"));

    assert!(!KotlinFeatures::default().enabled("NameBasedDestructuring", KotlinVersion::V2_4));
    assert!(KotlinFeatures::default().enabled("NameBasedDestructuring", KotlinVersion::V2_5));
    for flag in [
        "-Xname-based-destructuring=only-syntax",
        "-Xname-based-destructuring=name-mismatch",
        "-Xname-based-destructuring=complete",
        "-XXLanguage:+NameBasedDestructuring",
    ] {
        let features = KotlinFeatures::from_compiler_args(&[flag]);
        assert!(
            features.enabled("NameBasedDestructuring", KotlinVersion::V2_4),
            "{flag}"
        );
        assert!(
            features.explicitly_enabled("NameBasedDestructuring"),
            "{flag}"
        );
    }
    let invalid = KotlinFeatures::from_compiler_args(&["-Xname-based-destructuring=unknown"]);
    assert!(!invalid.enabled("NameBasedDestructuring", KotlinVersion::V2_4));
    let missing = KotlinFeatures::from_compiler_args(&["-Xname-based-destructuring"]);
    assert!(!missing.enabled("NameBasedDestructuring", KotlinVersion::V2_4));
    let disabled = KotlinFeatures::from_compiler_args(&["-XXLanguage:-NameBasedDestructuring"]);
    assert!(!disabled.enabled("NameBasedDestructuring", KotlinVersion::V2_5));
}

/// The versions and the flags of kotlinc's own `LanguageFeature` table.
#[test]
fn each_opt_in_flag_enables_its_own_feature_alone() {
    use KotlinVersion as V;
    for (flag, name, since) in [
        ("-Xwhen-guards", "WhenGuards", Some(V::V2_2)),
        (
            "-Xmulti-dollar-interpolation",
            "MultiDollarInterpolation",
            Some(V::V2_2),
        ),
        (
            "-Xnon-local-break-continue",
            "BreakContinueInInlineLambdas",
            Some(V::V2_2),
        ),
        (
            "-Xdata-flow-based-exhaustiveness",
            "DataFlowBasedExhaustiveness",
            Some(V::V2_3),
        ),
        ("-Xnested-type-aliases", "NestedTypeAliases", Some(V::V2_3)),
        ("-Xcontext-parameters", "ContextParameters", Some(V::V2_4)),
        (
            "-Xexplicit-backing-fields",
            "ExplicitBackingFields",
            Some(V::V2_4),
        ),
        (
            "-Xname-based-destructuring",
            "NameBasedDestructuring",
            Some(V::V2_5),
        ),
        (
            "-Xintrinsic-const-evaluation",
            "IntrinsicConstEvaluation",
            Some(V::V2_5),
        ),
        ("-Xcontext-receivers", "ContextReceivers", None),
        ("-Xlocal-type-aliases", "LocalTypeAliases", None),
        ("-Xcollection-literals", "CollectionLiterals", None),
        (
            "-Xcontext-sensitive-resolution",
            "ContextSensitiveResolutionUsingExpectedType",
            None,
        ),
    ] {
        let feature = KOTLIN_FEATURES
            .iter()
            .find(|f| f.opt_in_flag == Some(flag))
            .unwrap();
        assert_eq!((feature.name, feature.since), (name, since), "{flag}");
        let features = if name == "NameBasedDestructuring" {
            KotlinFeatures::from_compiler_args(&[flag, "complete"])
        } else {
            KotlinFeatures::from_compiler_args(&[flag])
        };
        for other in KOTLIN_FEATURES {
            assert_eq!(
                features.explicitly_enabled(other.name),
                other.name == name,
                "{flag} and {}",
                other.name
            );
        }
    }
    for flag in [
        "",
        "-Xwhen-guard",
        "-Xwhen-guards=false",
        "Xwhen-guards",
        "-Xname-based-destructuring=",
        "WhenGuards",
    ] {
        assert_eq!(
            KotlinFeatures::from_compiler_args(&[flag]),
            KotlinFeatures::default(),
            "{flag:?}"
        );
    }
}

/// A feature holds from the version of its row on, and one without a version
/// at none.
#[test]
fn a_feature_is_on_by_default_from_its_version() {
    let versions = (0..=5).map(|minor| KotlinVersion::new(2, minor));
    for version in versions {
        for feature in KOTLIN_FEATURES {
            let expected = feature.since.is_some_and(|since| version >= since);
            let enabled = |features: KotlinFeatures| features.enabled(feature.name, version);
            let default = KotlinFeatures::default();
            assert_eq!(enabled(default), expected, "{} {version}", feature.name);
            assert!(enabled(default.with(feature.name, true)));
            assert!(!enabled(default.with(feature.name, false)));
            let back = default.with(feature.name, false).with(feature.name, true);
            assert_eq!(back, default.with(feature.name, true));
        }
    }
}

/// `-progressive` turns on each released bug fix and nothing else.
#[test]
fn progressive_turns_on_the_released_bug_fixes() {
    let features = KotlinFeatures::from_compiler_args(&["-progressive"]);
    let on: Vec<_> = KOTLIN_FEATURES
        .iter()
        .map(|feature| feature.name)
        .filter(|name| features.explicitly_enabled(name))
        .collect();
    assert_eq!(
        on,
        [
            "UnstableSmartcastOnDelegatedProperties",
            "ProhibitReturningIncorrectNullabilityValuesFromSamConstructorLambdaOfJdkInterfaces",
            "ProhibitNothingAsCatchParameter",
            "ForbidGetSetValueWithTooManyParameters",
            "ForbidOperatorEqualsInEnumEntriesAndAnonymousObjects",
        ]
    );
    let off = KotlinFeatures::from_compiler_args(&[
        "-XXLanguage:-ProhibitNothingAsCatchParameter",
        "-progressive",
    ]);
    assert!(!off.enabled("ProhibitNothingAsCatchParameter", KotlinVersion::LATEST));
}

/// A switch needs its sign and the whole name.
#[test]
fn a_malformed_switch_changes_nothing() {
    for argument in [
        "-XXLanguage:WhenGuards",
        "-XXLanguage:",
        "-XXLanguage:+",
        "-XXLanguage:-",
        "-XXLanguage:+ WhenGuards",
        "-XXLanguage:+whenGuards",
        "-XXLanguage=+WhenGuards",
        "-XXLanguage:+WhenGuards=true",
        "-XXLanguage:-WhenGuards=false",
        "-XXLanguage:+WhenGuards,-ContextParameters",
        "-XLanguage:+WhenGuards",
    ] {
        assert_eq!(
            KotlinFeatures::from_compiler_args(&[argument]),
            KotlinFeatures::default(),
            "{argument}"
        );
    }
}

#[test]
fn a_split_feature_switch_consumes_its_signed_value() {
    let version = KotlinVersion::V2_1;
    let on = KotlinFeatures::from_compiler_args(&["-XXLanguage", "+WhenGuards"]);
    assert!(on.enabled("WhenGuards", version));
    let off = KotlinFeatures::from_compiler_args(&[
        "-XXLanguage:+WhenGuards",
        "-XXLanguage",
        "-WhenGuards",
    ]);
    assert!(!off.enabled("WhenGuards", KotlinVersion::LATEST));
    let malformed = KotlinFeatures::from_compiler_args(&[
        "-XXLanguage",
        "-progressive",
        "-XXLanguage:+WhenGuards",
        "-XXLanguage:-WhenGuards=garbage",
    ]);
    assert!(malformed.enabled("WhenGuards", version));
    assert!(!malformed.enabled("ProhibitNothingAsCatchParameter", KotlinVersion::V2_0));
}

/// The name of a feature that the table lacks is on at no version.
#[test]
fn a_feature_without_a_row_is_never_on() {
    let features = KotlinFeatures::default().with("NoSuchFeature", true);
    assert_eq!(features, KotlinFeatures::default());
    assert!(!features.enabled("NoSuchFeature", KotlinVersion::LATEST));
    assert!(!features.explicitly_enabled("NoSuchFeature"));
    assert!(!features.enabled("whenGuards", KotlinVersion::LATEST));
    for (index, feature) in KOTLIN_FEATURES.iter().enumerate() {
        let found = KOTLIN_FEATURES.iter().position(|f| f.name == feature.name);
        assert_eq!(found, Some(index), "{} has one row", feature.name);
    }
}

/// kotlinc's boolean arguments take `=true` and `=false`, and the last
/// occurrence counts.
#[test]
fn progressive_is_a_switch_whose_last_setting_counts() {
    const FIX: &str = "ProhibitNothingAsCatchParameter";
    for (arguments, on) in [
        (&["-progressive=true"][..], true),
        (&["-progressive=false"], false),
        (&["-progressive", "-progressive=false"], false),
        (&["-progressive=false", "-progressive"], true),
        (&["-progressive=false", "-progressive=true"], true),
        (&["-progressive=invalid"], false),
        (&["-progressive", "-progressive=invalid"], true),
        // The next word is no value of a switch.
        (&["-progressive", "false"], true),
        (&["-progressives"], false),
    ] {
        let features = KotlinFeatures::from_compiler_args(arguments);
        assert_eq!(
            features.enabled(FIX, KotlinVersion::V2_0),
            on,
            "{arguments:?}"
        );
    }
}

#[test]
fn an_opt_in_flag_is_a_switch_whose_last_setting_counts() {
    for (arguments, on) in [
        (&["-Xwhen-guards=true"][..], false),
        (&["-Xwhen-guards=false"], false),
        (&["-Xwhen-guards", "-Xwhen-guards=false"], true),
        (&["-Xwhen-guards=false", "-Xwhen-guards"], true),
        (&["-Xwhen-guards=garbage"], false),
        // The named switch is another setting, which outranks the flag.
        (&["-XXLanguage:+WhenGuards", "-Xwhen-guards=false"], true),
        (&["-Xwhen-guards=false", "-Xnested-type-aliases"], false),
    ] {
        let features = KotlinFeatures::from_compiler_args(arguments);
        assert_eq!(
            features.enabled("WhenGuards", KotlinVersion::V2_1),
            on,
            "{arguments:?}"
        );
    }
    for (arguments, on) in [
        (&["-Xname-based-destructuring", "complete"][..], true),
        (&["-Xname-based-destructuring", "-progressive"], false),
        (
            &[
                "-Xname-based-destructuring=complete",
                "-Xname-based-destructuring=off",
            ],
            true,
        ),
    ] {
        let features = KotlinFeatures::from_compiler_args(arguments);
        assert_eq!(
            features.explicitly_enabled("NameBasedDestructuring"),
            on,
            "{arguments:?}"
        );
    }
}

/// The value of another argument and a source path turn nothing on.
#[test]
fn a_word_that_is_no_argument_turns_no_feature_on() {
    for arguments in [
        &["-module-name", "-progressive"][..],
        &["-d", "-Xwhen-guards"],
        &["-Xplugin", "-XXLanguage:+WhenGuards"],
        &["--", "-progressive", "-Xwhen-guards"],
        &["src/A.kt", "--", "-XXLanguage:+WhenGuards"],
    ] {
        assert_eq!(
            KotlinFeatures::from_compiler_args(arguments),
            KotlinFeatures::default(),
            "{arguments:?}"
        );
    }
}
