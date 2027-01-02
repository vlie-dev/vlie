// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cross-tool build and JDK discovery contracts.

#[cfg(unix)]
mod jdk_sync;
#[cfg(unix)]
mod nested;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, atomic::AtomicBool};

use vlie_project_model::{BuildSystem, TrustPolicy, refinement::ExtractionScope};
use vlie_sync_core::driver::SyncBackend;
use vlie_sync_dispatch::{
    BuildTool, Freshness, ModelSyncOutcome, ProjectConfig, SyncCheckMode, SyncEnvironment,
    SyncError, SyncOptions, ensure_model_current, sync, sync::FullSyncBackend, sync_bazel,
    sync_gradle, sync_maven,
};

fn options(root: &Path) -> SyncOptions {
    SyncOptions::new(root.to_path_buf())
        .with_environment(SyncEnvironment::collect([("PATH", "")], false))
        .with_trust_policy(TrustPolicy::ClientUntrusted)
}

#[test]
fn dispatch_unit_unknown_backend_rejects_every_extraction_scope() {
    let root = Path::new("unused-project");
    let options = options(root);
    let hashes = BTreeMap::from([("pom.xml".into(), "digest".into())]);
    for scope in [
        ExtractionScope::Root,
        ExtractionScope::Nested,
        ExtractionScope::Published,
    ] {
        assert!(matches!(
            FullSyncBackend.extract(root, &options, BuildSystem::Unknown, scope, &hashes),
            Err(SyncError::NoBuild)
        ));
    }
}

#[test]
fn dispatch_unit_bazel_backend_preserves_target_validation_failure() {
    let root = Path::new("unused-project");
    let mut options = options(root);
    options.settings.bazel.targets = vec!["//valid:target".into(), "--invalid".into()];
    let result = FullSyncBackend.extract(
        root,
        &options,
        BuildSystem::Bazel,
        ExtractionScope::Nested,
        &BTreeMap::new(),
    );
    assert!(
        matches!(result, Err(SyncError::InvalidBazelTarget { pattern, .. }) if pattern == "--invalid")
    );
}

#[test]
fn dispatch_unit_each_backend_preserves_its_missing_launcher_error() {
    let dir = tempfile::tempdir().unwrap();
    let options = options(dir.path());
    for build_system in [BuildSystem::Gradle, BuildSystem::Maven, BuildSystem::Bazel] {
        let error = FullSyncBackend
            .extract(
                dir.path(),
                &options,
                build_system,
                ExtractionScope::Root,
                &BTreeMap::new(),
            )
            .unwrap_err();
        match build_system {
            BuildSystem::Gradle => assert!(matches!(error, SyncError::NoGradle)),
            BuildSystem::Maven => assert!(matches!(error, SyncError::NoMaven)),
            BuildSystem::Bazel => assert!(matches!(error, SyncError::NoBazel)),
            BuildSystem::Unknown => unreachable!(),
        }
    }
    assert!(!dir.path().join(".vlie").exists());
}

type SyncEntry = fn(&Path, &SyncOptions) -> Result<ProjectConfig, SyncError>;

#[test]
fn dispatch_unit_fixed_tool_overrides_other_selection_before_trust() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("pom.xml"), "<project/>").unwrap();
    for (tool, selected) in [
        (BuildTool::Gradle, "Gradle"),
        (BuildTool::Maven, "Maven"),
        (BuildTool::Bazel, "Bazel"),
    ] {
        let options = options(dir.path()).with_build_system(Some(tool));
        let entries: [(SyncEntry, &str); 4] = [
            (sync, selected),
            (sync_gradle, "Gradle"),
            (sync_maven, "Maven"),
            (sync_bazel, "Bazel"),
        ];
        for (entry, expected) in entries {
            let error = entry(dir.path(), &options).unwrap_err();
            assert!(matches!(error, SyncError::Untrusted { build_tool } if build_tool == expected));
        }
    }
    assert!(!dir.path().join(".vlie").exists());
}

