// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::{JavaVersion, Language};
use vlie_ide_rename::file_moves::{PackageName, java_class_name};

#[test]
fn package_names_follow_language_and_release() {
    let java = Language::Java;
    let kotlin = Language::Kotlin;
    let old = JavaVersion::MIN;
    let current = JavaVersion::LATEST;
    assert!(PackageName::parse("_", java, old).is_some());
    assert!(PackageName::parse("_", java, current).is_none());
    assert!(PackageName::parse("class", java, old).is_none());
    assert!(PackageName::parse("record.var.$money", java, current).is_some());
    assert!(java_class_name("record", old));
    assert!(!java_class_name("record", current));
    let name = PackageName::from_segments(&["when", "with space"], kotlin, current).unwrap();
    assert_eq!(name.raw(), "when.with space");
    assert_eq!(name.spelling(), "`when`.`with space`");
    assert!(PackageName::from_segments(&["a.b"], kotlin, current).is_none());
    assert!(PackageName::from_segments(&["a`b"], kotlin, current).is_none());
}
