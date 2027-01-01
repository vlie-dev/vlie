// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_sync_core::inspection::{inspect_model, needs_automatic_sync};
use vlie_sync_core::model_file::PROJECT_CONFIG_PATH;
use vlie_sync_core::{PROJECT_CONFIG_VERSION, write_project_config};
use vlie_sync_inputs::freshness::Freshness;

#[test]
fn automatic_sync_requires_a_tool_for_a_stale_model() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    assert!(!needs_automatic_sync(root));
    std::fs::create_dir(root.join(".vlie")).unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{"version": 4, "modules": [], "build_system": "maven"}"#,
    )
    .unwrap();
    assert!(!needs_automatic_sync(root));
    std::fs::write(root.join("mvnw"), "").unwrap();
    assert!(needs_automatic_sync(root));
    let mut model = vlie_sync_core::load_project_config(root).unwrap().unwrap();
    model.model_features = vlie_sync_core::MODEL_FEATURES;
    model.build_files = Some(vlie_sync_inputs::collect_build_file_hashes(
        root,
        Some(&model),
    ));
    write_project_config(root, &model).unwrap();
    assert!(!needs_automatic_sync(root));
}

#[test]
fn published_writer_and_last_failed_run_are_visible_without_sync() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let model = serde_json::from_value(serde_json::json!({
        "version": PROJECT_CONFIG_VERSION,
        "model_features": vlie_sync_core::MODEL_FEATURES,
        "modules": [],
        "build_files": {}
    }))
    .unwrap();
    write_project_config(root, &model).unwrap();
    std::fs::write(
        root.join(".vlie/sync-run.json"),
        r#"{
        "run":"test", "request":{"build_system":"maven","build":false,"offline":false},
        "build_files":{}, "state":"failed", "error":"failed to resolve parent"
    }"#,
    )
    .unwrap();

    let report = inspect_model(root);
    assert!(report.model.unwrap().is_some());
    assert_eq!(
        report.writer_version.as_deref(),
        Some(env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(report.freshness, Some(Freshness::Current));
    assert_eq!(
        report.last_sync_failure.as_deref(),
        Some("failed to resolve parent")
    );
    assert!(!root.join(".vlie/sync.lock").exists());
}

/// The writer's version is a note beside the model: one that isn't a
/// string reads as unknown and leaves the model valid.
#[test]
fn a_malformed_writer_version_leaves_the_model_readable() {
    for version in ["7", "null", "{}"] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".vlie")).unwrap();
        std::fs::write(
            dir.path().join(PROJECT_CONFIG_PATH),
            format!(
                r#"{{"version": {PROJECT_CONFIG_VERSION}, "modules": [], "writer_version": {version}}}"#
            ),
        )
        .unwrap();
        let report = inspect_model(dir.path());
        assert!(report.model.unwrap().is_some(), "{version}");
        assert_eq!(report.writer_version, None);
    }
}
