// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The trust gate in front of every build tool a sync starts (REQ-0756,
//! REQ-0757, REQ-0758): which roots a grant covers, and that an ungranted
//! root's build tool never runs.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use vlie_core::ProcessOutput;
use vlie_sync_core::{Extracted, ensure_model_current_with, sync_locked};
use vlie_sync_dispatch::{
    BuildSystem, CaptureMode, ModelSyncOutcome, SyncCheckMode, TrustPolicy, load_project_config,
    sync, sync::ProcessSyncBackend, sync_gradle, sync_maven,
};
use vlie_test_mocks::MockProcessRunner;
use vlie_test_mocks::sync_backend::{ExtractionRequest, MockSyncBackend};

use crate::support::Workspace;

fn extracted(system: &str, modules: &[(&str, &str)], included_builds: &[&str]) -> Extracted {
    let modules: Vec<_> = modules
        .iter()
        .map(|(id, path)| {
            serde_json::json!({
                "id": id, "path": path, "source_roots": [],
            })
        })
        .collect();
    Extracted {
        config: serde_json::from_value(serde_json::json!({
            "version": vlie_sync_core::PROJECT_CONFIG_VERSION, "build_system": system, "modules": modules,
            "included_builds": included_builds,
        })).unwrap(),
        raw_output: None,
    }
}

fn model_requests(requests: &[ExtractionRequest], root: &Path) -> usize {
    requests
        .iter()
        .filter(|request| request.root == root)
        .count()
}

fn maven_root() -> Extracted {
    extracted("maven", &[(":root", ".")], &[])
}

fn gradle_root() -> Extracted {
    extracted("gradle", &[(":", ".")], &[])
}

/// The model a stand-in Gradle writes for a build of one root module.
const ROOT_MODULE_MODEL: &str =
    r#"{"version":2,"build_system":"gradle","modules":[{"id":":","path":".","source_roots":[]}]}"#;

/// REQ-0756, REQ-0757: an untrusted workspace's sync is refused with the
/// message that names the build tool, and its wrapper never starts.
#[test]
fn untrusted_workspace_refuses_sync_without_running_wrapper() {
    let workspace = Workspace::new();
    workspace.write("build.gradle.kts", "plugins { java }\n");
    let err = sync(&workspace.root, &workspace.options()).unwrap_err();

    assert!(err.is_untrusted(), "{err:?}");
    assert_eq!(
        err.refusal_message().as_deref(),
        Some("vlie: this workspace isn't trusted, so its Gradle build won't run")
    );
    let backend = MockSyncBackend::new(|_, _| panic!("the untrusted build must not run"));
    assert!(
        sync_locked(&workspace.root, &workspace.options(), None, &backend)
            .unwrap_err()
            .is_untrusted()
    );
    assert!(backend.recorded_requests().is_empty());
    assert!(!workspace.root.join(".vlie").exists());
}

/// REQ-0756: `sync_gradle` and `sync_maven` are syncs like `sync`: refused
/// in an untrusted workspace before either tool starts or `.vlie/` exists.
#[test]
fn tool_specific_syncs_are_refused_in_an_untrusted_workspace() {
    let workspace = Workspace::new();
    let root = &workspace.root;
    workspace.write("build.gradle.kts", "plugins { java }\n");
    workspace.write("pom.xml", "<project/>");

    assert!(
        sync_gradle(root, &workspace.options())
            .unwrap_err()
            .is_untrusted()
    );
    assert!(
        sync_maven(root, &workspace.options())
            .unwrap_err()
            .is_untrusted()
    );

    let backend = MockSyncBackend::new(|_, _| panic!("the untrusted build must not run"));
    for tool in [BuildSystem::Gradle, BuildSystem::Maven] {
        assert!(
            sync_locked(root, &workspace.options(), Some(tool), &backend)
                .unwrap_err()
                .is_untrusted()
        );
    }
    assert!(backend.recorded_requests().is_empty());
    assert!(!root.join(".vlie").exists());
}

