// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_hir_java::{java_body_checks, java_file_checks};

/// Every built-in Java HIR check reports a code, so configuration can turn
/// it off (REQ-3915).
#[test]
fn every_java_hir_check_reports_a_code() {
    for check in java_file_checks() {
        assert!(
            !check.codes().is_empty(),
            "{} reports no code",
            check.name()
        );
    }
    for check in java_body_checks() {
        assert!(
            !check.codes().is_empty(),
            "{} reports no code",
            check.name()
        );
    }
}

#[test]
fn each_registry_check_has_a_unique_name_and_stable_order() {
    let names = java_file_checks()
        .iter()
        .map(|c| c.name())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            "JavaUnconditionalInstanceofPatternCheck",
            "JavaReifiableInstanceofTypeCheck",
            "JavaPatternSwitchSelectorCheck",
            "JavaPrimitivePatternsGateCheck",
            "LocalAnnotationValueCheck",
            "AnonymousConstructorDeprecationCheck",
            "NonDenotableEnclosingTypeCheck",
            "IllegalFieldReferenceCheck",
            "IllegalEnumStaticReferenceCheck",
            "EarlyInstanceMemberUseCheck",
            "RecursiveConstructorCheck",
            "SyntheticNameConflictCheck",
            "PreviewFeatureUseCheck",
            "AnonymousConstructorVarargsCheck",
            "ThisEscapeCheck",
            "PatternRedeclarationCheck",
            "StringConstantLimitsCheck",
        ]
    );
    assert_eq!(
        java_body_checks()
            .iter()
            .map(|c| c.name())
            .collect::<Vec<_>>(),
        ["division-by-constant-zero", "simplifiable-library-calls"]
    );
}
