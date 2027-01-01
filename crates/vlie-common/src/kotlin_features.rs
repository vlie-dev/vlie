// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin language features Vlie's checks depend on, and the set of
//! them a compilation turns on or off by name or by opt-in flag.

use crate::KotlinVersion;

/// Whether kotlinc's `-progressive` mode turns a [`KotlinFeature`] on early,
/// as the `enabledInProgressiveMode` of its `LanguageFeature` says.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum KotlinFeatureKind {
    /// A bug fix, which `-progressive` enables before its release.
    BugFix,
    /// A language feature, or a change of behavior kotlinc keeps out of
    /// `-progressive`, which only its own opt-in enables before its release.
    Language,
}

/// One Kotlin language feature a check depends on.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct KotlinFeature {
    /// The feature's `LanguageFeature` name, as `-XXLanguage:+Name` spells
    /// it.
    pub name: &'static str,
    /// The language version that turns it on by default, or `None` while no
    /// released language version does.
    pub since: Option<KotlinVersion>,
    /// Whether it is a bug fix or a language feature.
    pub kind: KotlinFeatureKind,
    /// The `-X` flag kotlinc accepts as an opt-in to it, if it has one.
    pub opt_in_flag: Option<&'static str>,
}

/// The Kotlin language features a descriptor's level (REQ-3418) or a
/// version gate depends on. A feature nothing Vlie reports depends on has
/// no entry.
pub const KOTLIN_FEATURES: &[KotlinFeature] = &[
    KotlinFeature {
        name: "ForbidParenthesizedLhsInAssignments",
        since: None,
        kind: KotlinFeatureKind::BugFix,
        opt_in_flag: None,
    },
    KotlinFeature {
        name: "WhenGuards",
        since: Some(KotlinVersion::V2_2),
        kind: KotlinFeatureKind::Language,
        opt_in_flag: Some("-Xwhen-guards"),
    },
    KotlinFeature {
        name: "DataFlowBasedExhaustiveness",
        since: Some(KotlinVersion::V2_3),
        kind: KotlinFeatureKind::Language,
        opt_in_flag: Some("-Xdata-flow-based-exhaustiveness"),
    },
    KotlinFeature {
        name: "NestedTypeAliases",
        since: Some(KotlinVersion::V2_3),
        kind: KotlinFeatureKind::Language,
        opt_in_flag: Some("-Xnested-type-aliases"),
    },
    KotlinFeature {
        name: "ContextParameters",
        since: Some(KotlinVersion::V2_4),
        kind: KotlinFeatureKind::Language,
        opt_in_flag: Some("-Xcontext-parameters"),
    },
    KotlinFeature {
        name: "MultiDollarInterpolation",
        since: Some(KotlinVersion::V2_2),
        kind: KotlinFeatureKind::Language,
        opt_in_flag: Some("-Xmulti-dollar-interpolation"),
    },
    KotlinFeature {
        name: "ContextReceivers",
        since: None,
        kind: KotlinFeatureKind::Language,
        opt_in_flag: Some("-Xcontext-receivers"),
    },
    KotlinFeature {
        name: "BreakContinueInInlineLambdas",
        since: Some(KotlinVersion::V2_2),
        kind: KotlinFeatureKind::Language,
        opt_in_flag: Some("-Xnon-local-break-continue"),
    },
    // LanguageFeature.UnstableSmartcastOnDelegatedProperties (KT-57417):
    // before 2.3 kotlinc only warns about such a smart cast.
    KotlinFeature {
        name: "UnstableSmartcastOnDelegatedProperties",
        since: Some(KotlinVersion::V2_3),
        kind: KotlinFeatureKind::BugFix,
        opt_in_flag: None,
    },
    // LanguageFeature.ExplicitBackingFields (sinceVersion = KOTLIN_2_4, KT-14663);
    // kotlinc opt-in flag `-Xexplicit-backing-fields`.
    KotlinFeature {
        name: "ExplicitBackingFields",
        since: Some(KotlinVersion::V2_4),
        kind: KotlinFeatureKind::Language,
        opt_in_flag: Some("-Xexplicit-backing-fields"),
    },
    // LanguageFeature.NameBasedDestructuring (sinceVersion = KOTLIN_2_5, KT-19627);
    // kotlinc opt-in flag `-Xname-based-destructuring=only-syntax|name-mismatch|complete`.
    KotlinFeature {
        name: "NameBasedDestructuring",
        since: Some(KotlinVersion::V2_5),
        kind: KotlinFeatureKind::Language,
        opt_in_flag: Some("-Xname-based-destructuring"),
    },
    KotlinFeature {
        name: "LocalTypeAliases",
        since: None,
        kind: KotlinFeatureKind::Language,
        opt_in_flag: Some("-Xlocal-type-aliases"),
    },
    KotlinFeature {
        name: "CollectionLiterals",
        since: None,
        kind: KotlinFeatureKind::Language,
        opt_in_flag: Some("-Xcollection-literals"),
    },
    KotlinFeature {
        name: "ContractSyntaxV2",
        since: None,
        kind: KotlinFeatureKind::Language,
        opt_in_flag: None,
    },
    KotlinFeature {
        name: "DontMakeExplicitNullableJavaTypeArgumentsFlexible",
        since: Some(KotlinVersion::V2_4),
        kind: KotlinFeatureKind::Language,
        opt_in_flag: None,
    },
    KotlinFeature {
        name: "ProhibitReturningIncorrectNullabilityValuesFromSamConstructorLambdaOfJdkInterfaces",
        since: Some(KotlinVersion::V2_1),
        kind: KotlinFeatureKind::BugFix,
        opt_in_flag: None,
    },
    // LanguageFeature.ProhibitNothingAsCatchParameter (sinceVersion = KOTLIN_2_1).
    KotlinFeature {
        name: "ProhibitNothingAsCatchParameter",
        since: Some(KotlinVersion::V2_1),
        kind: KotlinFeatureKind::BugFix,
        opt_in_flag: None,
    },
    KotlinFeature {
        name: "IntrinsicConstEvaluation",
        since: Some(KotlinVersion::V2_5),
        kind: KotlinFeatureKind::Language,
        opt_in_flag: Some("-Xintrinsic-const-evaluation"),
    },
    KotlinFeature {
        name: "AllowReturnInExpressionBodyWithExplicitType",
        since: Some(KotlinVersion::V2_3),
        kind: KotlinFeatureKind::Language,
        opt_in_flag: None,
    },
    KotlinFeature {
        name: "ForbidReturnInExpressionBodyWithoutExplicitTypeEdgeCases",
        since: Some(KotlinVersion::V2_5),
        kind: KotlinFeatureKind::Language,
        opt_in_flag: None,
    },
    KotlinFeature {
        name: "ContextSensitiveResolutionUsingExpectedType",
        since: None,
        kind: KotlinFeatureKind::Language,
        opt_in_flag: Some("-Xcontext-sensitive-resolution"),
    },
    KotlinFeature {
        name: "ForbidGetSetValueWithTooManyParameters",
        since: Some(KotlinVersion::V2_4),
        kind: KotlinFeatureKind::BugFix,
        opt_in_flag: None,
    },
    KotlinFeature {
        name: "ForbidOperatorEqualsInEnumEntriesAndAnonymousObjects",
        since: Some(KotlinVersion::V2_5),
        kind: KotlinFeatureKind::BugFix,
        opt_in_flag: None,
    },
];

