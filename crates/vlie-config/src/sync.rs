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
    !name.is_empty()
        && !name.contains('=')
        && !name.chars().any(|c| c.is_whitespace() || c.is_control())
        && !value.contains('\0')
}

/// Validate a workspace-relative Gradle init script file.
///
/// # Errors
/// Returns the reason the path is not a portable workspace-relative file path.
pub fn validate_init_script(raw: &str) -> Result<(), &'static str> {
    validate_workspace_relative_path(raw)?;
    if raw.ends_with(['/', '\\']) || Path::new(raw).file_name().is_none() {
        return Err("expected a file path");
    }
    Ok(())
}