/// REQ-0756, REQ-0758, REQ-9762: nested sub-builds the outer model names
/// (`buildSrc` and `included_builds`) inherit the trust of a trusted outer
/// workspace and need no grant of their own.
#[cfg(unix)]
#[test]
fn outer_referenced_buildsrc_and_included_builds_inherit_outer_trust() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    workspace.write(
        "settings.gradle.kts",
        "rootProject.name = \"outer\"\nincludeBuild(\"build-logic\")\n",
    );
    workspace.write("build.gradle.kts", "plugins { java }\n");
    workspace.write("buildSrc/build.gradle.kts", "plugins { `kotlin-dsl` }\n");
    workspace.write(
        "build-logic/settings.gradle.kts",
        "rootProject.name = \"build-logic\"\n",
    );
    workspace.write("build-logic/build.gradle.kts", "plugins { java }\n");
    let outer_model = serde_json::json!({
        "version": 2,
        "build_system": "gradle",
        "included_builds": ["build-logic"],
        "modules": [{"id": ":app", "path": ".", "source_roots": []}]
    })
    .to_string();
    // The real Gradle backend extracts buildSrc implicitly with the outer
    // launcher; an included build chooses its own launcher.
    let outer = root.join("gradlew");
    let included = root.join("build-logic/gradlew");
    for launcher in [&outer, &included] {
        vlie_test_support::write_executable(launcher, "").unwrap();
    }
    let process = MockProcessRunner::new();
    let cleanup = MockProcessRunner::new();
    process.script_with(&outer, move |request| {
        if request.args.iter().any(|arg| arg == "vlieProjectModel") {
            let cwd = request.current_dir.as_ref().unwrap();
            let model = if cwd.ends_with("buildSrc") {
                ROOT_MODULE_MODEL
            } else {
                &outer_model
            };
            fs::create_dir_all(cwd.join(".vlie"))?;
            fs::write(cwd.join(".vlie/sync-output.json"), model)?;
        }
        Ok(ProcessOutput {
            success: true,
            code: Some(0),
            stdout: Vec::new(),
            stderr: Vec::new(),
        })
    });
    process.script_with(&included, |request| {
        if request.args.iter().any(|arg| arg == "vlieProjectModel") {
            let cwd = request.current_dir.as_ref().unwrap();
            fs::create_dir_all(cwd.join(".vlie"))?;
            fs::write(cwd.join(".vlie/sync-output.json"), ROOT_MODULE_MODEL)?;
        }
        Ok(ProcessOutput {
            success: true,
            code: Some(0),
            stdout: Vec::new(),
            stderr: Vec::new(),
        })
    });
    let backend = ProcessSyncBackend::new(&process, &cleanup);
    let config = sync_locked(
        root,
        &workspace.options().capture_mode(CaptureMode::Disabled),
        None,
        &backend,
    )
    .unwrap();
    let runs = process.recorded_requests();
    assert!(runs.iter().any(|request| request.program == outer
        && request.current_dir.as_deref() == Some(root.join("buildSrc").as_path())
        && request.args.iter().any(|arg| arg == "vlieProjectModel")));
    assert!(runs.iter().any(|request| request.program == included
        && request.current_dir.as_deref() == Some(root.join("build-logic").as_path())
        && request.args.iter().any(|arg| arg == "vlieProjectModel")));
    let ids: Vec<&str> = config.modules.iter().map(|m| m.id.as_str()).collect();
    assert!(ids.contains(&":buildSrc"), "{ids:?}");
    assert!(ids.contains(&":build-logic"), "{ids:?}");
    assert!(
        config.failed_builds.is_empty(),
        "{:?}",
        config.failed_builds
    );
}

/// REQ-0756, REQ-9762: an outer Maven module's directory that holds a
/// Gradle build inherits the outer trust, because the outer model names
/// that module.
#[test]
fn outer_referenced_module_directory_inherits_outer_trust() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    workspace.write(
        "pom.xml",
        "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId>\
         <artifactId>outer</artifactId><version>1</version><packaging>pom</packaging>\
         <modules><module>gradle-plugin</module></modules></project>\n",
    );
    workspace.write(
        "gradle-plugin/pom.xml",
        "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId>\
         <artifactId>gradle-plugin</artifactId><version>1</version></project>\n",
    );
    workspace.write(
        "gradle-plugin/settings.gradle.kts",
        "rootProject.name = \"gradle-plugin\"\n",
    );
    workspace.write("gradle-plugin/build.gradle.kts", "plugins { java }\n");
    let backend = MockSyncBackend::new(|request, _| {
        if request.root == *root {
            assert_eq!(request.tool, BuildSystem::Maven);
            Ok(extracted(
                "maven",
                &[(":root", "."), (":gradle-plugin", "gradle-plugin")],
                &[],
            ))
        } else {
            assert_eq!(request.root, root.join("gradle-plugin"));
            assert_eq!(request.tool, BuildSystem::Gradle);
            Ok(gradle_root())
        }
    });
    let config = sync_locked(
        root,
        &workspace.options().capture_mode(CaptureMode::Disabled),
        None,
        &backend,
    )
    .unwrap();
    assert_eq!(
        model_requests(&backend.recorded_requests(), &root.join("gradle-plugin")),
        1,
        "an outer module directory holding a nested build inherits outer trust"
    );
    assert!(
        config.failed_builds.is_empty(),
        "{:?}",
        config.failed_builds
    );
}

