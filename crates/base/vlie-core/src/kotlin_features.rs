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
    // LanguageFeature.AllowReifiedTypeInCatchClause (sinceVersion = KOTLIN_2_4).
    KotlinFeature {
        name: "AllowReifiedTypeInCatchClause",
        since: Some(KotlinVersion::V2_4),
        kind: KotlinFeatureKind::Language,
        opt_in_flag: None,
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
