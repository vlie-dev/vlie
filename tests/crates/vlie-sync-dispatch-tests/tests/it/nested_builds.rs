// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Builds inside the one being synced (REQ-9762): each is synced with its
//! own tool, once, however many builds include it.

use std::path::Path;

use vlie_project_model::ExtractionScope;
use vlie_sync_core::{Extracted, SyncError, sync_locked};
use vlie_sync_dispatch::{BuildSystem, BuildSystemOverride, CaptureMode, ProjectConfig};
use vlie_test_mocks::sync_backend::MockSyncBackend;

use crate::support::Workspace;

fn root_module(system: &str, included: &[&str]) -> Extracted {
    let id = if system == "maven" { ":root" } else { ":" };
    Extracted {
        config: serde_json::from_value(serde_json::json!({
            "version": vlie_sync_core::PROJECT_CONFIG_VERSION,
            "build_system": system,
            "included_builds": included,
            "modules": [{"id": id, "path": ".", "source_roots": []}]
        }))
        .unwrap(),
        raw_output: None,
    }
}

fn gradle_build(workspace: &Workspace, dir: &str) {
    workspace.write(&format!("{dir}/settings.gradle.kts"), "");
    workspace.write(&format!("{dir}/build.gradle.kts"), "plugins { java }\n");
}

fn ids(model: &ProjectConfig) -> Vec<&str> {
    model.modules.iter().map(|m| m.id.as_str()).collect()
}

/// `--build-system` names the tool of the build being synced. A build inside
/// it is synced with the tool its own files name.
#[test]
fn a_named_build_system_is_the_outermost_builds_alone() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    workspace.write(
        "pom.xml",
        "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId>\
         <artifactId>a</artifactId><version>1</version></project>\n",
    );
    gradle_build(&workspace, "tool");
    let backend = MockSyncBackend::new(|request, _| match request.scope {
        ExtractionScope::Root => {
            assert_eq!(request.tool, BuildSystem::Maven);
            Ok(root_module("maven", &[]))
        }
        ExtractionScope::Nested => {
            assert_eq!(request.tool, BuildSystem::Gradle);
            assert_eq!(request.root, root.join("tool"));
            Ok(root_module("gradle", &[]))
        }
        ExtractionScope::Published => unreachable!(),
    });
    let options = workspace
        .options()
        .build_system(BuildSystemOverride::Maven)
        .capture_mode(CaptureMode::Disabled);
    let model = sync_locked(root, &options, None, &backend).unwrap();

    assert_eq!(model.build_system.as_deref(), Some("maven"));
    assert_eq!(backend.recorded_requests().len(), 2);
    assert!(ids(&model).contains(&":tool"), "{:?}", ids(&model));
    assert!(
        model
            .failed_builds
            .iter()
            .all(|failed| failed.path != "tool")
    );
}

/// Two builds that include each other are each synced and merged once, and
/// neither is a failure.
#[test]
fn builds_that_include_each_other_are_each_merged_once() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    for dir in [".", "a", "b"] {
        gradle_build(&workspace, dir);
    }
    let backend = MockSyncBackend::new(|request, _| {
        assert_eq!(request.tool, BuildSystem::Gradle);
        let relative = request.root.strip_prefix(root).unwrap();
        let included: &[&str] = if relative.as_os_str().is_empty() {
            &["a"]
        } else if relative == Path::new("a") {
            &["../b"]
        } else {
            assert_eq!(relative, Path::new("b"));
            &["../a"]
        };
        Ok(root_module("gradle", included))
    });
    let model = sync_locked(
        root,
        &workspace.options().capture_mode(CaptureMode::Disabled),
        None,
        &backend,
    )
    .unwrap();

    assert!(model.failed_builds.is_empty(), "{:?}", model.failed_builds);
    assert_eq!(ids(&model), [":", ":a", ":b"]);
    let requests = backend.recorded_requests();
    assert_eq!(requests.len(), 3);
    for dir in ["a", "b"] {
        assert_eq!(
            requests
                .iter()
                .filter(|request| request.root == root.join(dir))
                .count(),
            1
        );
    }
}

/// REQ-7067: a build that fails is on record once with what its tool said,
/// though two builds include it, and isn't run again.
#[test]
fn a_failed_build_two_builds_include_is_recorded_once() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    for dir in [".", "a", "b"] {
        gradle_build(&workspace, dir);
    }
    let backend = MockSyncBackend::new(|request, _| {
        assert_eq!(request.tool, BuildSystem::Gradle);
        let relative = request.root.strip_prefix(root).unwrap();
        if relative.as_os_str().is_empty() {
            Ok(root_module("gradle", &["a", "b"]))
        } else if relative == Path::new("a") {
            Ok(root_module("gradle", &["../b"]))
        } else {
            assert_eq!(relative, Path::new("b"));
            Err(SyncError::GradleFailed("broken script".into()))
        }
    });
    let model = sync_locked(
        root,
        &workspace.options().capture_mode(CaptureMode::Disabled),
        None,
        &backend,
    )
    .unwrap();

    assert_eq!(model.failed_builds.len(), 1, "{:?}", model.failed_builds);
    let failed = &model.failed_builds[0];
    assert_eq!(failed.path, "b");
    assert!(failed.error.contains("broken script"), "{}", failed.error);
    let requests = backend.recorded_requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(
        requests
            .iter()
            .filter(|request| request.root == root.join("b"))
            .count(),
        1
    );
    assert_eq!(ids(&model), [":", ":a"]);
}
