// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use vlie_core::{FeatureStatus, JavaFeature, JavaVersion};
use vlie_diagnostics::{DiagnosticKind as K, java_feature_code};

/// ADR-0392 outcome 4: the six gates that existed before the table keep
/// their release and code.
#[test]
fn feature_table_keeps_the_existing_gates() {
    for (feature, release, code) in [
        (
            JavaFeature::SwitchExpressions,
            14,
            K::JSwitchExpressionBelowMinVersion,
        ),
        (JavaFeature::TextBlocks, 15, K::JTextBlockBelowMinVersion),
        (
            JavaFeature::PatternMatchingInstanceof,
            16,
            K::JPatternMatchingInstanceofBelowMinVersion,
        ),
        (JavaFeature::Records, 16, K::JRecordBelowMinVersion),
        (
            JavaFeature::SealedClasses,
            17,
            K::JSealedClassBelowMinVersion,
        ),
        (
            JavaFeature::PatternMatchingSwitch,
            21,
            K::JPatternMatchingSwitchBelowMinVersion,
        ),
    ] {
        let row = feature.row();
        assert_eq!(row.release, JavaVersion(release), "{feature:?}");
        assert_eq!(java_feature_code(feature), code, "{feature:?}");
        assert_eq!(feature.status(JavaVersion(release)), FeatureStatus::Final);
        assert_ne!(
            feature.status(JavaVersion(release - 1)),
            FeatureStatus::Final
        );
    }
    assert_eq!(
        JavaFeature::UnnamedVariables.status(JavaVersion(21)),
        FeatureStatus::Preview
    );
    assert_eq!(
        JavaFeature::ModuleImports.status(JavaVersion(17)),
        FeatureStatus::Absent
    );
}
