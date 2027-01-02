// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use vlie_diagnostics::*;

/// Dedicated language-level codes and the generic feature gate remain stable.
#[test]
fn each_java_feature_has_its_language_level_diagnostic() {
    use DiagnosticKind as K;
    use vlie_core::{JAVA_FEATURES, JavaFeature as F};

    let dedicated = [
        (F::SwitchExpressions, K::JSwitchExpressionBelowMinVersion),
        (F::TextBlocks, K::JTextBlockBelowMinVersion),
        (
            F::PatternMatchingInstanceof,
            K::JPatternMatchingInstanceofBelowMinVersion,
        ),
        (F::Records, K::JRecordBelowMinVersion),
        (F::SealedClasses, K::JSealedClassBelowMinVersion),
        (
            F::PatternMatchingSwitch,
            K::JPatternMatchingSwitchBelowMinVersion,
        ),
        (F::RecordPatterns, K::JRecordPatternsBelowMinVersion),
        (F::UnnamedVariables, K::JUnderscoreAsIdentifier),
        (F::ModuleImports, K::JModuleImportsBelowMinVersion),
        (F::CompactSourceFiles, K::JCompactSourceFileBelowMinVersion),
        (F::PrimitivePatterns, K::JPrimitivePatternsUnsupported),
    ];
    for row in JAVA_FEATURES {
        let expected = dedicated
            .iter()
            .find(|(feature, _)| *feature == row.feature)
            .map_or(K::JFeatureBelowMinVersion, |(_, kind)| *kind);
        assert_eq!(
            java_feature_code(row.feature),
            expected,
            "{:?}",
            row.feature
        );
    }
}

#[test]
fn default_severity_is_error_for_most_codes() {
    assert_eq!(
        DiagnosticKind::JUnexpectedChar.default_severity(),
        Severity::Error
    );
    assert_eq!(
        DiagnosticKind::UnresolvedImport.default_severity(),
        Severity::Error
    );
}

#[test]
fn liveness_warnings_preserve_the_compiler_keys_and_require_opt_in() {
    use DiagnosticKind::*;

    for (kind, code, counterpart) in [
        (UnusedLocalVariable, "J50002", Counterpart::VlieOnly),
        (DeadStore, "J50003", Counterpart::VlieOnly),
        (
            KUnreachableCode,
            "K20003",
            Counterpart::Kotlinc(&["UNREACHABLE_CODE"]),
        ),
        (
            KUnusedVariable,
            "K29001",
            Counterpart::Kotlinc(&["UNUSED_VARIABLE"]),
        ),
        (
            KVariableNeverRead,
            "K29002",
            Counterpart::Kotlinc(&["VARIABLE_NEVER_READ"]),
        ),
        (
            KAssignedValueIsNeverRead,
            "K29003",
            Counterpart::Kotlinc(&["ASSIGNED_VALUE_IS_NEVER_READ"]),
        ),
        (
            KVariableInitializerIsRedundant,
            "K29004",
            Counterpart::Kotlinc(&["VARIABLE_INITIALIZER_IS_REDUNDANT"]),
        ),
        (
            KRedundantReturnUnitType,
            "K29005",
            Counterpart::Kotlinc(&["REDUNDANT_RETURN_UNIT_TYPE"]),
        ),
        (
            KRedundantSetterParameterType,
            "K29006",
            Counterpart::Kotlinc(&["REDUNDANT_SETTER_PARAMETER_TYPE"]),
        ),
    ] {
        assert_eq!(kind.code(), code);
        assert_eq!(kind.counterpart(), counterpart, "{code}");
        assert_eq!(kind.default_severity(), Severity::Warning, "{code}");
        assert_eq!(kind.tag(), Some(DiagnosticTag::Unnecessary), "{code}");
        assert!(kind.configurable() && !kind.enabled_by_default(), "{code}");
        assert_eq!(
            kind.kotlinc_extra_warning(),
            code.starts_with('K'),
            "{code}"
        );
    }
}

