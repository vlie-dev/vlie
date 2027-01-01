// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build argument validation shared by workspace configuration and the CLI.

use std::path::Path;

/// Validate a portable relative path used in workspace configuration.
///
/// # Errors
/// Returns the reason the path is empty, absolute, or escapes the workspace.
pub fn validate_workspace_relative_path(raw: &str) -> Result<(), &'static str> {
    use std::path::Component;
    if raw.is_empty() {
        return Err("path must not be empty");
    }
    if raw.contains('\0') {
        return Err("path must not contain NUL bytes");
    }
    let has_windows_drive =
        raw.len() >= 2 && raw.as_bytes()[0].is_ascii_alphabetic() && raw.as_bytes()[1] == b':';
    if Path::new(raw).is_absolute()
        || raw.starts_with('/')
        || raw.starts_with('\\')
        || has_windows_drive
    {
        return Err("path must be relative to the project root");
    }
    if raw.split(['/', '\\']).any(|segment| segment == "..")
        || Path::new(raw).components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err("path must stay within the project root");
    }
    Ok(())
}

/// Validate an individual Maven profile name.
pub fn valid_profile(profile: &str) -> bool {
    !profile.is_empty()
        && !profile.contains(',')
        && !profile.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Validate a build property name and value.
pub fn valid_property(name: &str, value: &str) -> bool {
    valid_variable(name) && !value.contains('\0')
}

/// Validate the name of an environment variable.
pub fn valid_variable(name: &str) -> bool {
    !name.is_empty()
        && !name.contains('=')
        && !name.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Validate a workspace-relative Gradle init script file.
///
/// # Errors
/// Returns the reason the path is not a portable workspace-relative file path.
pub fn validate_init_script(raw: &str) -> Result<(), &'static str> {
    validate_workspace_relative_path(raw)?;
    if matches!(raw.rsplit(['/', '\\']).next(), None | Some("" | ".")) {
        return Err("expected a file path");
    }
    Ok(())
}

/// Validate a Bazel target pattern (for example `//services/...`,
/// `//pkg:target`, or `-//services/legacy/...`).
///
/// # Errors
/// Returns the reason the pattern is not a valid Bazel target pattern.
pub fn validate_bazel_target_pattern(pattern: &str) -> Result<(), &'static str> {
    if pattern.is_empty() {
        return Err("target pattern must not be empty");
    }
    if pattern.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("target pattern must not contain whitespace or control characters");
    }
    let body = pattern.strip_prefix('-').unwrap_or(pattern);
    if body.is_empty() {
        return Err("target pattern must not be empty");
    }
    if body.starts_with('-') {
        return Err("target pattern must not start with '--'");
    }

    let body = if let Some(after_at) = body.strip_prefix('@') {
        let after_at = after_at.strip_prefix('@').unwrap_or(after_at);
        if let Some((repo, _)) = after_at.split_once("//") {
            if !repo.is_empty() {
                validate_bazel_repo_name(repo)?;
            }
            &after_at[repo.len()..]
        } else {
            if after_at.is_empty() {
                return Err("repository name must not be empty");
            }
            validate_bazel_repo_name(after_at)?;
            return Ok(());
        }
    } else {
        body
    };

    let after_slashes = if let Some(rest) = body.strip_prefix("//") {
        if rest.is_empty() {
            return Err("expected a package or target after '//'");
        }
        if rest.starts_with('/') {
            return Err("package path must not contain empty segments");
        }
        rest
    } else if body.starts_with('/') {
        return Err("absolute target patterns must start with '//'");
    } else {
        body
    };

    let (pkg, target_opt) = match after_slashes.split_once(':') {
        Some((pkg, target)) => {
            if target.contains(':') {
                return Err("target pattern must contain at most one ':'");
            }
            if target.is_empty() {
                return Err("target name after ':' must not be empty");
            }
            (pkg, Some(target))
        }
        None => (after_slashes, None),
    };

    let mut recursive = false;
    if !pkg.is_empty() {
        if pkg.starts_with('/') || pkg.ends_with('/') {
            return Err("package path must not have leading or trailing '/'");
        }
        let mut segments = pkg.split('/').peekable();
        while let Some(seg) = segments.next() {
            if seg.is_empty() {
                return Err("package path must not contain empty segments");
            }
            if seg == "." || seg == ".." {
                return Err("package path must not contain '.' or '..' segments");
            }
            if seg == "..." {
                if segments.peek().is_some() {
                    return Err("'...' wildcard must be the final package segment");
                }
                recursive = true;
            } else if seg.bytes().all(|b| b == b'.') {
                return Err("package path must not contain dot-only segments");
            } else if !seg
                .bytes()
                .all(|b| b.is_ascii_graphic() && !matches!(b, b':' | b'\\' | b'*'))
            {
                return Err("package path contains an invalid character");
            }
        }
    }

    if let Some(target) = target_opt {
        if recursive {
            if !matches!(target, "all" | "all-targets" | "*") {
                return Err("recursive '...' pattern only allows ':all', ':all-targets', or ':*'");
            }
        } else {
            validate_bazel_target_name(target)?;
        }
    }

    Ok(())
}

fn validate_bazel_repo_name(repo: &str) -> Result<(), &'static str> {
    if repo.starts_with('.') || repo.contains("..") {
        return Err("invalid Bazel repository name");
    }
    if !repo
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'+' | b'~'))
    {
        return Err("invalid Bazel repository name");
    }
    Ok(())
}

fn validate_bazel_target_name(target: &str) -> Result<(), &'static str> {
    if target == "*" {
        return Ok(());
    }
    if target.contains('\\') {
        return Err("target name must not contain '\\'");
    }
    if !target.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("target name contains an invalid character");
    }
    if target.starts_with('/') || target.ends_with('/') {
        return Err("target name must not start or end with '/'");
    }
    for seg in target.split('/') {
        if seg.is_empty() {
            return Err("target name must not contain '//'");
        }
        if seg == "." || seg == ".." {
            return Err("target name must not contain '.' or '..' segments");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