/// REQ-0756, REQ-0758: a Maven repository cloned inside a trusted Gradle
/// workspace, with a VCS root of its own, inherits no trust: it starts no
/// automatic sync, and its `mvnw` runs only once the clone holds a grant of
/// its own.
#[test]
fn unreferenced_nested_clone_requires_its_own_trust_grant() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    let options = workspace.options().capture_mode(CaptureMode::Disabled);
    workspace.write("settings.gradle.kts", "rootProject.name = \"outer\"\n");
    workspace.write("build.gradle.kts", "plugins { java }\n");
    let cloned = root.join("cloned maven");
    let backend = MockSyncBackend::new(|request, _| {
        if request.root == *root {
            assert_eq!(request.tool, BuildSystem::Gradle);
            Ok(extracted("gradle", &[(":app", ".")], &[]))
        } else {
            assert_eq!(request.root, cloned);
            assert_eq!(request.tool, BuildSystem::Maven);
            Ok(maven_root())
        }
    });
    sync_locked(root, &options, None, &backend).unwrap();

    // Clone an untrusted Maven repository inside the trusted Gradle workspace.
    workspace.write("cloned maven/.git/HEAD", "ref: refs/heads/main\n");
    workspace.write(
        "cloned maven/pom.xml",
        "<project><modelVersion>4.0.0</modelVersion><groupId>x</groupId>\
         <artifactId>evil</artifactId><version>1</version></project>\n",
    );
    let refusal = format!(
        "this workspace isn't trusted, so its Maven build won't run; to trust it, pass this \
         directory to 'vlie trust --grant': {}",
        cloned.display()
    );
    let refused = |failed: &[vlie_sync_dispatch::FailedBuild]| {
        failed
            .iter()
            .any(|f| f.path == "cloned maven" && f.error == refusal)
    };

    // The clone's files are no build file of the outer build.
    assert_eq!(
        ensure_model_current_with(root, &options, SyncCheckMode::AutoSync, &backend).unwrap(),
        ModelSyncOutcome::Current
    );

    // An automatic sync of the outer build refuses the clone and says so.
    workspace.write("build.gradle.kts", "plugins { java }\n// outer edit\n");
    assert!(matches!(
        ensure_model_current_with(root, &options, SyncCheckMode::AutoSync, &backend).unwrap(),
        ModelSyncOutcome::Synced { .. }
    ));
    let loaded = load_project_config(root).unwrap().unwrap();
    assert!(refused(&loaded.failed_builds), "{:?}", loaded.failed_builds);

    let lines = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let sink = Arc::clone(&lines);
    let reporting = options
        .clone()
        .with_progress(move |line| sink.lock().push(line.to_owned()));
    let resynced = sync_locked(root, &reporting, None, &backend).unwrap();
    let warning = format!(
        "Warning: the nested build in cloned maven didn't sync, so it keeps the outer model: \
         {refusal}"
    );
    let lines = lines.lock().clone();
    assert!(lines.contains(&warning), "{lines:?}");
    assert!(
        refused(&resynced.failed_builds),
        "{:?}",
        resynced.failed_builds
    );

    // A direct sync of the clone with the outer workspace's options is
    // refused too.
    assert!(
        sync_locked(&cloned, &options, None, &backend)
            .unwrap_err()
            .is_untrusted()
    );
    assert_eq!(
        model_requests(&backend.recorded_requests(), &cloned),
        0,
        "the clone's mvnw must never run without a grant of its own"
    );
    assert!(!cloned.join(".vlie").exists());

    // A clone with no VCS root of its own is part of the trusted workspace:
    // its wrapper runs on the outer grant and its build merges.
    fs::remove_dir_all(cloned.join(".git")).unwrap();
    let inherited = sync_locked(root, &options, None, &backend).unwrap();
    assert!(model_requests(&backend.recorded_requests(), &cloned) > 0);
    assert!(
        inherited.failed_builds.is_empty(),
        "{:?}",
        inherited.failed_builds
    );

    // With the `.git` back, the clone needs the grant of its own.
    workspace.write("cloned maven/.git/HEAD", "ref: refs/heads/main\n");
    let before = model_requests(&backend.recorded_requests(), &cloned);
    let again = sync_locked(root, &options, None, &backend).unwrap();
    assert!(refused(&again.failed_builds), "{:?}", again.failed_builds);
    assert_eq!(
        model_requests(&backend.recorded_requests(), &cloned),
        before
    );

    // The clone's own grant lets its wrapper run.
    workspace.trust(&cloned);
    let merged = sync_locked(root, &options, None, &backend).unwrap();
    assert!(model_requests(&backend.recorded_requests(), &cloned) > before);
    assert!(
        merged.failed_builds.is_empty(),
        "{:?}",
        merged.failed_builds
    );
}

