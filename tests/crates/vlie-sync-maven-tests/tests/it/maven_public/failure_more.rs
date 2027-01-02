// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven model publication, wrapper permissions and lifecycle selection through
//! the shared process port.

use super::fixture::{fake_project, generated_for_requests, sync_mock_model};
use vlie_sync_core::SyncOptions;
use vlie_sync_core::model_file::load_project_config;

/// REQ-1139: a Maven wrapper checked out without its executable bit gets
/// it, and the sync goes on.
#[cfg(unix)]
#[test]
fn a_wrapper_that_is_not_executable_is_made_executable_and_synced() {
    use std::os::unix::fs::PermissionsExt;
    let dir = fake_project(true);
    let wrapper = dir.path().join("mvnw");
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o644)).unwrap();
    let (_, requests) = sync_mock_model(&dir, &SyncOptions::new(dir.path().to_path_buf()));
    assert_eq!(requests.len(), 1);
    let mode = std::fs::metadata(&wrapper).unwrap().permissions().mode();
    assert_eq!(mode & 0o111, 0o111);
    assert!(dir.path().join(".vlie/project.json").is_file());
}

/// REQ-9907: a Maven sync keeps the working set the model on disk names, in
/// the model it writes and in the one it returns, under `--resync` too.
#[cfg(unix)]
#[test]
fn a_maven_sync_keeps_the_working_set() {
    for resync in [false, true] {
        let dir = fake_project(true);
        let root = dir.path();
        std::fs::create_dir_all(root.join(".vlie")).unwrap();
        std::fs::write(
            root.join(".vlie/project.json"),
            r#"{"version": 2, "modules": [], "working_set": [":core"]}"#,
        )
        .unwrap();
        let options = SyncOptions::new(root.to_path_buf()).resync_if(resync);
        let (synced, _) = sync_mock_model(&dir, &options);
        assert_eq!(synced.working_set, [":core"], "resync {resync}");
        let written = load_project_config(root).unwrap().unwrap();
        assert_eq!(written.working_set, [":core"], "resync {resync}");
    }
}

/// REQ-8698: a resync reuses nothing the last sync left, so a project the
/// records call built still generates its sources.
#[cfg(unix)]
#[test]
fn a_resync_generates_on_a_built_project() {
    let dir = fake_project(true);
    let options = SyncOptions::new(dir.path().to_path_buf()).resync();
    let (_, requests) = sync_mock_model(&dir, &options);
    assert!(generated_for_requests(&requests), "{requests:?}");
}

/// REQ-8698: without a resync, the same built project generates nothing.
#[cfg(unix)]
#[test]
fn a_plain_sync_of_a_built_project_generates_nothing() {
    let dir = fake_project(true);
    let options = SyncOptions::new(dir.path().to_path_buf());
    let (_, requests) = sync_mock_model(&dir, &options);
    assert!(!generated_for_requests(&requests), "{requests:?}");
    assert!(dir.path().join(".vlie/project.json").is_file());
}