#[test]
fn kotlin_literal_warnings_keep_their_compiler_keys_and_defaults() {
    use DiagnosticKind::*;

    for (kind, code, counterpart, on_by_default) in [
        (
            KDivisionByZero,
            "K32001",
            Counterpart::Kotlinc(&["DIVISION_BY_ZERO"]),
            true,
        ),
        (
            KEmptyRange,
            "K32002",
            Counterpart::Kotlinc(&["EMPTY_RANGE"]),
            false,
        ),
        (
            KTrimMarginBlankPrefix,
            "K32003",
            Counterpart::Kotlinc(&["TRIM_MARGIN_BLANK_PREFIX"]),
            true,
        ),
    ] {
        assert_eq!(kind.code(), code);
        assert_eq!(kind.counterpart(), counterpart, "{code}");
        assert_eq!(kind.default_severity(), Severity::Warning, "{code}");
        assert_eq!(kind.category(), Category::SuspiciousConstructWarnings);
        assert!(kind.configurable(), "{code}");
        assert_eq!(kind.enabled_by_default(), on_by_default, "{code}");
        // `-Wextra` turns on none of them, and the flag kotlinc's experimental
        // checkers need turns on the row they alone report.
        assert!(!kind.kotlinc_extra_warning(), "{code}");
        assert_eq!(
            kind.kotlinc_experimental_checker(),
            !on_by_default,
            "{code}"
        );
    }
}

#[test]
fn kotlin_warnings_keep_their_language_and_sequence() {
    assert_eq!(DiagnosticKind::KNullableTypeMultiple.code(), "K12012");
    assert_eq!(
        DiagnosticKind::KNullableTypeMultiple.default_severity(),
        Severity::Warning
    );
    for (kind, code, counterpart) in [
        (
            DiagnosticKind::KTypeMismatchBasedOnJavaAnnotations,
            "K12013",
            "TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS",
        ),
        (
            DiagnosticKind::KReceiverNullabilityMismatchBasedOnJavaAnnotations,
            "K12014",
            "RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS",
        ),
        (
            DiagnosticKind::KReceiverMutabilityMismatchBasedOnJavaAnnotations,
            "K12015",
            "RECEIVER_MUTABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS",
        ),
        (
            DiagnosticKind::KNullabilityMismatchBasedOnExplicitTypeArgumentsForJava,
            "K12016",
            "NULLABILITY_MISMATCH_BASED_ON_EXPLICIT_TYPE_ARGUMENTS_FOR_JAVA",
        ),
        (
            DiagnosticKind::KTypeMismatchWhenFlexibilityChanges,
            "K12017",
            "TYPE_MISMATCH_WHEN_FLEXIBILITY_CHANGES",
        ),
    ] {
        assert_eq!(kind.code(), code);
        assert_eq!(kind.default_severity(), Severity::Warning, "{code}");
        assert_eq!(kind.category(), Category::Nullability, "{code}");
        assert!(kind.configurable(), "{code}");
        assert!(kind.enabled_by_default(), "{code}");
        assert!(
            kind.suppressed_by_kotlinc_or_code(counterpart, Severity::Warning),
            "{code} should suppress by {counterpart}"
        );
        assert!(
            kind.suppressed_by_kotlinc_or_code(code, Severity::Warning),
            "{code} should suppress by code"
        );
    }
    assert_eq!(DiagnosticKind::KDuplicateLabel.code(), "K19008");
    assert_eq!(
        DiagnosticKind::KDuplicateLabel.default_severity(),
        Severity::Warning
    );
}

/// REQ-3425: a diagnostic the compiler doesn't report as an error can be
/// silenced, and a compiler error can't.
#[test]
fn only_compiler_errors_are_fixed() {
    assert!(!DiagnosticKind::TypeMismatch.configurable());
    assert!(DiagnosticKind::KPlatformTypeCoercion.configurable());
    assert!(DiagnosticKind::KNullableTypeMultiple.configurable());
}

