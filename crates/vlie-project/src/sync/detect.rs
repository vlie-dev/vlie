// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which build tool syncs a root.

use std::path::Path;

use super::{BuildSystemOverride, ProjectConfig};
use crate::wrapper::BuildSystem;

/// The tool that syncs the build at `root`: the one `named` on the command
/// line, else the one the model `published` was synced with while `root`
/// still holds a build of that tool, else the one the files at `root` name.
/// A root that holds both tools' files so keeps the tool the user chose
/// for it (REQ-0678).
pub(super) fn selected_build_system(
    root: &Path,
    named: Option<BuildSystemOverride>,
    published: Option<&ProjectConfig>,
) -> BuildSystem {
    if named.is_some() {
        return resolve_build_system(root, named);
    }
    match published.and_then(|model| model.build_system.as_deref()) {
        Some("maven") if root.join("pom.xml").exists() || has_maven_wrapper(root) => {
            BuildSystem::Maven
        }
        Some("gradle")
            if detect_build_system(root) == BuildSystem::Gradle || has_gradle_wrapper(root) =>
        {
            BuildSystem::Gradle
        }
        Some("bazel") if has_bazel_workspace(root) => BuildSystem::Bazel,
        _ => detect_build_system_or_wrapper(root),
    }
}

pub(super) fn resolve_build_system(root: &Path, named: Option<BuildSystemOverride>) -> BuildSystem {
    named
        .map(|bs| match bs {
            BuildSystemOverride::Gradle => BuildSystem::Gradle,
            BuildSystemOverride::Maven => BuildSystem::Maven,
            BuildSystemOverride::Bazel => BuildSystem::Bazel,
        })
        .unwrap_or_else(|| detect_build_system_or_wrapper(root))
}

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

pub(super) fn build_tool_display(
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

pub(super) fn detect_build_system(root: &Path) -> BuildSystem {
    if root.join("build.gradle.kts").exists()
        || root.join("build.gradle").exists()
        || root.join("settings.gradle.kts").exists()
        || root.join("settings.gradle").exists()
    {
        BuildSystem::Gradle
    } else if root.join("pom.xml").exists() {
        BuildSystem::Maven
    } else if has_bazel_workspace(root) {
        BuildSystem::Bazel
    } else {
        BuildSystem::Unknown
    }
}

fn has_bazel_workspace(root: &Path) -> bool {
    crate::detector::has_bazel_workspace_marker(root)
}

fn has_gradle_wrapper(root: &Path) -> bool {
    root.join("gradlew").exists() || root.join("gradlew.bat").exists()
}

fn has_maven_wrapper(root: &Path) -> bool {
    root.join("mvnw").exists() || root.join("mvnw.cmd").exists()
}
