// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the registries of semantic and HIR checks promise: a check reports
//! codes of its registry's language, which checks share a code is listed, and
//! no other language has a check.

use std::collections::BTreeMap;

use vlie_analysis::{builtin_hir_checks, builtin_hir_file_checks, builtin_semantic_checks};
use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;

const OTHERS: [Language; 4] = [
    Language::Unknown,
    Language::Groovy,
    Language::Scala,
    Language::Clojure,
];

/// Each check of each registry for `language`, by its registry and name.
fn checks(language: Language) -> Vec<(String, &'static [DiagnosticKind])> {
    let semantic = builtin_semantic_checks(language)
        .iter()
        .map(|check| (format!("semantic {}", check.name()), check.codes()));
    let bodies = builtin_hir_checks(language)
        .iter()
        .map(|check| (format!("HIR {}", check.name()), check.codes()));
    let files = builtin_hir_file_checks(language)
        .iter()
        .map(|check| (format!("HIR file {}", check.name()), check.codes()));
    semantic.chain(bodies).chain(files).collect()
}

/// The codes that several checks report, with the checks. Checks may share a
/// code, each for constructs of its own; the list makes a new overlap a
/// decision.
const SHARED_JAVA: [(&str, &[&str]); 17] = [
    (
        "J05002",
        &[
            "semantic RedeclarationCheck",
            "semantic MemberRedeclarationCheck",
        ],
    ),
    (
        "J05005",
        &[
            "semantic MemberRedeclarationCheck",
            "HIR file PatternRedeclarationCheck",
        ],
    ),
    (
        "J06001",
        &[
            "semantic JavaUnresolvedDeclarationTypeCheck",
            "semantic AnnotationValueNameCheck",
        ],
    ),
    (
        "J06007",
        &[
            "semantic JavaUnresolvedDeclarationTypeCheck",
            "semantic MixedLambdaAttributionCheck",
            "semantic AnnotationValueNameCheck",
            "semantic AnnotationUseCheck",
        ],
    ),
    (
        "J07001",
        &[
            "semantic ReceiverParameterCheck",
            "semantic StaticContextTypeCheck",
            "semantic SuperclassEnclosingInstanceCheck",
        ],
    ),
    (
        "J13001",
        &[
            "semantic MemberRedeclarationCheck",
            "semantic CyclicInheritanceCheck",
        ],
    ),
    (
        "J15019",
        &[
            "semantic RepeatableAnnotationCheck",
            "semantic RepeatableContainerCheck",
        ],
    ),
    (
        "J15020",
        &[
            "semantic RepeatableAnnotationCheck",
            "semantic RepeatableContainerCheck",
        ],
    ),
    (
        "J15028",
        &[
            "semantic AnnotationElementValueCheck",
            "HIR file LocalAnnotationValueCheck",
        ],
    ),
    (
        "J24002",
        &[
            "semantic ReferenceBeforeCtorCheck",
            "HIR file EarlyInstanceMemberUseCheck",
        ],
    ),
    (
        "J27011",
        &[
            "HIR file JavaPatternSwitchSelectorCheck",
            "HIR file JavaPrimitivePatternsGateCheck",
        ],
    ),
    (
        "J27014",
        &[
            "HIR file JavaUnconditionalInstanceofPatternCheck",
            "HIR file JavaReifiableInstanceofTypeCheck",
        ],
    ),
    (
        "J27022",
        &[
            "HIR file JavaPatternSwitchSelectorCheck",
            "HIR file PreviewFeatureUseCheck",
        ],
    ),
    (
        "J30001",
        &[
            "semantic ProfileImportCheck",
            "semantic DeprecatedTypeUseCheck",
            "semantic DeprecatedOverrideCheck",
            "semantic DeprecatedAnnotationElementCheck",
            "HIR file AnonymousConstructorDeprecationCheck",
        ],
    ),
    (
        "J30002",
        &[
            "semantic ProfileImportCheck",
            "semantic DeprecatedTypeUseCheck",
            "semantic DeprecatedOverrideCheck",
            "semantic DeprecatedAnnotationElementCheck",
            "HIR file AnonymousConstructorDeprecationCheck",
        ],
    ),
    (
        "J30003",
        &[
            "semantic ProfileImportCheck",
            "semantic DeprecatedTypeUseCheck",
        ],
    ),
    (
        "J30005",
        &[
            "semantic ProfileImportCheck",
            "semantic DeprecatedTypeUseCheck",
        ],
    ),
];

const SHARED_KOTLIN: [(&str, &[&str]); 1] = [(
    "K06001",
    &[
        "semantic KotlinUnresolvedTypeRefCheck",
        "HIR file KotlinUnresolvedTestedType",
    ],
)];

/// Two checks of one code that divide its constructs badly report one fault
/// twice, or each leave it to the other, so no two come to share one
/// unnoticed.
#[test]
fn checks_share_only_the_codes_that_are_listed() {
    for (language, shared) in [
        (Language::Java, &SHARED_JAVA[..]),
        (Language::Kotlin, &SHARED_KOTLIN[..]),
    ] {
        let mut owners: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for (name, codes) in checks(language) {
            for code in codes {
                owners.entry(code.code()).or_default().push(name.clone());
            }
        }
        owners.retain(|_, names| names.len() > 1);
        let listed: BTreeMap<&str, Vec<String>> = shared
            .iter()
            .map(|&(code, names)| (code, names.iter().map(ToString::to_string).collect()))
            .collect();
        assert_eq!(owners, listed, "{language:?}");
    }
}

/// A code of the other language would make its finding an internal error of
/// the composition.
#[test]
fn a_check_reports_codes_of_its_language() {
    for language in [Language::Java, Language::Kotlin] {
        for (name, codes) in checks(language) {
            for code in codes {
                assert_eq!(code.language(), language, "{name}: {code:?}");
            }
        }
    }
}

/// A name tells a check apart in a log.
#[test]
fn a_check_has_a_name_of_its_own() {
    for language in [Language::Java, Language::Kotlin] {
        let mut names: Vec<String> = checks(language).into_iter().map(|(name, _)| name).collect();
        let all = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), all, "{language:?}");
    }
}

/// A Kotlin script is checked as a Kotlin file is, and a file of another
/// language not at all.
#[test]
fn only_java_and_kotlin_have_checks() {
    assert_eq!(checks(Language::KotlinScript), checks(Language::Kotlin));
    assert!(!checks(Language::Java).is_empty() && !checks(Language::Kotlin).is_empty());
    for language in OTHERS {
        assert_eq!(checks(language), [], "{language:?}");
    }
}