const _: () = assert!(KOTLIN_FEATURES.len() <= u64::BITS as usize);

/// The [`KOTLIN_FEATURES`] entry named `name`.
pub fn kotlin_feature(name: &str) -> Option<&'static KotlinFeature> {
    KOTLIN_FEATURES.iter().find(|f| f.name == name)
}

/// Whether kotlinc's arguments `args` carry `-Wextra`, which turns on the
/// warnings kotlinc reports only under it (the liveness warnings of
/// `DiagnosticKind::kotlinc_extra_warning`).
pub fn kotlinc_extra_warnings<S: AsRef<str>>(args: &[S]) -> bool {
    args.iter().any(|arg| arg.as_ref() == "-Wextra")
}

/// Whether kotlinc's arguments `args` carry `-Xuse-fir-experimental-checkers`,
/// which turns on the experimental checkers, the ones behind
/// `DiagnosticKind::kotlinc_experimental_checker`.
pub fn kotlinc_experimental_checkers<S: AsRef<str>>(args: &[S]) -> bool {
    args.iter()
        .any(|arg| arg.as_ref() == "-Xuse-fir-experimental-checkers")
}

/// The Kotlin language features a compilation turns on or off: by name, as
/// kotlinc's `-XXLanguage:+Feature` and `-XXLanguage:-Feature` do, or by an
/// opt-in flag such as `-Xwhen-guards`, for the features of
/// [`KOTLIN_FEATURES`].
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct KotlinFeatures {
    /// The features turned on, one bit per [`KOTLIN_FEATURES`] entry.
    on: u64,
    /// The features turned off, one bit per [`KOTLIN_FEATURES`] entry.
    off: u64,
}

