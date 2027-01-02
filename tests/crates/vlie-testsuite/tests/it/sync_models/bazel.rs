// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn bazel_partial_action_query_matches_gold() {
    let fixture = vlie_gold::layer::workspace_root().join("tests/sync-models/bazel-basic");
    let directory = tempfile::tempdir().unwrap();
    let root =
        vlie_project_model::trust::strip_verbatim_prefix(&directory.path().canonicalize().unwrap());
    for relative in [
        "MODULE.bazel",
        "app/BUILD.bazel",
        "lib/BUILD.bazel",
        "app/App.kt",
        "lib/Lib.java",
        "app.vlie-target.json",
        "lib.vlie-target.json",
    ] {
        let destination = root.join(relative);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::copy(fixture.join(relative), destination).unwrap();
    }
    let launcher = root.join(if cfg!(windows) { "bazel.exe" } else { "bazel" });
    vlie_test_support::write_executable(&launcher, "").unwrap();
    let options = SyncOptions::new(root.clone())
        .with_cache_root(root.join("cache"))
        .with_environment(SyncEnvironment::collect(
            [("PATH", root.to_str().unwrap())],
            false,
        ))
        .with_trust_policy(TrustPolicy::ClientTrusted);
    let info = format!(
        "release: release 8.9.0\nexecution_root: {}\n",
        root.display()
    );
    let events = report(&fixture, "build-events.ndjson", &root);
    let failure = report(&fixture, "action-query-stderr.txt", &root);
    let process = MockProcessRunner::new();
    let cleanup = MockProcessRunner::new();
    process.script_with(launcher, move |request| {
        match request.args.first().and_then(|arg| arg.to_str()) {
            Some("info") => Ok(ProcessOutput {
                success: true,
                code: Some(0),
                stdout: info.as_bytes().to_vec(),
                stderr: Vec::new(),
            }),
            Some("build") => {
                let bep = request
                    .args
                    .iter()
                    .find_map(|arg| arg.to_str()?.strip_prefix("--build_event_json_file="))
                    .unwrap();
                fs::write(bep, &events)?;
                Ok(ProcessOutput {
                    success: true,
                    code: Some(0),
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                })
            }
            Some("aquery") => Ok(ProcessOutput {
                success: false,
                code: Some(1),
                stdout: Vec::new(),
                stderr: failure.as_bytes().to_vec(),
            }),
            unexpected => panic!("unexpected Bazel invocation {unexpected:?}"),
        }
    });
    let backend = ProcessSyncBackend::new(&process, &cleanup);
    let mut model = backend
        .extract(
            &root,
            &options,
            BuildSystem::Bazel,
            ExtractionScope::Root,
            &BTreeMap::new(),
        )
        .unwrap()
        .config;
    assert_eq!(process.recorded_requests().len(), 3);
    assert!(cleanup.recorded_requests().is_empty());
    model.relativize_sources(&root);
    vlie_project_model::refinement::validate(&model).unwrap();
    vlie_gold::sync_model::assert_model(
        &fixture.join("model.gold"),
        serde_json::to_value(model).unwrap(),
        &root,
    );
}