#[test]
fn dispatch_unit_cancellation_short_circuits_each_sync_entry() {
    let dir = tempfile::tempdir().unwrap();
    let options = options(dir.path()).cancellable(Arc::new(AtomicBool::new(true)));
    let entries: [SyncEntry; 4] = [sync, sync_gradle, sync_maven, sync_bazel];
    for entry in entries {
        assert!(matches!(
            entry(dir.path(), &options),
            Err(SyncError::Cancelled)
        ));
    }
    assert!(!dir.path().join(".vlie").exists());
}

#[test]
fn dispatch_unit_untrusted_first_model_check_distinguishes_all_modes() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("pom.xml"), "<project/>").unwrap();
    let options = options(dir.path()).with_on_start(|_| panic!("refused sync must not start"));
    for (mode, expected) in [
        (
            SyncCheckMode::NoSync,
            ModelSyncOutcome::Skipped(Freshness::Unknown),
        ),
        (SyncCheckMode::AutoSync, ModelSyncOutcome::NotSynced),
        (
            SyncCheckMode::AutoSyncIncludingFirst,
            ModelSyncOutcome::UntrustedUnsynced {
                build_tool: "Maven",
            },
        ),
    ] {
        assert_eq!(
            ensure_model_current(dir.path(), &options, mode).unwrap(),
            expected
        );
    }
    assert!(!dir.path().join(".vlie").exists());
}

#[test]
fn dispatch_unit_untrusted_maven_packaging_is_a_no_op() {
    let dir = tempfile::tempdir().unwrap();
    let options =
        options(dir.path()).with_progress(|line| panic!("untrusted packaging reported {line}"));
    FullSyncBackend
        .package_maven_modules(dir.path(), &["core".into()], "nested-gradle", &options)
        .unwrap();
    assert!(!dir.path().join(".vlie").exists());
}

