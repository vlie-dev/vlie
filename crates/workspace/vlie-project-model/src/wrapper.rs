// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build system wrapper detection.
//!
//! Detects the presence of Gradle and Maven wrappers (gradlew, mvnw)
//! to determine if `vlie sync` can be invoked.

use std::path::Path;

/// Detected build system for sync operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildSystem {
    Gradle,
    Maven,
    Bazel,
    Unknown,
}

/// Check if a Gradle wrapper script exists as a regular file in `root`.
pub fn has_gradle_wrapper(root: &Path) -> bool {
    root.join("gradlew").is_file() || root.join("gradlew.bat").is_file()
}

/// Check if a Maven wrapper script exists as a regular file in `root`.
pub fn has_maven_wrapper(root: &Path) -> bool {
    root.join("mvnw").is_file() || root.join("mvnw.cmd").is_file()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn check_has_gradle_wrapper() {
        let dir = TempDir::new().unwrap();
        let name = if cfg!(windows) {
            "gradlew.bat"
        } else {
            "gradlew"
        };
        fs::write(dir.path().join(name), "").unwrap();
        assert!(super::has_gradle_wrapper(dir.path()));
    }

    #[test]
    fn check_has_maven_wrapper() {
        let dir = TempDir::new().unwrap();
        let name = if cfg!(windows) { "mvnw.cmd" } else { "mvnw" };
        fs::write(dir.path().join(name), "").unwrap();
        assert!(super::has_maven_wrapper(dir.path()));
    }

    #[test]
    fn has_gradle_wrapper_false_when_none_or_directory() {
        let dir = TempDir::new().unwrap();
        assert!(!super::has_gradle_wrapper(dir.path()));
        fs::create_dir(dir.path().join("gradlew")).unwrap();
        assert!(!super::has_gradle_wrapper(dir.path()));
    }

    #[test]
    fn has_maven_wrapper_false_when_none_or_directory() {
        let dir = TempDir::new().unwrap();
        assert!(!super::has_maven_wrapper(dir.path()));
        fs::create_dir(dir.path().join("mvnw")).unwrap();
        assert!(!super::has_maven_wrapper(dir.path()));
    }
}