/// REQ-3418: a level may depend on a language feature of the file.
#[test]
fn level_rule_follows_the_language_feature() {
    let rule = LevelRule::Gated {
        feature: "ProhibitSomething",
        before: Severity::Warning,
        after: Severity::Error,
    };
    assert_eq!(rule.resolve(|f| f == "ProhibitSomething"), Severity::Error);
    assert_eq!(rule.resolve(|_| false), Severity::Warning);
    assert_eq!(
        LevelRule::Fixed(Severity::Hint).resolve(|_| true),
        Severity::Hint
    );
}

/// REQ-3424: the four levels are the Language Server Protocol's.
#[test]
fn levels_are_error_warning_information_hint() {
    assert!(Severity::Error < Severity::Warning);
    assert!(Severity::Warning < Severity::Information);
    assert!(Severity::Information < Severity::Hint);
}

/// ADR-0394: javac 25 reports these lint categories with no `-Xlint` option,
/// and Vlie gives `always` to a warning key javac prints with no category.
/// `Lint`'s constructor turns on all but `options` with no `-Xlint`; javac's
/// `Arguments.validate` and `Modules` report the `options` warnings unless
/// `Options.isLintDisabled` says the category is off. A change to the list
/// is a change to Vlie's default output.
#[test]
fn javac_default_lints_are_javac_25s() {
    let defaults: BTreeSet<_> = DiagnosticKind::ALL
        .iter()
        .filter_map(|kind| kind.javac_lint())
        .chain(["incubating"])
        .filter(|lint| javac_default_lint(lint, vlie_core::JavaVersion::LATEST, false))
        .collect();
    assert_eq!(
        defaults.into_iter().collect::<Vec<_>>(),
        [
            "always",
            "dep-ann",
            "identity",
            "incubating",
            "module",
            "opens",
            "options",
            "preview",
            "removal",
            "requires-transitive-automatic",
            "strictfp",
        ]
    );
}

/// ADR-0394: every Java warning that mirrors a javac warning names the javac
/// lint category that switches it, `always` or `hidden`, and a diagnostic
/// that names one is never an error, because javac's warnings never stop a
/// build (REQ-9200). The exception is a category naming a javac option of
/// its own, such as `-Xdoclint`, under which javac reports errors too.
#[test]
fn java_compiler_warnings_name_a_lint_category_and_are_never_errors() {
    for kind in DiagnosticKind::ALL.iter().copied() {
        let java = kind.code().starts_with('J');
        let mirrors_javac = matches!(kind.counterpart(), Counterpart::Javac(_));
        if java && mirrors_javac && kind.default_severity() == Severity::Warning {
            assert!(
                kind.javac_lint().is_some(),
                "{} is a javac warning with no lint category",
                kind.code()
            );
        }
        if kind.javac_lint().is_some_and(|lint| !lint.starts_with('-')) {
            assert_ne!(
                kind.default_severity(),
                Severity::Error,
                "{} names a javac lint category but is an error",
                kind.code()
            );
        }
    }
}

/// A javac warning javac keeps off with no `-Xlint` option is off with no
/// configuration, and one it reports is on: each descriptor's `default = off`
/// agrees with javac 25's default lint categories. A warning of the `preview`
/// category may still be off, because it arises only with preview on, where
/// javac enables that category only while preview is off.
#[test]
fn enabled_by_default_follows_the_lint_category() {
    for kind in DiagnosticKind::ALL.iter().copied() {
        let Some(lint) = kind.javac_lint() else {
            continue;
        };
        let javac_on = javac_default_lint(lint, vlie_core::JavaVersion::LATEST, false);
        if kind.enabled_by_default() {
            assert!(
                javac_on,
                "{} is on, but javac keeps {lint} off",
                kind.code()
            );
        } else {
            assert!(
                !javac_on || lint == "preview",
                "{} is off, but javac reports {lint}",
                kind.code()
            );
        }
    }
    assert!(!DiagnosticKind::PreviewFeatureUse.enabled_by_default());
    assert!(!DiagnosticKind::PreviewClassFileUse.enabled_by_default());
    assert!(DiagnosticKind::PreviewApiReflectiveUse.enabled_by_default());
}

