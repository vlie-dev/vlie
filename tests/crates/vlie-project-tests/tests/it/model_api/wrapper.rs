// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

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
    assert!(vlie_project_model::wrapper::has_gradle_wrapper(dir.path()));
}

#[test]
fn check_has_maven_wrapper() {
    let dir = TempDir::new().unwrap();
    let name = if cfg!(windows) { "mvnw.cmd" } else { "mvnw" };
    fs::write(dir.path().join(name), "").unwrap();
    assert!(vlie_project_model::wrapper::has_maven_wrapper(dir.path()));
}

#[test]
fn has_gradle_wrapper_false_when_none_or_directory() {
    let dir = TempDir::new().unwrap();
    assert!(!vlie_project_model::wrapper::has_gradle_wrapper(dir.path()));
    fs::create_dir(dir.path().join("gradlew")).unwrap();
    assert!(!vlie_project_model::wrapper::has_gradle_wrapper(dir.path()));
}

#[test]
fn has_maven_wrapper_false_when_none_or_directory() {
    let dir = TempDir::new().unwrap();
    assert!(!vlie_project_model::wrapper::has_maven_wrapper(dir.path()));
    fs::create_dir(dir.path().join("mvnw")).unwrap();
    assert!(!vlie_project_model::wrapper::has_maven_wrapper(dir.path()));
}
