// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which build tool syncs a root.

use std::path::Path;

use vlie_project_model::detector::has_bazel_workspace_marker;
use vlie_project_model::wrapper::{BuildSystem, has_gradle_wrapper, has_maven_wrapper};

use super::config::ProjectConfig;
use super::options::BuildTool;

/// The tool that syncs the build at `root`: the one `named` on the command
/// line, else the one the model `published` was synced with while `root`
/// still holds a build of that tool, else the one the files at `root` name.
/// A root that holds both tools' files so keeps the tool the user chose
/// for it (REQ-0678).
pub fn selected_build_system(
    root: &Path,
    named: Option<BuildTool>,
    published: Option<&ProjectConfig>,
) -> BuildSystem {
    match named {
        Some(BuildTool::Gradle) => return BuildSystem::Gradle,
        Some(BuildTool::Maven) => return BuildSystem::Maven,
        Some(BuildTool::Bazel) => return BuildSystem::Bazel,
        None => {}
    }
    match published.and_then(|model| model.build_system.as_deref()) {
        Some("maven") if root.join("pom.xml").is_file() || has_maven_wrapper(root) => {
            BuildSystem::Maven
        }
        Some("gradle")
            if detect_build_system(root) == BuildSystem::Gradle || has_gradle_wrapper(root) =>
        {
            BuildSystem::Gradle
        }
        Some("bazel") if has_bazel_workspace_marker(root) => BuildSystem::Bazel,
        _ => detect_build_system_or_wrapper(root),
    }
}

/// The tool the files at `root` name, else the one whose wrapper is there.
fn detect_build_system_or_wrapper(root: &Path) -> BuildSystem {
    match detect_build_system(root) {
        BuildSystem::Unknown => {
            if has_gradle_wrapper(root) {
                BuildSystem::Gradle
            } else if has_maven_wrapper(root) {
                BuildSystem::Maven
            } else {
                BuildSystem::Unknown
            }
        }
        other => other,
    }
}

/// What to call `detected`, or the tool a model records where none is.
pub fn build_tool_display(
    detected: BuildSystem,
    recorded_build_system: Option<&str>,
) -> &'static str {
    match detected {
        BuildSystem::Gradle => "Gradle",
        BuildSystem::Maven => "Maven",
        BuildSystem::Bazel => "Bazel",
        BuildSystem::Unknown => match recorded_build_system {
            Some("maven") => "Maven",
            Some("bazel") => "Bazel",
            _ => "Gradle",
        },
    }
}

/// The tool the build files at `root` name.
pub fn detect_build_system(root: &Path) -> BuildSystem {
    if root.join("build.gradle.kts").is_file()
        || root.join("build.gradle").is_file()
        || root.join("settings.gradle.kts").is_file()
        || root.join("settings.gradle").is_file()
    {
        BuildSystem::Gradle
    } else if root.join("pom.xml").is_file() {
        BuildSystem::Maven
    } else if has_bazel_workspace_marker(root) {
        BuildSystem::Bazel
    } else {
        BuildSystem::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_named_pom_or_build_gradle_is_not_selected_as_build_system() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("pom.xml")).unwrap();
        std::fs::create_dir(dir.path().join("build.gradle")).unwrap();
        assert_eq!(detect_build_system(dir.path()), BuildSystem::Unknown);
        assert_eq!(
            selected_build_system(dir.path(), None, None),
            BuildSystem::Unknown
        );
    }
}
