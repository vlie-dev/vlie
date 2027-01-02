// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which build tool syncs a root.

use std::path::Path;

use vlie_project_model::detector::bazel_workspace_marker_from;
use vlie_project_model::discovery::{DiskWorkspaceSource, WorkspaceSource};
use vlie_project_model::wrapper::{BuildSystem, has_gradle_wrapper_from, has_maven_wrapper_from};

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
    selected_build_system_from(&DiskWorkspaceSource, root, named, published)
}

/// Select the sync tool using the supplied workspace observations.
pub fn selected_build_system_from(
    source: &dyn WorkspaceSource,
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
        Some("maven")
            if source.is_file(&root.join("pom.xml")) || has_maven_wrapper_from(source, root) =>
        {
            BuildSystem::Maven
        }
        Some("gradle")
            if detect_build_system_from(source, root) == BuildSystem::Gradle
                || has_gradle_wrapper_from(source, root) =>
        {
            BuildSystem::Gradle
        }
        Some("bazel") if bazel_workspace_marker_from(source, root).is_some() => BuildSystem::Bazel,
        _ => detect_build_system_or_wrapper(source, root),
    }
}

/// The tool the files at `root` name, else the one whose wrapper is there.
fn detect_build_system_or_wrapper(source: &dyn WorkspaceSource, root: &Path) -> BuildSystem {
    match detect_build_system_from(source, root) {
        BuildSystem::Unknown => {
            if has_gradle_wrapper_from(source, root) {
                BuildSystem::Gradle
            } else if has_maven_wrapper_from(source, root) {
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
    detect_build_system_from(&DiskWorkspaceSource, root)
}

/// Detect the tool named by build descriptors in a workspace observation
/// source, without probing processes or reading descriptor content.
pub fn detect_build_system_from(source: &dyn WorkspaceSource, root: &Path) -> BuildSystem {
    if [
        "build.gradle.kts",
        "build.gradle",
        "settings.gradle.kts",
        "settings.gradle",
    ]
    .into_iter()
    .any(|name| source.is_file(&root.join(name)))
    {
        BuildSystem::Gradle
    } else if source.is_file(&root.join("pom.xml")) {
        BuildSystem::Maven
    } else if bazel_workspace_marker_from(source, root).is_some() {
        BuildSystem::Bazel
    } else {
        BuildSystem::Unknown
    }
}
