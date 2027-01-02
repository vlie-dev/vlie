// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use vlie_core::{FeatureStatus, JavaFeature, JavaVersion};

/// The six established Java feature gates keep their final releases.
#[test]
fn feature_table_keeps_the_existing_gates() {
    for (feature, release) in [
        (JavaFeature::SwitchExpressions, 14),
        (JavaFeature::TextBlocks, 15),
        (JavaFeature::PatternMatchingInstanceof, 16),
        (JavaFeature::Records, 16),
        (JavaFeature::SealedClasses, 17),
        (JavaFeature::PatternMatchingSwitch, 21),
    ] {
        let row = feature.row();
        assert_eq!(row.release, JavaVersion(release), "{feature:?}");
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
