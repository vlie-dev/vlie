// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;
use vlie_project_model::detector::{DetectedBuildSystem, detect_project, enclosing_workspace};
use vlie_sync_core::{
    BuildTool, ProjectConfig, SyncError, SyncOptions, needs_first_sync, untrusted_refusal,
};
use vlie_sync_dispatch::sync_bazel as sync;
use vlie_sync_inputs::hashes::collect_build_file_hashes;

fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn trusted_options(root: &Path) -> SyncOptions {
    SyncOptions::new(root.to_path_buf())
        .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted)
}

/// REQ-9519: Bazel workspace markers (`MODULE.bazel`, `WORKSPACE.bazel`,
/// `WORKSPACE`) are detected for convention discovery, enclosing workspace,
/// first-sync prompting, and build-file hashing.
#[test]
fn detects_bazel_workspace_markers_and_hashes_build_files() {
    for marker in ["MODULE.bazel", "WORKSPACE.bazel", "WORKSPACE"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_file(&root.join(marker), "");
        write_file(&root.join("app/BUILD.bazel"), "");
        write_file(&root.join("tools/defs.bzl"), "");
        write_file(&root.join("bazel-rules/java.bzl"), "");
        write_file(&root.join("bazel-bin/ignored/BUILD"), "");

        let detected = detect_project(root).expect("Bazel workspace detected");
        assert_eq!(detected.build_system, DetectedBuildSystem::Bazel);
        assert!(needs_first_sync(root));

        let nested = root.join("app/src/main/java");
        fs::create_dir_all(&nested).unwrap();
        assert_eq!(enclosing_workspace(&nested).as_deref(), Some(root));

        let hashes = collect_build_file_hashes(root, None);
        assert!(hashes.contains_key(marker), "missing {marker}: {hashes:?}");
        assert!(hashes.contains_key("app/BUILD.bazel"), "{hashes:?}");
        assert!(hashes.contains_key("tools/defs.bzl"), "{hashes:?}");
        assert!(hashes.contains_key("bazel-rules/java.bzl"), "{hashes:?}");
        assert!(
            !hashes.keys().any(|k| k.starts_with("bazel-bin")),
            "bazel-bin must be pruned: {hashes:?}"
        );
    }
}

/// REQ-0756, REQ-0757, REQ-9519: an untrusted Bazel workspace refuses sync
/// with a message naming Bazel and runs no build tool.
#[test]
fn untrusted_bazel_workspace_refuses_sync() {
    let dir = tempfile::tempdir().unwrap();
    let trust_dir = tempfile::tempdir().unwrap();
    write_file(&dir.path().join("MODULE.bazel"), "");

    let options = SyncOptions::new(dir.path().to_path_buf())
        .with_trust_config_dir(trust_dir.path().to_path_buf());
    let err = sync(dir.path(), &options).unwrap_err();
    assert!(matches!(
        err,
        SyncError::Untrusted {
            build_tool: "Bazel"
        }
    ));
    assert!(untrusted_refusal(dir.path()).contains("Bazel"));
}

/// REQ-9521: distinct Bazel target-pattern scopes (configured or CLI-overridden)
/// produce distinct `settings_digest`, `SyncRequest`, and sibling-worktree
/// template `BuildFingerprint` values, and changing `[sync.bazel].targets` in
/// `.vlie.toml` marks a published `.vlie/project.json` stale.
#[test]
fn bazel_target_scope_affects_request_fingerprint_and_published_model_freshness() {
    use vlie_project_model::wrapper::BuildSystem;
    use vlie_sync_core::fingerprint::Inputs;
    use vlie_sync_core::model_file::write_project_config;
    use vlie_sync_core::run::SyncRequest;
    use vlie_sync_inputs::freshness::{Freshness, model_freshness};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_file(&root.join("MODULE.bazel"), "module(name = \"scoped\")\n");
    write_file(
        &root.join(".vlie.toml"),
        "[sync.bazel]\ntargets = [\"//services/...\"]\n",
    );

    let base = trusted_options(root);
    let configured_services = base.configured(root).unwrap();
    let cli_api = base
        .clone()
        .with_bazel_targets(vec!["//api/...".to_owned()])
        .configured(root)
        .unwrap();
    let cli_same_as_configured = base
        .with_bazel_targets(vec!["//services/...".to_owned()])
        .configured(root)
        .unwrap();

    // Effective scope feeds `settings_digest`, `SyncRequest::of`, and template `BuildFingerprint`.
    assert_eq!(
        configured_services.settings_digest(),
        cli_same_as_configured.settings_digest()
    );
    assert_ne!(
        configured_services.settings_digest(),
        cli_api.settings_digest()
    );
    assert_eq!(
        SyncRequest::of(BuildSystem::Bazel, &configured_services),
        SyncRequest::of(BuildSystem::Bazel, &cli_same_as_configured)
    );
    assert_ne!(
        SyncRequest::of(BuildSystem::Bazel, &configured_services),
        SyncRequest::of(BuildSystem::Bazel, &cli_api)
    );

    let fp_services = Inputs::gather(root, BuildTool::Bazel, &configured_services)
        .unwrap()
        .fingerprint();
    let fp_same = Inputs::gather(root, BuildTool::Bazel, &cli_same_as_configured)
        .unwrap()
        .fingerprint();
    let fp_api = Inputs::gather(root, BuildTool::Bazel, &cli_api)
        .unwrap()
        .fingerprint();
    assert_eq!(fp_services, fp_same);
    assert_ne!(fp_services, fp_api);

    // Changing `[sync.bazel].targets` in `.vlie.toml` marks a published model stale.
    let mut model: ProjectConfig =
        serde_json::from_str(r#"{"version":4,"build_system":"bazel","modules":[]}"#).unwrap();
    model.model_features = vlie_sync_core::MODEL_FEATURES;
    model.build_files = Some(collect_build_file_hashes(root, None));
    write_project_config(root, &model).unwrap();
    assert_eq!(model_freshness(root, &model), Freshness::Current);

    write_file(
        &root.join(".vlie.toml"),
        "[sync.bazel]\ntargets = [\"//api/...\"]\n",
    );
    assert!(
        matches!(model_freshness(root, &model), Freshness::Stale { .. }),
        "changing [sync.bazel].targets must mark the published model stale"
    );
}
