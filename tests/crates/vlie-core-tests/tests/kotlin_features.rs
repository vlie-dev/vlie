// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use vlie_core::{
    KotlinFeatures, KotlinVersion, kotlinc_experimental_checkers, kotlinc_extra_warnings,
};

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

/// The feature has no opt-in flag, so its version or its name turns it on.
#[test]
fn a_reified_catch_parameter_comes_with_its_version_or_its_name() {
    let feature = "AllowReifiedTypeInCatchClause";
    let enabled =
        |args: &[&str], version| KotlinFeatures::from_compiler_args(args).enabled(feature, version);
    let sides = [KotlinVersion::V2_3, KotlinVersion::V2_4];
    for (args, expected) in [
        (&[][..], [false, true]),
        (&["-progressive"], [false, true]),
        (
            &["-XXLanguage:+AllowReifiedTypeInCatchClause"],
            [true, true],
        ),
        (
            &["-XXLanguage:-AllowReifiedTypeInCatchClause"],
            [false, false],
        ),
    ] {
        assert_eq!(
            sides.map(|version| enabled(args, version)),
            expected,
            "{args:?}"
        );
    }
}

/// `-Wextra` is the whole argument, as kotlinc reads it.
#[test]
fn wextra_is_read_from_the_arguments() {
    assert!(kotlinc_extra_warnings(&["-progressive", "-Wextra"]));
    assert!(!kotlinc_extra_warnings(&["-Xwextra", "-Wextra=1"]));
    assert!(!kotlinc_extra_warnings::<&str>(&[]));
    assert!(kotlinc_experimental_checkers(&[
        "-Xuse-fir-experimental-checkers"
    ]));
    assert!(!kotlinc_experimental_checkers(&["-Wextra"]));
    assert!(!kotlinc_extra_warnings(&[
        "-Xuse-fir-experimental-checkers"
    ]));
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
        "-Xname-based-destructuring",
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
    let disabled = KotlinFeatures::from_compiler_args(&["-XXLanguage:-NameBasedDestructuring"]);
    assert!(!disabled.enabled("NameBasedDestructuring", KotlinVersion::V2_5));
}
