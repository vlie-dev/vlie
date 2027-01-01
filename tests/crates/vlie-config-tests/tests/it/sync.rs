// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_config::sync::{
    valid_profile, valid_property, valid_variable, validate_bazel_target_pattern,
    validate_init_script, validate_workspace_relative_path,
};

#[test]
fn init_script_paths_name_files_on_either_platform() {
    for path in [
        "init.gradle",
        "gradle/init.gradle",
        r"gradle\init.gradle",
        "./init.gradle",
    ] {
        assert_eq!(validate_init_script(path), Ok(()), "{path}");
    }
    for path in [
        "",
        ".",
        "gradle/.",
        r"gradle\.",
        "gradle/",
        "gradle\\",
        "../init.gradle",
        r"gradle\..\init.gradle",
        "/init.gradle",
        r"C:\init.gradle",
        "init\0.gradle",
    ] {
        assert!(validate_init_script(path).is_err(), "{path:?}");
    }
}

#[test]
fn build_arguments_reject_ambiguous_names_and_nul_values() {
    for name in ["", "a b", "a\n", "a\0", "a=b"] {
        assert!(!valid_variable(name), "{name:?}");
        assert!(!valid_property(name, "value"), "{name:?}");
    }
    for profile in ["", "a b", "a,b", "a\n", "a\0"] {
        assert!(!valid_profile(profile), "{profile:?}");
    }
    assert!(valid_profile("ci-profile"));
    assert!(valid_variable("JAVA_HOME"));
    for value in ["", "two words", "value=other", "line\nline"] {
        assert!(valid_property("build.property", value));
    }
    assert!(!valid_property("build.property", "value\0"));
    assert!(validate_workspace_relative_path(".").is_ok());
    assert!(validate_workspace_relative_path("a/../b").is_err());
    assert!(validate_workspace_relative_path(r"a\..\b").is_err());
}

#[test]
fn long_bazel_package_paths_preserve_final_wildcard_rules() {
    let pkg = "package/".repeat(4096);
    assert!(validate_bazel_target_pattern(&format!("//{pkg}...:all")).is_ok());
    assert!(validate_bazel_target_pattern(&format!("//{pkg}.../child")).is_err());
    assert!(validate_bazel_target_pattern(&format!("//{pkg}...:single")).is_err());
    assert!(validate_bazel_target_pattern(&format!("//{pkg}/child")).is_err());
}

#[test]
fn accepts_valid_bazel_target_patterns() {
    for pattern in [
        "//...",
        "//services/...",
        "//services/...:all",
        "//services/...:all-targets",
        "//services/...:*",
        "//services/auth:auth_lib",
        "//services/auth:all",
        "//services/auth:*",
        "//services/auth",
        "//:root_lib",
        "//:all",
        "...",
        "services/...",
        "services:lib",
        ":lib",
        "-//services/legacy/...",
        "-//services/legacy:old",
        "@repo//pkg:target",
        "@@rules_java+//java/...",
        "@//services/...",
        "@repo",
        "//service!api:lib",
        "//pkg(v1)/sub$2:foo*bar",
    ] {
        assert_eq!(
            validate_bazel_target_pattern(pattern),
            Ok(()),
            "expected valid pattern: {pattern}"
        );
    }
}

#[test]
fn rejects_invalid_bazel_target_patterns() {
    for pattern in [
        "",
        "   ",
        "-",
        "--keep_going",
        "//",
        "/services/...",
        "///services/...",
        "//services//auth",
        "//services/",
        "//services/:all",
        "//services:",
        ":",
        "//a:b:c",
        "//services/*",
        "//.../services",
        "//....:lib",
        "//services/....",
        "//services/...:my_target",
        "//../outside/...",
        "//services/./auth",
        "//services auth",
        "//services\0auth",
        "//services\\auth",
        "@",
        "@@",
        "@@@repo//pkg:lib",
        "@bad!repo//pkg:lib",
        "//services:../bar",
        "//services:/bar",
        "//services:bar/",
        "//services:a//b",
    ] {
        assert!(
            validate_bazel_target_pattern(pattern).is_err(),
            "expected invalid pattern: {pattern:?}"
        );
    }
}
