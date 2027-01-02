// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use vlie_core::{
    KOTLIN_DEFAULT_NAMED_IMPORTS, KmpMetadataVisibility, TargetPlatform,
    kotlin_default_named_import,
};

/// The lookup is a binary search, which finds a name only in a sorted
/// table.
#[test]
fn every_default_named_import_is_found() {
    for pair in KOTLIN_DEFAULT_NAMED_IMPORTS.windows(2) {
        assert!(pair[0].0 < pair[1].0, "{pair:?}");
    }
    for &(name, package) in KOTLIN_DEFAULT_NAMED_IMPORTS {
        assert_eq!(kotlin_default_named_import(name), Some(package), "{name}");
    }
    for (name, package) in [
        ("Annotation", "kotlin"),
        ("List", "kotlin.collections"),
        ("Retention", "kotlin.annotation"),
        ("IntRange", "kotlin.ranges"),
        ("UnsafeVariance", "kotlin"),
    ] {
        assert_eq!(kotlin_default_named_import(name), Some(package), "{name}");
    }
}

/// A function, a type alias and a class that only a star import brings have
/// no import of their own.
#[test]
fn a_name_without_a_default_import_of_its_own_has_no_package() {
    for name in [
        "",
        "Ljst",
        "list",
        "Lis",
        "Lists",
        "ArrayList",
        "println",
        "Regex",
        "ULong",
        "zzz",
    ] {
        assert_eq!(kotlin_default_named_import(name), None, "{name:?}");
    }
}

/// Kotlin imports the packages of the Java platform where there is one, after
/// its own.
#[test]
fn only_a_jvm_target_imports_the_java_packages_by_default() {
    let common = [
        "kotlin",
        "kotlin.collections",
        "kotlin.annotation",
        "kotlin.comparisons",
        "kotlin.io",
        "kotlin.ranges",
        "kotlin.sequences",
        "kotlin.text",
    ];
    let jvm: Vec<_> = common
        .into_iter()
        .chain(["java.lang", "kotlin.jvm"])
        .collect();
    for platform in [TargetPlatform::Jvm, TargetPlatform::Android] {
        assert!(platform.uses_jvm(), "{platform:?}");
        assert_eq!(platform.kotlin_imports(), jvm, "{platform:?}");
    }
    for platform in [
        TargetPlatform::Common,
        TargetPlatform::Js,
        TargetPlatform::Native,
        TargetPlatform::Wasm,
    ] {
        assert!(!platform.uses_jvm(), "{platform:?}");
        assert_eq!(platform.kotlin_imports(), common, "{platform:?}");
    }
}

/// The words of `.vlie/project.json`, which a build tool's answer fills.
#[test]
fn a_platform_and_a_visibility_have_their_words_in_the_project_model() {
    for (platform, word) in [
        (TargetPlatform::Common, "common"),
        (TargetPlatform::Jvm, "jvm"),
        (TargetPlatform::Android, "android"),
        (TargetPlatform::Js, "js"),
        (TargetPlatform::Native, "native"),
        (TargetPlatform::Wasm, "wasm"),
    ] {
        let word = serde_json::Value::from(word);
        assert_eq!(serde_json::to_value(platform).unwrap(), word);
        assert_eq!(
            serde_json::from_value::<TargetPlatform>(word).unwrap(),
            platform
        );
    }
    for (visibility, word) in [
        (
            KmpMetadataVisibility::ResolvedPlatforms,
            "resolved-platforms",
        ),
        (KmpMetadataVisibility::AllPlatforms, "all-platforms"),
    ] {
        let word = serde_json::Value::from(word);
        assert_eq!(serde_json::to_value(visibility).unwrap(), word);
        assert_eq!(
            serde_json::from_value::<KmpMetadataVisibility>(word).unwrap(),
            visibility
        );
    }
    for word in ["JVM", "jvm ", "ios", ""] {
        assert!(
            serde_json::from_value::<TargetPlatform>(word.into()).is_err(),
            "{word:?}"
        );
    }
}

/// A project that says nothing is a JVM project, and a build that says
/// nothing demands a library on every platform.
#[test]
fn an_unstated_platform_is_the_jvm() {
    assert_eq!(TargetPlatform::default(), TargetPlatform::Jvm);
    assert_eq!(
        KmpMetadataVisibility::default(),
        KmpMetadataVisibility::AllPlatforms
    );
}