/// Each route uses its actual backend with a deterministic process port.
#[cfg(unix)]
#[test]
fn dispatch_unit_successful_routes_use_the_selected_backend_process() {
    use std::fs;
    use vlie_core::ProcessOutput;
    use vlie_sync_dispatch::sync::ProcessSyncBackend;
    use vlie_test_mocks::MockProcessRunner;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let process = MockProcessRunner::new();
    let cleanup = MockProcessRunner::new();
    let backend = ProcessSyncBackend::new(&process, &cleanup);
    let output = || ProcessOutput {
        success: true,
        code: Some(0),
        stdout: Vec::new(),
        stderr: Vec::new(),
    };
    for (system, name, launcher) in [
        (BuildSystem::Gradle, "gradle", "gradlew"),
        (BuildSystem::Maven, "maven", "mvnw"),
        (BuildSystem::Bazel, "bazel", "bazel"),
    ] {
        let project = root.join(name);
        fs::create_dir_all(&project).unwrap();
        match system {
            BuildSystem::Gradle => fs::write(project.join("settings.gradle"), "").unwrap(),
            BuildSystem::Maven => fs::write(project.join("pom.xml"), "<project/>").unwrap(),
            BuildSystem::Bazel => fs::write(project.join("MODULE.bazel"), "").unwrap(),
            BuildSystem::Unknown => unreachable!(),
        }
        let program = project.join(launcher);
        vlie_test_support::write_executable(&program, "").unwrap();
        let maven_opts = format!(
            "-Dmaven.repo.local={}",
            project.join("repository").display()
        );
        let environment = SyncEnvironment::collect(
            [
                ("PATH", project.to_str().unwrap()),
                ("MAVEN_OPTS", maven_opts.as_str()),
            ],
            false,
        );
        let options = SyncOptions::new(project.clone())
            .with_environment(environment)
            .with_trust_policy(TrustPolicy::ClientTrusted)
            .with_cache_root(cache.path().to_path_buf());
        let expected = name.to_string();
        process.script_with(&program, move |request| {
            let cwd = request.current_dir.as_ref().unwrap();
            let mut answer = output();
            if expected == "gradle" && request.args.iter().any(|arg| arg == "vlieProjectModel") {
                let path = cwd.join(".vlie/sync-output.json");
                fs::create_dir_all(path.parent().unwrap())?;
                fs::write(path, r#"{"version":4,"build_system":"gradle","modules":[]}"#)?;
            } else if expected == "maven" && request.args.iter().any(|arg| arg == "help:effective-pom") {
                let path = request.args.iter().find_map(|arg| arg.to_str()?.strip_prefix("-Doutput=")).unwrap();
                fs::write(path, format!("<project><groupId>g</groupId><artifactId>app</artifactId><version>1</version><build><directory>{}/target</directory></build></project>", cwd.display()))?;
                fs::write(cwd.join(".vlie/dependencies.txt"), "none")?;
            } else if expected == "bazel" && request.args.first().is_some_and(|arg| arg == "info") {
                answer.stdout = format!("release: release 8.9.0\nexecution_root: {}\n", cwd.display()).into_bytes();
            }
            Ok(answer)
        });
        let before = process.recorded_requests().len();
        let model = backend
            .extract(
                &project,
                &options,
                system,
                ExtractionScope::Root,
                &BTreeMap::new(),
            )
            .unwrap()
            .config;
        assert_eq!(model.build_system.as_deref(), Some(name));
        let requests = process.recorded_requests();
        assert!(requests.len() > before);
        assert!(
            requests[before..]
                .iter()
                .all(|request| request.program == program)
        );
    }
}

#[cfg(unix)]
#[test]
fn dispatch_unit_packaging_propagates_only_sync_ending_errors() {
    use parking_lot::Mutex;
    use std::io::ErrorKind;
    use vlie_core::ProcessOutput;
    use vlie_sync_dispatch::sync::ProcessSyncBackend;
    use vlie_test_mocks::MockProcessRunner;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let program = root.join("mvnw");
    vlie_test_support::write_executable(&program, "").unwrap();
    let process = MockProcessRunner::new();
    let cleanup = MockProcessRunner::new();
    let backend = ProcessSyncBackend::new(&process, &cleanup);
    let warnings = Arc::new(Mutex::new(Vec::new()));
    let received = warnings.clone();
    let options = options(&root)
        .with_trust_policy(TrustPolicy::ClientTrusted)
        .offline()
        .with_progress(move |message| received.lock().push(message.to_string()));
    let modules = ["core".to_string(), "api".to_string()];
    let package = || backend.package_maven_modules(&root, &modules, "nested-gradle", &options);
    process.script_ok(
        &program,
        ProcessOutput {
            success: true,
            code: Some(0),
            stdout: Vec::new(),
            stderr: Vec::new(),
        },
    );
    package().unwrap();
    let requests = process.recorded_requests();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request.current_dir.as_deref(), Some(root.as_path()));
    assert_eq!(request.args[0], "package");
    assert!(
        request
            .args
            .windows(2)
            .any(|pair| pair[0] == "-pl" && pair[1] == "core,api")
    );
    for argument in ["-am", "-DskipTests", "-Dmaven.javadoc.skip=true", "-o"] {
        assert!(request.args.iter().any(|arg| arg == argument));
    }
    assert!(
        warnings
            .lock()
            .iter()
            .all(|message| !message.contains("Warning:"))
    );
    process.script_ok(
        &program,
        ProcessOutput {
            success: false,
            code: Some(1),
            stdout: b"[ERROR] could not package".to_vec(),
            stderr: Vec::new(),
        },
    );
    package().unwrap();
    assert!(
        warnings
            .lock()
            .iter()
            .any(|message| message.contains("nested-gradle")
                && message.contains("could not package"))
    );
    process.script_err(&program, ErrorKind::NotFound, "launcher disappeared");
    package().unwrap();
    assert!(
        warnings
            .lock()
            .iter()
            .any(|message| message.contains("launcher disappeared"))
    );
    process.script_err(&program, ErrorKind::TimedOut, "timed out");
    assert!(matches!(
        package(),
        Err(SyncError::Timeout {
            tool: BuildTool::Maven,
            ..
        })
    ));
    assert_eq!(process.recorded_requests().len(), 4);
    assert!(cleanup.recorded_requests().is_empty());
}
