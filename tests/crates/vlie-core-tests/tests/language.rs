// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use vlie_core::{Language, is_java_module_info_path};

#[test]
fn language_from_extension_maps_jvm_extensions_and_unknown() {
    assert_eq!(Language::from_extension("java"), Language::Java);
    assert_eq!(Language::from_extension("kt"), Language::Kotlin);
    assert_eq!(Language::from_extension("kts"), Language::KotlinScript);
    assert_eq!(Language::from_extension("groovy"), Language::Groovy);
    assert_eq!(Language::from_extension("gradle"), Language::Groovy);
    assert_eq!(Language::from_extension("scala"), Language::Scala);
    assert_eq!(Language::from_extension("clj"), Language::Clojure);
    assert_eq!(Language::from_extension("cljc"), Language::Clojure);
    assert_eq!(Language::from_extension("cljs"), Language::Clojure);
    assert_eq!(Language::from_extension("unknown"), Language::Unknown);
    assert!(Language::Kotlin.is_kotlin() && Language::KotlinScript.is_kotlin());
    assert!(!Language::Java.is_kotlin());
}

#[test]
fn module_info_path_matches_exact_file_name_only() {
    assert!(is_java_module_info_path("module-info.java"));
    assert!(is_java_module_info_path("src/main/java/module-info.java"));
    assert!(!is_java_module_info_path(
        "src/main/java/my-module-info.java"
    ));
    assert!(!is_java_module_info_path("src/main/java/module-info.kt"));
}

/// The comparison is by case and needs the whole extension.
#[test]
fn an_extension_that_only_resembles_one_has_no_language() {
    for ext in [
        "", "Java", "KT", "jav", "javac", ".java", "ktx", "kotlin", "class", "scal",
    ] {
        assert_eq!(Language::from_extension(ext), Language::Unknown, "{ext:?}");
    }
    assert_eq!(Language::default(), Language::Unknown);
    for other in [
        Language::Unknown,
        Language::Groovy,
        Language::Scala,
        Language::Clojure,
    ] {
        assert!(!other.is_kotlin(), "{other:?}");
    }
}

#[test]
fn a_module_descriptor_is_the_last_segment_of_its_path() {
    assert!(is_java_module_info_path("/module-info.java"));
    for path in [
        "",
        "module-info.java/",
        "module-info.java/A.java",
        "Module-Info.java",
        "module-info.java.orig",
        "module-info",
    ] {
        assert!(!is_java_module_info_path(path), "{path:?}");
    }
}
