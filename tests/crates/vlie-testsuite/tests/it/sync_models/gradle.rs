// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn gradle_partial_model_matches_gold() {
    let fixture = vlie_gold::layer::workspace_root().join("tests/sync-models/gradle-basic");
    let directory = tempfile::tempdir().unwrap();
    let root =
        vlie_project_model::trust::strip_verbatim_prefix(&directory.path().canonicalize().unwrap());
    for relative in [
        "settings.gradle",
        "app/build.gradle",
        "gradle/wrapper/gradle-wrapper.properties",
        "app/src/main/java/p/App.java",
        "app/src/test/java/p/AppTest.java",
    ] {
        let destination = root.join(relative);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::copy(fixture.join(relative), destination).unwrap();
    }
    let wrapper = root.join(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "gradlew"
    });
    vlie_test_support::write_executable(&wrapper, "").unwrap();
    let options = SyncOptions::new(root.clone())
        .with_environment(SyncEnvironment::collect([("PATH", "")], false))
        .with_trust_policy(TrustPolicy::ClientTrusted);
    let model = report(&fixture, "raw-model.json", &root);
    let failure = report(&fixture, "model-stderr.txt", &root);
    let process = MockProcessRunner::new();
    let cleanup = MockProcessRunner::new();
    process.script_with(wrapper, move |request| {
        let is_model = request.args.iter().any(|arg| arg == "vlieProjectModel");
        if is_model {
            let path = request
                .current_dir
                .as_ref()
                .unwrap()
                .join(".vlie/sync-output.json");
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, &model)?;
        } else {
            assert!(request.args.iter().any(|arg| arg == "vlieGenerate"));
        }
        Ok(ProcessOutput {
            success: !is_model,
            code: Some(i32::from(is_model)),
            stdout: Vec::new(),
            stderr: if is_model {
                failure.as_bytes().to_vec()
            } else {
                Vec::new()
            },
        })
    });
    let backend = ProcessSyncBackend::new(&process, &cleanup);
    let mut model = backend
        .extract(
            &root,
            &options,
            BuildSystem::Gradle,
            ExtractionScope::Root,
            &BTreeMap::new(),
        )
        .unwrap()
        .config;
    assert_eq!(process.recorded_requests().len(), 2);
    assert!(cleanup.recorded_requests().is_empty());
    model.relativize_sources(&root);
    vlie_project_model::refinement::validate(&model).unwrap();
    vlie_gold::sync_model::assert_model(
        &fixture.join("model.gold"),
        serde_json::to_value(model).unwrap(),
        &root,
    );
}
