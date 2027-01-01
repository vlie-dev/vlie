// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_name_resolution::{ConventionName, is_component_name, operator_functions};
use vlie_syntax_kind::SyntaxKind;

#[test]
fn every_convention_name_reads_back_as_itself() {
    for &convention in ConventionName::ALL {
        assert_eq!(
            ConventionName::from_name(convention.as_str()),
            Some(convention)
        );
    }
    assert_eq!(ConventionName::from_name("component1"), None);
    assert_eq!(ConventionName::from_name("Plus"), None);
}

#[test]
fn is_component_name_rejects_zero_and_leading_zeros() {
    assert!(is_component_name("component1"));
    assert!(is_component_name("component2"));
    assert!(is_component_name("component10"));
    assert!(!is_component_name("component0"));
    assert!(!is_component_name("component01"));
    assert!(!is_component_name("component00"));
    assert!(!is_component_name("component"));
    assert!(!is_component_name("component1a"));
    assert!(operator_functions(SyntaxKind::PERCENT).contains(&ConventionName::Mod));
    assert!(operator_functions(SyntaxKind::PERCENT_EQ).contains(&ConventionName::ModAssign));
}
