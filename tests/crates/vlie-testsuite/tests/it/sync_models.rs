// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Report-driven build-sync model golds. The simulated tool serves the
//! recorded reports while the real backend reads and assembles the model.

mod bazel;
mod gradle;

use std::{collections::BTreeMap, fs, path::Path};

use vlie_core::ProcessOutput;
use vlie_project_model::{BuildSystem, TrustPolicy, refinement::ExtractionScope};
use vlie_sync_core::{SyncBackend, SyncEnvironment, SyncOptions};
use vlie_sync_dispatch::sync::ProcessSyncBackend;
use vlie_test_mocks::MockProcessRunner;

fn report(fixture: &Path, file: &str, workspace: &Path) -> String {
    fs::read_to_string(fixture.join(file))
        .unwrap()
        .replace("{{workspace}}", &workspace.to_string_lossy())
}

#[test]
fn maven_reactor_sync_model_matches_gold() {
    let fixture = vlie_gold::layer::workspace_root().join("tests/sync-models/maven-reactor");
    let directory = tempfile::tempdir().unwrap();
    let root =
        vlie_project_model::trust::strip_verbatim_prefix(&directory.path().canonicalize().unwrap());
    for relative in ["pom.xml", "lib/pom.xml", "app/pom.xml"] {
        let destination = root.join(relative);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::copy(fixture.join(relative), destination).unwrap();
    }
    let wrapper = root.join(if cfg!(windows) { "mvnw.cmd" } else { "mvnw" });
    vlie_test_support::write_executable(&wrapper, "").unwrap();
    let repo = root.join("repository");
    let maven_opts = format!("-Dmaven.repo.local={}", repo.display());
    let options = SyncOptions::new(root.clone())
        .with_environment(SyncEnvironment::collect(
            [("PATH", ""), ("MAVEN_OPTS", maven_opts.as_str())],
            false,
        ))
        .with_trust_policy(TrustPolicy::ClientTrusted);
    let xml = report(&fixture, "effective-pom.xml", &root);
    let reports = [
        (
            root.clone(),
            report(&fixture, "empty-dependencies.txt", &root),
        ),
        (
            root.join("lib"),
            report(&fixture, "empty-dependencies.txt", &root),
        ),
        (
            root.join("app"),
            report(&fixture, "app-dependencies.txt", &root),
        ),
    ];
    let process = MockProcessRunner::new();
    let cleanup = MockProcessRunner::new();
    process.script_with(wrapper, move |request| {
        let args: Vec<_> = request
            .args
            .iter()
            .map(|arg| arg.to_string_lossy())
            .collect();
        let mut stdout = Vec::new();
        match args.first().map(|arg| arg.as_ref()) {
            Some("help:effective-pom") => {
                assert!(args.iter().any(|arg| arg == "dependency:list"));
                assert!(
                    args.windows(2).any(|pair| pair[0] == "process-test-sources"
                        && pair[1] == "-Dmaven.main.skip=true")
                );
                let path = args
                    .iter()
                    .find_map(|arg| arg.strip_prefix("-Doutput="))
                    .unwrap();
                fs::write(path, &xml)?;
                let dependency_file = args
                    .iter()
                    .find_map(|arg| arg.strip_prefix("-DoutputFile="))
                    .unwrap();
                for (module, text) in &reports {
                    let path = module.join(dependency_file);
                    fs::create_dir_all(path.parent().unwrap())?;
                    fs::write(path, text)?;
                }
            }
            Some("help:evaluate") => {
                assert!(
                    args.iter()
                        .any(|arg| arg == "-Dexpression=settings.localRepository")
                );
                stdout = format!("{}\n", repo.display()).into_bytes();
            }
            unexpected => panic!("unexpected Maven invocation {unexpected:?}"),
        }
        Ok(ProcessOutput {
            success: true,
            code: Some(0),
            stdout,
            stderr: Vec::new(),
        })
    });
    let backend = ProcessSyncBackend::new(&process, &cleanup);
    let extracted = backend
        .extract(
            &root,
            &options,
            BuildSystem::Maven,
            ExtractionScope::Root,
            &BTreeMap::new(),
        )
        .unwrap();
    assert_eq!(process.recorded_requests().len(), 2);
    let mut model = extracted.config;
    assert!(model.failed_builds.is_empty());
    model.relativize_sources(&root);
    vlie_project_model::refinement::validate(&model).unwrap();
    vlie_gold::sync_model::assert_model(
        &fixture.join("model.gold"),
        serde_json::to_value(model).unwrap(),
        &root,
    );
}