impl KotlinFeatures {
    /// The features kotlinc's arguments `args` turn on or off, as kotlinc
    /// reads them: a switch that names a feature beats `-progressive` and the
    /// feature's opt-in flag wherever they stand, and the last such switch
    /// wins. An argument naming a feature no check depends on changes
    /// nothing.
    pub fn from_compiler_args<S: AsRef<str>>(args: &[S]) -> Self {
        // Progressive mode opts into versioned bug fixes early. A feature
        // without a release version still requires an explicit switch.
        let mut features = Self::default();
        if args.iter().any(|arg| arg.as_ref() == "-progressive") {
            for f in KOTLIN_FEATURES {
                if f.kind == KotlinFeatureKind::BugFix && f.since.is_some() {
                    features = features.with(f.name, true);
                }
            }
        }
        for f in args.iter().filter_map(|arg| Self::opt_in(arg.as_ref())) {
            features = features.with(f.name, true);
        }
        for setting in args
            .iter()
            .filter_map(|arg| arg.as_ref().strip_prefix("-XXLanguage:"))
        {
            if let Some(name) = setting.strip_prefix('+') {
                features = features.with(name, true);
            } else if let Some(name) = setting.strip_prefix('-') {
                features = features.with(name, false);
            }
        }
        features
    }

    /// The feature the kotlinc opt-in flag `arg` enables, if it is one.
    pub fn opt_in(arg: &str) -> Option<&'static KotlinFeature> {
        if let Some(mode) = arg.strip_prefix("-Xname-based-destructuring=") {
            return matches!(mode, "only-syntax" | "name-mismatch" | "complete")
                .then(|| kotlin_feature("NameBasedDestructuring"))
                .flatten();
        }
        KOTLIN_FEATURES.iter().find(|f| f.opt_in_flag == Some(arg))
    }

    /// These features with `feature` turned on or off; unchanged when no
    /// check depends on `feature`.
    pub fn with(self, feature: &str, on: bool) -> Self {
        let Some(index) = KOTLIN_FEATURES.iter().position(|f| f.name == feature) else {
            return self;
        };
        let bit = 1u64 << index;
        if on {
            Self {
                on: self.on | bit,
                off: self.off & !bit,
            }
        } else {
            Self {
                on: self.on & !bit,
                off: self.off | bit,
            }
        }
    }

    /// Whether `feature` is turned on by name or by its opt-in flag.
    pub fn explicitly_enabled(self, feature: &str) -> bool {
        KOTLIN_FEATURES
            .iter()
            .position(|f| f.name == feature)
            .is_some_and(|index| self.on & (1u64 << index) != 0)
    }

    /// Whether `feature` is enabled for code at the language version
    /// `language`: turned on by name or opt-in, or on by default from a
    /// version at most `language` and not turned off by name.
    pub fn enabled(self, feature: &str, language: KotlinVersion) -> bool {
        let Some(index) = KOTLIN_FEATURES.iter().position(|f| f.name == feature) else {
            return false;
        };
        let bit = 1u64 << index;
        if self.on & bit != 0 {
            return true;
        }
        self.off & bit == 0
            && KOTLIN_FEATURES[index]
                .since
                .is_some_and(|since| language >= since)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiler_arguments_turn_kotlin_features_on_and_off() {
        let feature = "ForbidParenthesizedLhsInAssignments";
        let on = KotlinFeatures::from_compiler_args(&[
            "-XXLanguage:+ForbidParenthesizedLhsInAssignments",
        ]);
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
        let last = KotlinFeatures::from_compiler_args(&[
            "-XXLanguage:-WhenGuards",
            "-XXLanguage:+WhenGuards",
        ]);
        assert!(last.enabled("WhenGuards", KotlinVersion::V2_1));
    }

    #[test]
    fn the_intrinsic_const_evaluation_flag_opts_in() {
        let features = KotlinFeatures::from_compiler_args(&["-Xintrinsic-const-evaluation"]);
        assert!(features.enabled("IntrinsicConstEvaluation", KotlinVersion::V2_4));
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
        assert!(
            !KotlinFeatures::default().enabled("IntrinsicConstEvaluation", KotlinVersion::V2_4)
        );
        assert!(KotlinFeatures::default().enabled("IntrinsicConstEvaluation", KotlinVersion::V2_5));
        let intrinsic =
            KotlinFeatures::from_compiler_args(&["-XXLanguage:+IntrinsicConstEvaluation"]);
        assert!(intrinsic.enabled("IntrinsicConstEvaluation", KotlinVersion::V2_4));
        let disabled =
            KotlinFeatures::from_compiler_args(&["-XXLanguage:-IntrinsicConstEvaluation"]);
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
}
