// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use vlie_core::{is_generated_source_path, may_hold_generated_source};

#[test]
fn matches_whole_components_only() {
    for generated in [
        "/w/target/generated-sources/annotations/A.java",
        "target/generated-sources/A.java",
        "/w/m/build/generated/sources/Kapt.kt",
        "/w/build/generated-src/A.java",
        "/w/target/generated-test-sources/test-annotations/T.java",
        "C:\\w\\target\\generated-sources\\A.java",
    ] {
        assert!(is_generated_source_path(generated), "{generated}");
    }
    for handwritten in [
        "/w/src/main/java/A.java",
        "/w/target/classes/A.java",
        "/w/mytarget/generated-sources/A.java",
        "/w/xbuild/generated/A.java",
        "/w/build/generated-other/A.java",
        "/w/build/generatedA.java",
        "/w/src/generated/A.java",
        "",
    ] {
        assert!(!is_generated_source_path(handwritten), "{handwritten}");
    }
}

#[test]
fn a_pruned_directory_may_hold_generated_source_only_on_the_way_to_one() {
    assert!(may_hold_generated_source("/w/target/"));
    assert!(may_hold_generated_source("/w/target/generated-sources/"));
    assert!(may_hold_generated_source("/w/build/generated/x/"));
    assert!(!may_hold_generated_source("/w/target/classes/"));
    assert!(!may_hold_generated_source("/w/mytarget/"));
}

#[test]
fn a_generated_directory_counts_wherever_it_first_or_later_appears() {
    for (path, generated) in [
        (
            "/w/mytarget/generated-sources/target/generated-sources/A.java",
            true,
        ),
        ("/w/target/generated-sources", false),
        ("target/generated-sources/", true),
        ("/target/generated-sources/A.java", true),
        ("build\\generated\\A.kt", true),
        ("C:\\w\\mybuild\\generated\\A.kt", false),
        ("C:/w\\build/generated\\A.kt", true),
        ("/w/Target/generated-sources/A.java", false),
    ] {
        assert_eq!(is_generated_source_path(path), generated, "{path}");
    }
}

/// A directory is on the way when it ends in a leading part of a generated
/// one, and its last separator tells a whole name from a part of one.
#[test]
fn a_directory_leads_to_a_generated_one_by_whole_names() {
    for (dir, may) in [
        ("target/", true),
        ("build/", true),
        ("C:\\w\\target\\", true),
        ("C:\\w\\build\\generated-src\\a\\", true),
        ("/w/build/", true),
        ("/w/target/generated-test-sources/", true),
        ("/w/target", false),
        ("generated-sources/", false),
        ("/w/src/", false),
        ("/w/rebuild/", false),
        ("/w/build/generated-other/", false),
        ("/w/build/classes/", false),
        ("/", false),
        ("", false),
    ] {
        assert_eq!(may_hold_generated_source(dir), may, "{dir:?}");
    }
}
