// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The trust gate in front of every build tool a sync starts (REQ-0756,
//! REQ-0757, REQ-0758): which roots a grant covers, and that an ungranted
//! root's build tool never runs.

use std::fs;
use std::sync::{Arc, Mutex};

use vlie_project::{
    ModelSyncOutcome, SyncCheckMode, TrustPolicy, ensure_model_current, load_project_config, sync,
    sync_gradle, sync_maven,
};

use crate::support::{
    EMPTY_GRADLE_MODEL, Workspace, gradle_wrapper, line_count, maven_wrapper, write_script,
};

/// The model a stand-in Gradle writes for a build of one root module.
const ROOT_MODULE_MODEL: &str =
    r#"{"version":2,"build_system":"gradle","modules":[{"id":":","path":".","source_roots":[]}]}"#;

/// REQ-0756, REQ-0757: an untrusted workspace's sync is refused with the
/// message that names the build tool, and its wrapper never starts.
#[test]
fn untrusted_workspace_refuses_sync_without_running_wrapper() {
    let workspace = Workspace::new();
    let marker = workspace.root.join("ran.marker");
    workspace.write("build.gradle.kts", "plugins { java }\n");
    write_script(
        &workspace.root.join("gradlew"),
        &format!("touch '{}'\n", marker.display()),
    );

    let err = sync(&workspace.root, &workspace.options()).unwrap_err();

    assert!(err.is_untrusted(), "{err:?}");
    assert_eq!(
        err.refusal_message().as_deref(),
        Some("vlie: this workspace isn't trusted, so its Gradle build won't run")
    );
    assert!(!marker.exists(), "untrusted wrapper must never execute");
}

/// REQ-0756: `sync_gradle` and `sync_maven` are syncs like `sync`: refused
/// in an untrusted workspace before either tool starts or `.vlie/` exists.
#[test]
fn tool_specific_syncs_are_refused_in_an_untrusted_workspace() {
    let workspace = Workspace::new();
    let root = &workspace.root;
    let runs = root.join("runs.txt");
    workspace.write("build.gradle.kts", "plugins { java }\n");
    workspace.write("pom.xml", "<project/>");
    gradle_wrapper(root, &runs, "", EMPTY_GRADLE_MODEL);
    maven_wrapper(root, &runs, "", &["."]);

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

    assert_eq!(line_count(&runs), 0, "an untrusted build must not run");
    assert!(!root.join(".vlie").exists());
}

