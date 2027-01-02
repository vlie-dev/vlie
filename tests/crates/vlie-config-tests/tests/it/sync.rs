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

/// A configuration is shared between systems, so a path that either of them
/// takes as absolute or as leaving the project is refused on both.
#[test]
fn a_workspace_path_is_relative_on_either_platform() {
    const EMPTY: &str = "path must not be empty";
    const NUL: &str = "path must not contain NUL bytes";
    const ABSOLUTE: &str = "path must be relative to the project root";
    const ESCAPES: &str = "path must stay within the project root";
    for (path, expected) in [
        ("a", Ok(())),
        ("a/b", Ok(())),
        (r"a\b", Ok(())),
        ("./a/", Ok(())),
        ("a/..b/c..", Ok(())),
        ("...", Ok(())),
        ("1:/a", Ok(())),
        ("ab:c", Ok(())),
        ("\u{e9}:a", Ok(())),
        ("", Err(EMPTY)),
        ("\0", Err(NUL)),
        ("/a\0", Err(NUL)),
        ("/", Err(ABSOLUTE)),
        ("/a", Err(ABSOLUTE)),
        (r"\a", Err(ABSOLUTE)),
        (r"\\host\share", Err(ABSOLUTE)),
        ("c:", Err(ABSOLUTE)),
        ("C:a", Err(ABSOLUTE)),
        ("C:/a", Err(ABSOLUTE)),
        ("..", Err(ESCAPES)),
        ("../a", Err(ESCAPES)),
        (r"..\a", Err(ESCAPES)),
        ("a/..", Err(ESCAPES)),
        (r"a/..\b", Err(ESCAPES)),
    ] {
        assert_eq!(validate_workspace_relative_path(path), expected, "{path:?}");
    }
    assert_eq!(validate_init_script("../a"), Err(ESCAPES));
    assert_eq!(validate_init_script("a/"), Err("expected a file path"));
}

/// The reason names the part that is wrong.
#[test]
fn a_refused_target_pattern_gives_its_reason() {
    for (pattern, reason) in [
        ("", "target pattern must not be empty"),
        ("-", "target pattern must not be empty"),
        ("--//a", "target pattern must not start with '--'"),
        (
            "//a b",
            "target pattern must not contain whitespace or control characters",
        ),
        ("@", "repository name must not be empty"),
        ("@@", "repository name must not be empty"),
        ("@.", "invalid Bazel repository name"),
        ("@.repo//a", "invalid Bazel repository name"),
        ("@..//a", "invalid Bazel repository name"),
        ("@a..b//c", "invalid Bazel repository name"),
        ("@a/b", "invalid Bazel repository name"),
        ("@repo//", "expected a package or target after '//'"),
        ("///a", "package path must not contain empty segments"),
        ("//a//b", "package path must not contain empty segments"),
        ("/a", "absolute target patterns must start with '//'"),
        ("//a:b:c", "target pattern must contain at most one ':'"),
        ("//a:", "target name after ':' must not be empty"),
        ("//a/", "package path must not have leading or trailing '/'"),
        (
            "//a/../b",
            "package path must not contain '.' or '..' segments",
        ),
        (
            "//.../a",
            "'...' wildcard must be the final package segment",
        ),
        (
            "//a/....",
            "package path must not contain dot-only segments",
        ),
        ("//a*", "package path contains an invalid character"),
        ("//\u{e9}", "package path contains an invalid character"),
        (
            "//a/...:b",
            "recursive '...' pattern only allows ':all', ':all-targets', or ':*'",
        ),
        (r"//a:b\c", r"target name must not contain '\'"),
        ("//a:\u{e9}", "target name contains an invalid character"),
        ("//a:/b", "target name must not start or end with '/'"),
        ("//a:b/", "target name must not start or end with '/'"),
        ("//a:b//c", "target name must not contain '//'"),
        (
            "//a:b/../c",
            "target name must not contain '.' or '..' segments",
        ),
        ("//a:.", "target name must not contain '.' or '..' segments"),
    ] {
        assert_eq!(
            validate_bazel_target_pattern(pattern),
            Err(reason),
            "{pattern:?}"
        );
    }
}

/// A repository name has letters, digits and five marks, and dots only
/// between them.
#[test]
fn a_repository_name_takes_its_own_characters() {
    for name in [
        "a",
        "A9",
        "a.b",
        "a-b_c+d~e",
        "rules_java++toolchains",
        "a.",
    ] {
        for at in ["@", "@@"] {
            for pattern in [
                format!("{at}{name}"),
                format!("{at}{name}//:a"),
                format!("-{at}{name}//a/..."),
            ] {
                assert_eq!(validate_bazel_target_pattern(&pattern), Ok(()), "{pattern}");
            }
        }
    }
}