/// A descriptor marks a javac warning mandatory exactly when javac's
/// `MandatoryWarningHandler` reports its category (`deprecation`, `removal`,
/// `unchecked` and `preview`), or `Check.checkSunAPI` logs it as mandatory.
/// `Check.checkDeprecatedAnnotation` logs the ineffective `@Deprecated`
/// warning, of the `deprecation` category, as an ordinary one.
#[test]
fn mandatory_warnings_follow_javacs_handlers() {
    for kind in DiagnosticKind::ALL.iter().copied() {
        let expected = match kind {
            DiagnosticKind::InternalProprietaryApiUse => true,
            DiagnosticKind::IneffectiveDeprecatedAnnotation => false,
            _ => kind.javac_lint().is_some_and(|lint| {
                matches!(lint, "deprecation" | "removal" | "unchecked" | "preview")
            }),
        };
        assert_eq!(kind.mandatory_javac_warning(), expected, "{}", kind.code());
    }
}

/// Exactly the diagnostics javac reports only under `-Xdoclint` name a doclint
/// group, `syntax` for an error its comment parser reports, `missing` for a
/// warning about a missing comment or tag and `reference` for a tag or a
/// reference that doesn't fit the code.
#[test]
fn doclint_groups_belong_to_doclint_diagnostics() {
    for kind in DiagnosticKind::ALL.iter().copied() {
        let doclint = kind.javac_lint() == Some("-Xdoclint");
        assert_eq!(kind.doclint_group().is_some(), doclint, "{}", kind.code());
        match kind.doclint_group() {
            Some("syntax") => assert_eq!(kind.default_severity(), Severity::Error),
            Some("missing") => assert_eq!(kind.default_severity(), Severity::Warning),
            Some("reference") => {}
            Some(other) => panic!("{} names the unknown doclint group {other}", kind.code()),
            None => {}
        }
    }
}

/// Criterion 4, REQ-3418: `K01066` mirrors kotlinc's
/// `WRAPPED_LHS_IN_ASSIGNMENT`, a warning until the file enables
/// `ForbidParenthesizedLhsInAssignments` and an error once it does.
#[test]
fn a_feature_gated_level_follows_the_files_features() {
    let kind = DiagnosticKind::KWrappedLhsInAssignment;
    assert_eq!(
        kind.level_rule(),
        LevelRule::Gated {
            feature: "ForbidParenthesizedLhsInAssignments",
            before: Severity::Warning,
            after: Severity::Error,
        }
    );
    assert_eq!(kind.default_severity(), Severity::Warning);
    assert_eq!(kind.level(|_| false), Severity::Warning);
    assert_eq!(
        kind.level(|f| f == "ForbidParenthesizedLhsInAssignments"),
        Severity::Error
    );
    assert_eq!(kind.level(|f| f == "SomethingElse"), Severity::Warning);
}

/// A feature-gated descriptor names a Kotlin feature the project model can
/// turn on, so a file's arguments can reach its level, and only a Kotlin
/// descriptor depends on a Kotlin feature.
#[test]
fn every_gated_level_names_a_known_kotlin_feature() {
    for &kind in DiagnosticKind::ALL {
        if let LevelRule::Gated { feature, .. } = kind.level_rule() {
            assert_eq!(
                kind.language(),
                vlie_core::Language::Kotlin,
                "{}",
                kind.code()
            );
            assert!(
                vlie_core::KOTLIN_FEATURES
                    .iter()
                    .any(|entry| entry.name == feature),
                "{} depends on {feature}, which KOTLIN_FEATURES doesn't list",
                kind.code()
            );
        }
    }
}