/// REQ-0756, REQ-0758, REQ-9762: nested sub-builds the outer model names
/// (`buildSrc` and `included_builds`) inherit the trust of a trusted outer
/// workspace and need no grant of their own.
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
    let buildsrc_ran = root.join("buildsrc-ran.marker");
    let included_ran = root.join("included-ran.marker");
    let outer_model = serde_json::json!({
        "version": 2,
        "build_system": "gradle",
        "included_builds": ["build-logic"],
        "modules": [{"id": ":app", "path": ".", "source_roots": []}]
    });
    // The outer `gradlew` runs for the root and for `buildSrc`; `build-logic`
    // has a wrapper of its own.
    write_script(
        &root.join("gradlew"),
        &format!(
            "case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
             mkdir -p .vlie\n\
             case \"$(pwd)\" in\n\
               */buildSrc)\n\
                 touch '{}'\n\
                 printf '%s' '{ROOT_MODULE_MODEL}' > .vlie/sync-output.json\n\
                 ;;\n\
               *)\n\
                 printf '%s' '{outer_model}' > .vlie/sync-output.json\n\
                 ;;\n\
             esac\n",
            buildsrc_ran.display()
        ),
    );
    gradle_wrapper(
        &root.join("build-logic"),
        &root.join("included-runs.txt"),
        &format!("touch '{}'", included_ran.display()),
        ROOT_MODULE_MODEL,
    );

    let config = sync(root, &workspace.options()).unwrap();

    assert!(buildsrc_ran.exists(), "buildSrc should inherit outer trust");
    assert!(
        included_ran.exists(),
        "included_builds inside outer root should inherit outer trust"
    );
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
    let plugin_runs = root.join("plugin-runs.txt");
    maven_wrapper(
        root,
        &root.join("outer-runs.txt"),
        "",
        &[".", "gradle-plugin"],
    );
    gradle_wrapper(
        &root.join("gradle-plugin"),
        &plugin_runs,
        "",
        ROOT_MODULE_MODEL,
    );

    let config = sync(root, &workspace.options()).unwrap();

    assert_eq!(
        line_count(&plugin_runs),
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
    let options = workspace.options();
    workspace.write("settings.gradle.kts", "rootProject.name = \"outer\"\n");
    workspace.write("build.gradle.kts", "plugins { java }\n");
    gradle_wrapper(
        root,
        &root.join("outer-runs.txt"),
        "",
        r#"{"version":2,"build_system":"gradle","modules":[{"id":":app","path":".","source_roots":[]}]}"#,
    );
    sync(root, &options).unwrap();

    // Clone an untrusted Maven repository inside the trusted Gradle workspace.
    let cloned = root.join("cloned maven");
    workspace.write("cloned maven/.git/HEAD", "ref: refs/heads/main\n");
    workspace.write(
        "cloned maven/pom.xml",
        "<project><modelVersion>4.0.0</modelVersion><groupId>x</groupId>\
         <artifactId>evil</artifactId><version>1</version></project>\n",
    );
    let clone_runs = root.join("clone-runs.txt");
    maven_wrapper(&cloned, &clone_runs, "", &["."]);
    let refusal = format!(
        "this workspace isn't trusted, so its Maven build won't run; to trust it, pass this \
         directory to 'vlie trust --grant': {}",
        cloned.display()
    );
    let refused = |failed: &[vlie_project::FailedBuild]| {
        failed
            .iter()
            .any(|f| f.path == "cloned maven" && f.error == refusal)
    };

    // The clone's files are no build file of the outer build.
    assert_eq!(
        ensure_model_current(root, &options, SyncCheckMode::AutoSync).unwrap(),
        ModelSyncOutcome::Current
    );

    // An automatic sync of the outer build refuses the clone and says so.
    workspace.write("build.gradle.kts", "plugins { java }\n// outer edit\n");
    assert!(matches!(
        ensure_model_current(root, &options, SyncCheckMode::AutoSync).unwrap(),
        ModelSyncOutcome::Synced { .. }
    ));
    let loaded = load_project_config(root).unwrap().unwrap();
    assert!(refused(&loaded.failed_builds), "{:?}", loaded.failed_builds);

    let lines = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&lines);
    let reporting = options
        .clone()
        .with_progress(move |line| sink.lock().unwrap().push(line.to_owned()));
    let resynced = sync(root, &reporting).unwrap();
    let warning = format!(
        "Warning: the nested build in cloned maven didn't sync, so it keeps the outer model: \
         {refusal}"
    );
    let lines = lines.lock().unwrap().clone();
    assert!(lines.contains(&warning), "{lines:?}");
    assert!(
        refused(&resynced.failed_builds),
        "{:?}",
        resynced.failed_builds
    );

    // A direct sync of the clone with the outer workspace's options is
    // refused too.
    assert!(sync(&cloned, &options).unwrap_err().is_untrusted());
    assert_eq!(
        line_count(&clone_runs),
        0,
        "the clone's mvnw must never run without a grant of its own"
    );
    assert!(!cloned.join(".vlie").exists());

    // A clone with no VCS root of its own is part of the trusted workspace:
    // its wrapper runs on the outer grant and its build merges.
    fs::remove_dir_all(cloned.join(".git")).unwrap();
    let inherited = sync(root, &options).unwrap();
    assert!(line_count(&clone_runs) > 0);
    assert!(
        inherited.failed_builds.is_empty(),
        "{:?}",
        inherited.failed_builds
    );

    // With the `.git` back, the clone needs the grant of its own.
    workspace.write("cloned maven/.git/HEAD", "ref: refs/heads/main\n");
    let before = line_count(&clone_runs);
    let again = sync(root, &options).unwrap();
    assert!(refused(&again.failed_builds), "{:?}", again.failed_builds);
    assert_eq!(line_count(&clone_runs), before);

    // The clone's own grant lets its wrapper run.
    workspace.trust(&cloned);
    let merged = sync(root, &options).unwrap();
    assert!(line_count(&clone_runs) > 0);
    assert!(
        merged.failed_builds.is_empty(),
        "{:?}",
        merged.failed_builds
    );
}