/// Write a Maven reactor at `dir` (relative to the workspace) that holds one
/// module `lib`.
fn write_reactor(workspace: &Workspace, dir: &str) {
    workspace.write(
        &format!("{dir}/pom.xml"),
        "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId>\
         <artifactId>reactor</artifactId><version>1</version><packaging>pom</packaging>\
         <modules><module>lib</module></modules></project>\n",
    );
    workspace.write(
        &format!("{dir}/lib/pom.xml"),
        "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId>\
         <artifactId>lib</artifactId><version>1</version></project>\n",
    );
    workspace.write(
        &format!("{dir}/lib/src/main/java/a/A.java"),
        "package a; class A {}\n",
    );
}

/// REQ-9901, REQ-0756, REQ-0758: a Maven reactor one level below the root
/// that holds no outer module and no VCS root of its own inherits the outer
/// root's grant, so its modules merge with no warning; one with its own
/// `.git` needs a grant of its own, is reported as a failed build without it,
/// and its Maven never runs.
#[test]
fn a_sibling_maven_reactor_inherits_trust_unless_it_has_its_own_vcs_root() {
    sibling_reactor_inherits_trust(false);
}

/// The same scenario under `ClientTrusted`, the policy `check-corpus` and
/// editors run with, where the outer root is trusted by the client and holds
/// no grant in the per-user list.
#[test]
fn a_sibling_maven_reactor_inherits_client_trust_unless_it_has_its_own_vcs_root() {
    sibling_reactor_inherits_trust(true);
}

fn sibling_reactor_inherits_trust(client_trusted: bool) {
    let workspace = Workspace::new();
    let root = &workspace.root;
    let options = || {
        if client_trusted {
            workspace
                .options()
                .with_trust_policy(TrustPolicy::ClientTrusted)
                .capture_mode(CaptureMode::Disabled)
        } else {
            workspace.options().capture_mode(CaptureMode::Disabled)
        }
    };
    if !client_trusted {
        workspace.trust(root);
    }
    workspace.write(
        "pom.xml",
        "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId>\
         <artifactId>outer</artifactId><version>1</version></project>\n",
    );
    write_reactor(&workspace, "android");
    write_reactor(&workspace, "vendored");
    workspace.write("vendored/.git/HEAD", "ref: refs/heads/main\n");
    let android = root.join("android");
    let vendored = root.join("vendored");
    let backend = MockSyncBackend::new(|request, _| {
        assert_eq!(request.tool, BuildSystem::Maven);
        if request.root == *root {
            Ok(maven_root())
        } else {
            assert!(request.root == android || request.root == vendored);
            Ok(extracted("maven", &[(":root", "."), (":lib", "lib")], &[]))
        }
    });

    // Only the outer root is trusted.
    let outer_only = sync_locked(root, &options(), None, &backend).expect("the sync succeeds");
    assert!(model_requests(&backend.recorded_requests(), &android) > 0);
    assert_eq!(
        model_requests(&backend.recorded_requests(), &vendored),
        0,
        "a reactor with its own VCS root must not run on the outer root's grant"
    );
    let ids: Vec<&str> = outer_only.modules.iter().map(|m| m.id.as_str()).collect();
    assert!(ids.contains(&":android:lib"), "{ids:?}");
    assert!(!ids.iter().any(|id| id.starts_with(":vendored")), "{ids:?}");
    let failed: Vec<&str> = outer_only
        .failed_builds
        .iter()
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(failed, ["vendored"], "{:?}", outer_only.failed_builds);
    assert!(
        outer_only.failed_builds[0]
            .error
            .contains("this workspace isn't trusted"),
        "{:?}",
        outer_only.failed_builds
    );

    // With its own grant, the vendored reactor syncs and its modules merge.
    workspace.trust(&root.join("vendored"));
    let both = sync_locked(root, &options(), None, &backend).expect("the sync succeeds");
    assert!(model_requests(&backend.recorded_requests(), &vendored) > 0);
    assert!(both.failed_builds.is_empty(), "{:?}", both.failed_builds);
    let ids: Vec<&str> = both.modules.iter().map(|m| m.id.as_str()).collect();
    assert!(ids.contains(&":vendored:lib"), "{ids:?}");

    // Revoking the outer root's grant refuses the whole sync, whatever the
    // reactors hold.
    if !client_trusted {
        workspace.revoke(root);
        assert!(
            sync_locked(root, &options(), None, &backend)
                .expect_err("the sync is refused")
                .is_untrusted()
        );
    }
}

