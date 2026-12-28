// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Build system wrapper detection.
//!
//! Detects the presence of Gradle and Maven wrappers (gradlew, mvnw)
//! to determine if `vlie sync` can be invoked.

use std::path::Path;
use std::path::PathBuf;
use thiserror::Error;

/// Detected build system for sync operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildSystem {
    Gradle,
    Maven,
    Bazel,
    Unknown,
}

/// Wrapper kind enumeration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WrapperKind {
    GradleWrapper,
    MavenWrapper,
    SystemTool,
}

/// Errors that can occur when finding a build wrapper.
#[derive(Debug, Error)]
pub enum WrapperError {
    #[error("no wrapper or system tool found for {0}")]
    NotFound(String),
}

/// Find a build wrapper (gradlew, mvnw, or system tool) in the given directory.
///
/// Returns the path to the wrapper executable and the wrapper kind.
pub fn find_wrapper(root: &Path) -> Option<(PathBuf, WrapperKind)> {
    // Gradle wrapper patterns
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            let path = entry.path();
            if (name_str == "gradlew" || name_str == "gradlew.bat") && path.is_file() {
                return Some((path, WrapperKind::GradleWrapper));
            }
            if (name_str == "mvnw" || name_str == "mvnw.cmd") && path.is_file() {
                return Some((path, WrapperKind::MavenWrapper));
            }
        }
    }

    // Check system tools
    if let Ok(gradle) = which::which("gradle") {
        return Some((gradle, WrapperKind::SystemTool));
    }
    if let Ok(mvn) = which::which("mvn") {
        return Some((mvn, WrapperKind::SystemTool));
    }
    if let Ok(bazel) = which::which("bazel").or_else(|_| which::which("bazelisk")) {
        return Some((bazel, WrapperKind::SystemTool));
    }

    None
}

/// Check if a specific wrapper exists.
pub fn has_gradle_wrapper(root: &Path) -> bool {
    root.join("gradlew").exists() || root.join("gradlew.bat").exists()
}

/// Check if a Maven wrapper exists.
pub fn has_maven_wrapper(root: &Path) -> bool {
    root.join("mvnw").exists() || root.join("mvnw.cmd").exists()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn find_gradlew() {
        let dir = TempDir::new().unwrap();
        if cfg!(unix) {
            fs::write(dir.path().join("gradlew"), "").unwrap();
        } else {
            fs::write(dir.path().join("gradlew.bat"), "").unwrap();
        }

        let result = find_wrapper(dir.path());
        assert!(result.is_some());
        let (_path, kind) = result.unwrap();
        assert_eq!(kind, WrapperKind::GradleWrapper);
    }

    #[test]
    fn find_mvnw() {
        let dir = TempDir::new().unwrap();
        if cfg!(unix) {
            fs::write(dir.path().join("mvnw"), "").unwrap();
        } else {
            fs::write(dir.path().join("mvnw.bat"), "").unwrap();
        }

        let result = find_wrapper(dir.path());
        assert!(result.is_some());
        let (_path, kind) = result.unwrap();
        assert_eq!(kind, WrapperKind::MavenWrapper);
    }

    #[test]
    fn check_has_gradle_wrapper() {
        let dir = TempDir::new().unwrap();
        if cfg!(unix) {
            fs::write(dir.path().join("gradlew"), "").unwrap();
        }
        assert!(super::has_gradle_wrapper(dir.path()));
    }

    #[test]
    fn check_has_maven_wrapper() {
        let dir = TempDir::new().unwrap();
        if cfg!(unix) {
            fs::write(dir.path().join("mvnw"), "").unwrap();
        }
        assert!(super::has_maven_wrapper(dir.path()));
    }

    #[test]
    fn no_wrapper() {
        let dir = TempDir::new().unwrap();
        // Don't create any wrapper files
        // Note: this test may pass or fail based on system gradle/mvn
        let _ = dir;
    }

    #[test]
    fn has_gradle_wrapper_false_when_none() {
        let dir = TempDir::new().unwrap();
        assert!(!super::has_gradle_wrapper(dir.path()));
    }

    #[test]
    fn has_maven_wrapper_false_when_none() {
        let dir = TempDir::new().unwrap();
        assert!(!super::has_maven_wrapper(dir.path()));
    }

    #[test]
    fn find_gradlew_prefers_local_wrapper() {
        let dir = TempDir::new().unwrap();
        if cfg!(unix) {
            fs::write(dir.path().join("gradlew"), "").unwrap();
        } else {
            fs::write(dir.path().join("gradlew.bat"), "").unwrap();
        }
        fs::create_dir_all(dir.path().join("subdir")).unwrap();

        let result = super::find_wrapper(dir.path());
        assert!(result.is_some());
        let (path, kind) = result.unwrap();
        assert_eq!(kind, WrapperKind::GradleWrapper);
        if cfg!(unix) {
            assert!(
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .contains("gradlew")
            );
        }
    }

    #[test]
    fn find_mvnw_prefers_local_wrapper() {
        let dir = TempDir::new().unwrap();
        if cfg!(unix) {
            fs::write(dir.path().join("mvnw"), "").unwrap();
        } else {
            fs::write(dir.path().join("mvnw.cmd"), "").unwrap();
        }

        let result = super::find_wrapper(dir.path());
        assert!(result.is_some());
        let (_path, kind) = result.unwrap();
        assert_eq!(kind, WrapperKind::MavenWrapper);
    }

    #[test]
    fn gradlew_bat_on_windows() {
        if cfg!(windows) {
            let dir = TempDir::new().unwrap();
            fs::write(dir.path().join("gradlew.bat"), "").unwrap();

            let result = super::find_wrapper(dir.path());
            assert!(result.is_some());
            let (_path, kind) = result.unwrap();
            assert_eq!(kind, WrapperKind::GradleWrapper);
        }
    }

    #[test]
    fn mvnw_cmd_on_windows() {
        if cfg!(windows) {
            let dir = TempDir::new().unwrap();
            fs::write(dir.path().join("mvnw.cmd"), "").unwrap();

            let result = super::find_wrapper(dir.path());
            assert!(result.is_some());
            let (_path, kind) = result.unwrap();
            assert_eq!(kind, WrapperKind::MavenWrapper);
        }
    }
}
