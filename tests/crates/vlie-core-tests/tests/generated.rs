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
