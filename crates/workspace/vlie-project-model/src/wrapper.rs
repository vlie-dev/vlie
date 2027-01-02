// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build system wrapper detection.
//!
//! Detects the presence of Gradle and Maven wrappers (gradlew, mvnw)
//! to determine if `vlie sync` can be invoked.

use std::path::Path;

use crate::discovery::WorkspaceSource;

/// Detected build system for sync operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildSystem {
    Gradle,
    Maven,
    Bazel,
    Unknown,
}

/// Check if a Gradle wrapper script exists as a regular file in `root`.
pub fn has_gradle_wrapper_from(source: &dyn WorkspaceSource, root: &Path) -> bool {
    source.is_file(&root.join("gradlew")) || source.is_file(&root.join("gradlew.bat"))
}

/// Check if a Maven wrapper script exists as a regular file in `root`.
pub fn has_maven_wrapper_from(source: &dyn WorkspaceSource, root: &Path) -> bool {
    source.is_file(&root.join("mvnw")) || source.is_file(&root.join("mvnw.cmd"))
}