/// REQ-9200: a Kotlin diagnostic that mirrors a kotlinc warning is a warning,
/// because kotlinc's warnings never stop a build.
#[test]
fn kotlin_compiler_warnings_are_warnings() {
    for kind in [
        DiagnosticKind::KOperatorRenamedOnImport,
        DiagnosticKind::KTailRecursionInTry,
    ] {
        assert_eq!(
            kind.default_severity(),
            Severity::Warning,
            "{}",
            kind.code()
        );
        assert!(kind.configurable(), "{}", kind.code());
    }
}

/// REQ-8962 to REQ-8967: the declared-type advice for `Optional` and
/// collections is theme 43 advice with no javac counterpart, and every code
/// is off by default.
#[test]
fn declared_type_advice_is_default_off_theme_43() {
    use DiagnosticKind::*;

    for (kind, code, severity) in [
        (OptionalAsFieldOrParameterType, "J43001", Severity::Warning),
        (ReturnsNullInsteadOfEmpty, "J43002", Severity::Warning),
        (OptionalOfCollection, "J43003", Severity::Warning),
        (NestedOptionalType, "J43004", Severity::Warning),
        (OptionalAsCollectionElement, "J43005", Severity::Warning),
        (MutableStaticFinalCollection, "J43006", Severity::Hint),
    ] {
        assert_eq!(kind.code(), code);
        assert_eq!(kind.category(), Category::CollectionsArraysAndOptionals);
        assert_eq!(kind.counterpart(), Counterpart::VlieOnly);
        assert_eq!(kind.level_rule(), LevelRule::Fixed(severity), "{code}");
        assert!(!kind.enabled_by_default(), "{code}");
        assert!(kind.configurable(), "{code}");
    }
}

/// REQ-8975 to REQ-8980: the library-call advice is theme 54 advice with no
/// javac counterpart, and every code is off by default.
#[test]
fn library_call_advice_is_default_off_theme_54() {
    use DiagnosticKind::*;

    for (kind, code, severity) in [
        (TemporaryObjectOnStringParse, "J54001", Severity::Warning),
        (TemporaryObjectOnToString, "J54002", Severity::Warning),
        (ManualPrimitiveHashCode, "J54003", Severity::Warning),
        (HashOfHashCode, "J54004", Severity::Warning),
        (DoubleDateComparison, "J54005", Severity::Warning),
        (ManualHashCombination, "J54006", Severity::Hint),
    ] {
        assert_eq!(kind.code(), code);
        assert_eq!(kind.category(), Category::SimplifiableLibraryCalls);
        assert_eq!(kind.counterpart(), Counterpart::VlieOnly);
        assert_eq!(kind.level_rule(), LevelRule::Fixed(severity), "{code}");
        assert!(!kind.enabled_by_default(), "{code}");
        assert!(kind.configurable(), "{code}");
    }
}

/// REQ-3433: each language uses the four levels. Information and hint
/// diagnostics are still few, so this records which (language, level) pairs
/// some default level fills, and a new pair has to be added here; the pair
/// no descriptor fills yet is Kotlin hints.
#[test]
fn default_levels_cover_the_recorded_pairs() {
    let filled: BTreeSet<(&str, Severity)> = DiagnosticKind::ALL
        .iter()
        .filter(|k| k.category() != Category::Internal)
        .map(|k| (&k.code()[..1], k.default_severity()))
        .collect();
    let expected: BTreeSet<(&str, Severity)> = [
        ("J", Severity::Error),
        ("J", Severity::Warning),
        ("J", Severity::Information),
        ("J", Severity::Hint),
        ("K", Severity::Error),
        ("K", Severity::Warning),
        ("K", Severity::Information),
    ]
    .into_iter()
    .collect();
    assert_eq!(filled, expected);
}

