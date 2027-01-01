// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use vlie_core::{
    Compilation, KOTLIN_DEFAULT_NAMED_IMPORTS, SourceSetKind, classify_source_set,
    kotlin_default_named_import,
};

#[test]
fn common_main_is_common() {
    let s = classify_source_set("/p/src/commonMain/kotlin/Foo.kt").unwrap();
    assert_eq!(s.name, "commonMain");
    assert_eq!(s.kind, SourceSetKind::Common);
    assert_eq!(s.compilation, Some(Compilation::Main));
}

#[test]
fn common_test_is_common() {
    let s = classify_source_set("/p/src/commonTest/kotlin/FooTest.kt").unwrap();
    assert_eq!(s.kind, SourceSetKind::Common);
    assert_eq!(s.compilation, Some(Compilation::Test));
}

#[test]
fn platform_source_sets() {
    for (path, name) in [
        ("/p/src/jvmMain/kotlin/A.kt", "jvmMain"),
        ("/p/src/iosTest/kotlin/A.kt", "iosTest"),
        ("/p/src/linuxX64Main/kotlin/A.kt", "linuxX64Main"),
        ("/p/src/androidMain/kotlin/A.kt", "androidMain"),
        ("/p/src/jsMain/kotlin/A.kt", "jsMain"),
    ] {
        let s = classify_source_set(path).unwrap();
        assert_eq!(s.name, name);
        assert_eq!(s.kind, SourceSetKind::Platform, "{path}");
    }
}

#[test]
fn compilation_suffix() {
    assert_eq!(
        classify_source_set("/p/src/jvmMain/kotlin/A.kt")
            .unwrap()
            .compilation,
        Some(Compilation::Main)
    );
    assert_eq!(
        classify_source_set("/p/src/jvmTest/kotlin/A.kt")
            .unwrap()
            .compilation,
        Some(Compilation::Test)
    );
}

#[test]
fn custom_source_set_without_suffix() {
    let s = classify_source_set("/p/src/desktopIntegration/kotlin/A.kt").unwrap();
    assert_eq!(s.kind, SourceSetKind::Platform);
    assert_eq!(s.compilation, None);
}

#[test]
fn nested_src_takes_innermost() {
    // A module's own `src` wins over an ancestor `src`.
    let s = classify_source_set("/repo/src/app/src/jvmMain/kotlin/A.kt").unwrap();
    assert_eq!(s.name, "jvmMain");
}

#[test]
fn no_src_component() {
    assert!(classify_source_set("/p/commonMain/kotlin/A.kt").is_none());
    assert!(classify_source_set("Foo.kt").is_none());
}

#[test]
fn file_directly_under_src_is_not_a_source_set() {
    // A flat `src/File.kt` — the segment after `src` is the file, not a
    // source-set directory, so there is no source set to classify.
    assert!(classify_source_set("/p/src/File.kt").is_none());
    assert!(classify_source_set("src/File0.kt").is_none());
}

/// The lookup is a binary search, which finds a name only in a sorted
/// table.
#[test]
fn every_default_named_import_is_found() {
    for pair in KOTLIN_DEFAULT_NAMED_IMPORTS.windows(2) {
        assert!(pair[0].0 < pair[1].0, "{pair:?}");
    }
    assert_eq!(
        kotlin_default_named_import("List"),
        Some("kotlin.collections")
    );
    assert_eq!(kotlin_default_named_import("Ljst"), None);
}