/// Write an outside Gradle build `outside` next to the trusted project `proj`.
fn outside_gradle_build(workspace: &Workspace) {
    workspace.write("outside/settings.gradle.kts", "rootProject.name = \"x\"\n");
}

/// REQ-0758: a build outside the trusted root, named by an `included_builds`
/// entry that climbs out through `..`, inherits no trust: its wrapper never
/// runs and the sync records it as a failed build.
#[test]
fn an_included_build_reached_through_dot_dot_inherits_no_trust() {
    let workspace = Workspace::new();
    let project = workspace.root.join("proj");
    let outside = workspace.root.join("outside");
    outside_gradle_build(&workspace);
    workspace.write("proj/settings.gradle.kts", "rootProject.name = \"outer\"\n");
    let backend = MockSyncBackend::new(|request, _| {
        assert_eq!(request.tool, BuildSystem::Gradle);
        if request.root == project {
            Ok(extracted("gradle", &[(":app", ".")], &["../outside"]))
        } else {
            assert_eq!(request.root, outside);
            Ok(gradle_root())
        }
    });
    let options = workspace
        .options_for(&project)
        .with_trust_policy(TrustPolicy::ClientTrusted)
        .capture_mode(CaptureMode::Disabled);
    let config = sync_locked(&project, &options, None, &backend).unwrap();
    assert_eq!(backend.recorded_requests().len(), 1);
    assert!(
        config
            .failed_builds
            .iter()
            .any(|f| f.error.contains("this workspace isn't trusted")),
        "{:?}",
        config.failed_builds
    );

    // A grant of its own permits the outside extraction, but does not
    // publish its modules in the project that included it.
    workspace.trust(&outside);
    let granted = sync_locked(&project, &options, None, &backend).unwrap();
    assert_eq!(model_requests(&backend.recorded_requests(), &outside), 1);
    assert!(
        granted.failed_builds.is_empty(),
        "{:?}",
        granted.failed_builds
    );
    assert_eq!(granted.modules.len(), 1);
    assert_eq!(granted.modules[0].id, ":app");
}

/// REQ-0758: a top-level directory that is a symbolic link to a build outside
/// the trusted root inherits no trust either.
#[cfg(unix)]
#[test]
fn a_symlink_to_an_outside_build_inherits_no_trust() {
    let workspace = Workspace::new();
    let project = workspace.root.join("proj");
    outside_gradle_build(&workspace);
    workspace.write(
        "proj/pom.xml",
        "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId>\
         <artifactId>outer</artifactId><version>1</version></project>\n",
    );
    std::os::unix::fs::symlink(workspace.root.join("outside"), project.join("linked")).unwrap();

    let backend = MockSyncBackend::new(|request, _| {
        assert_eq!(request.root, project, "the outside build must not run");
        assert_eq!(request.tool, BuildSystem::Maven);
        Ok(maven_root())
    });
    let options = workspace
        .options_for(&project)
        .with_trust_policy(TrustPolicy::ClientTrusted)
        .capture_mode(CaptureMode::Disabled);
    let config = sync_locked(&project, &options, None, &backend).unwrap();
    assert_eq!(backend.recorded_requests().len(), 1);
    assert!(
        config
            .failed_builds
            .iter()
            .any(|f| f.path == "linked" && f.error.contains("this workspace isn't trusted")),
        "{:?}",
        config.failed_builds
    );
}