/// What `Lint` of each javac release turns on with no `-Xlint` option: the
/// two categories a later release added to its defaults, and `preview`, which
/// it leaves on only while preview features are off.
#[test]
fn the_default_lints_follow_the_release_and_the_preview_mode() {
    use vlie_core::JavaVersion;

    for (category, since) in [("dep-ann", 9), ("strictfp", 17)] {
        for (release, on) in [(since - 1, false), (since, true), (since + 1, true)] {
            assert_eq!(
                javac_default_lint(category, JavaVersion(release), false),
                on,
                "{category} at {release}"
            );
        }
    }
    for release in [8, 25] {
        let release = JavaVersion(release);
        assert!(javac_default_lint("preview", release, false));
        assert!(!javac_default_lint("preview", release, true));
        for preview in [false, true] {
            assert!(javac_default_lint("removal", release, preview));
            assert!(javac_default_lint("options", release, preview));
            for off in [
                "unchecked",
                "deprecation",
                "all",
                "",
                "Removal",
                "-Xdoclint",
            ] {
                assert!(!javac_default_lint(off, release, preview), "{off}");
            }
        }
    }
}

/// javac 27 puts its two notes about a class file's enum constants into the
/// `classfile` category, which earlier releases printed with no option. Every
/// other warning keeps its category in every release.
#[test]
fn the_notes_on_a_missing_enum_constant_join_classfile_in_javac_27() {
    use vlie_core::JavaVersion;

    let (before, since) = (JavaVersion(26), JavaVersion::V27);
    for &kind in DiagnosticKind::ALL {
        let note = matches!(
            kind,
            DiagnosticKind::UnknownEnumConstantReason | DiagnosticKind::UnknownEnumConstant
        );
        let old = if note {
            Some("always")
        } else {
            kind.javac_lint()
        };
        assert_eq!(kind.javac_lint_at(before), old, "{}", kind.code());
        assert_eq!(kind.javac_lint_at(since), kind.javac_lint());
        if note {
            assert_eq!(kind.javac_lint(), Some("classfile"));
        }
    }
}

/// kotlinc reports these only under `-Wextra` or its experimental checkers,
/// so each mirrors a kotlinc warning and is off without the option.
#[test]
fn a_kotlinc_option_turns_on_only_warnings_that_are_off() {
    let mut extra = 0;
    for &kind in DiagnosticKind::ALL {
        let (wextra, experimental) = (
            kind.kotlinc_extra_warning(),
            kind.kotlinc_experimental_checker(),
        );
        assert!(!(wextra && experimental), "{}", kind.code());
        if wextra || experimental {
            assert!(matches!(kind.counterpart(), Counterpart::Kotlinc(_)));
            assert_eq!(kind.default_severity(), Severity::Warning);
            assert!(!kind.enabled_by_default(), "{}", kind.code());
            extra += 1;
        }
    }
    assert_eq!(extra, 8);
}

/// REQ-3425: what a compiler reports as an error is fixed. Each other reason a
/// code can or can't be configured has a case here.
#[test]
fn a_diagnostic_is_configurable_unless_the_compiler_fails_on_it() {
    use DiagnosticKind::*;

    for (kind, base, configurable) in [
        (TypeMismatch, Severity::Error, false),
        (KTypeMismatch, Severity::Error, false),
        (RawTypeUse, Severity::Warning, true),
        // No compiler reports it, so its error level is the user's own.
        (UnusedLocalVariable, Severity::Error, true),
        // javac builds the code without the option.
        (DocMissingSemicolon, Severity::Error, true),
        // A lint category that is no option of its own changes nothing.
        (RawTypeUse, Severity::Error, false),
        // Both say that the other results may be incomplete.
        (JInternalError, Severity::Warning, false),
        (KInternalError, Severity::Hint, false),
        (ProjectModelStale, Severity::Information, false),
    ] {
        assert_eq!(kind.configurable_at(base), configurable, "{}", kind.code());
    }
    for &kind in DiagnosticKind::ALL {
        assert_eq!(
            kind.configurable(),
            kind.configurable_at(kind.default_severity()),
            "{}",
            kind.code()
        );
    }
}