/// Write a Maven reactor at `dir` (relative to the workspace) that holds one
/// module `lib`, and give both stand-in wrappers.
fn write_reactor(workspace: &Workspace, dir: &str, runs: &std::path::Path) {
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
    maven_wrapper(&workspace.root.join(dir), runs, "", &[".", "lib"]);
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
        } else {
            workspace.options()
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
    let outer_runs = root.join("outer-runs.txt");
    maven_wrapper(root, &outer_runs, "", &["."]);
    let android_runs = root.join("android-runs.txt");
    let vendored_runs = root.join("vendored-runs.txt");
    write_reactor(&workspace, "android", &android_runs);
    write_reactor(&workspace, "vendored", &vendored_runs);
    workspace.write("vendored/.git/HEAD", "ref: refs/heads/main\n");

    // Only the outer root is trusted.
    let outer_only = sync(root, &options()).expect("the sync succeeds");
    assert!(line_count(&android_runs) > 0);
    assert_eq!(
        line_count(&vendored_runs),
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
    let both = sync(root, &options()).expect("the sync succeeds");
    assert!(line_count(&vendored_runs) > 0);
    assert!(both.failed_builds.is_empty(), "{:?}", both.failed_builds);
    let ids: Vec<&str> = both.modules.iter().map(|m| m.id.as_str()).collect();
    assert!(ids.contains(&":vendored:lib"), "{ids:?}");

    // Revoking the outer root's grant refuses the whole sync, whatever the
    // reactors hold.
    if !client_trusted {
        workspace.revoke(root);
        assert!(
            sync(root, &options())
                .expect_err("the sync is refused")
                .is_untrusted()
        );
    }
}

/// Write an outside Gradle build `outside` next to the trusted project `proj`
/// and give it a wrapper that records each run.
fn outside_gradle_build(workspace: &Workspace) -> std::path::PathBuf {
    let runs = workspace.root.join("outside-runs.txt");
    gradle_wrapper(
        &workspace.root.join("outside"),
        &runs,
        "",
        ROOT_MODULE_MODEL,
    );
    workspace.write("outside/settings.gradle.kts", "rootProject.name = \"x\"\n");
    runs
}

/// REQ-0758: a build outside the trusted root, named by an `included_builds`
/// entry that climbs out through `..`, inherits no trust: its wrapper never
/// runs and the sync records it as a failed build.
#[test]
fn an_included_build_reached_through_dot_dot_inherits_no_trust() {
    let workspace = Workspace::new();
    let project = workspace.root.join("proj");
    let outside_runs = outside_gradle_build(&workspace);
    workspace.write("proj/settings.gradle.kts", "rootProject.name = \"outer\"\n");
    let outer_model = r#"{"version":2,"build_system":"gradle","included_builds":["../outside"],"modules":[{"id":":app","path":".","source_roots":[]}]}"#;
    gradle_wrapper(
        &project,
        &workspace.root.join("outer-runs.txt"),
        "",
        outer_model,
    );

    let options = workspace
        .options_for(&project)
        .with_trust_policy(TrustPolicy::ClientTrusted);
    let config = sync(&project, &options).unwrap();
    assert_eq!(
        line_count(&outside_runs),
        0,
        "the outside build must not run"
    );
    assert!(
        config
            .failed_builds
            .iter()
            .any(|f| f.error.contains("this workspace isn't trusted")),
        "{:?}",
        config.failed_builds
    );
}

/// REQ-0758: a top-level directory that is a symbolic link to a build outside
/// the trusted root inherits no trust either.
#[test]
fn a_symlink_to_an_outside_build_inherits_no_trust() {
    let workspace = Workspace::new();
    let project = workspace.root.join("proj");
    let outside_runs = outside_gradle_build(&workspace);
    workspace.write(
        "proj/pom.xml",
        "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId>\
         <artifactId>outer</artifactId><version>1</version></project>\n",
    );
    maven_wrapper(&project, &workspace.root.join("outer-runs.txt"), "", &["."]);
    std::os::unix::fs::symlink(workspace.root.join("outside"), project.join("linked")).unwrap();

    let options = workspace
        .options_for(&project)
        .with_trust_policy(TrustPolicy::ClientTrusted);
    let config = sync(&project, &options).unwrap();
    assert_eq!(
        line_count(&outside_runs),
        0,
        "the outside build must not run"
    );
    assert!(
        config
            .failed_builds
            .iter()
            .any(|f| f.path == "linked" && f.error.contains("this workspace isn't trusted")),
        "{:?}",
        config.failed_builds
    );
}
