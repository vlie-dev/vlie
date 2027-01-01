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
