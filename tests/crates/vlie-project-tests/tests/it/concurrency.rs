// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Syncs that overlap (REQ-0678): one runs at a time per build root, a
//! reader never sees a half-written model, and a sync that waited for an
//! equal one takes its result.

use std::fs;
use std::path::Path;
use std::time::Duration;

use vlie_sync_dispatch::{
    ModelSyncOutcome, SyncCheckMode, SyncError, collect_build_file_hashes, ensure_model_current,
    load_project_config, sync, sync_gradle, sync_maven,
};

use crate::support::{
    EMPTY_GRADLE_MODEL, Workspace, gradle_wrapper, line_count, maven_wrapper, pause,
    spawn_reporting, still_waiting, wait_for, write_script,
};

/// The model a stand-in Gradle writes for a build of one root module.
const ROOT_MODULE_MODEL: &str =
    r#"{"version":2,"build_system":"gradle","modules":[{"id":":","path":".","source_roots":[]}]}"#;

/// Take the lock a sync of `root` holds, as another process would.
fn hold_sync_lock(root: &Path) -> fs::File {
    fs::create_dir_all(root.join(".vlie")).expect("the .vlie directory is created");
    let file = fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join(".vlie/sync.lock"))
        .expect("the lock file opens");
    file.lock().expect("the free lock is taken");
    file
}

/// An outer Gradle build that includes `build-logic`, whose model run says
/// it started and then waits for the test to release it.
struct Composite {
    workspace: Workspace,
    outer_runs: std::path::PathBuf,
    nested_runs: std::path::PathBuf,
    nested_started: std::path::PathBuf,
    nested_release: std::path::PathBuf,
}

impl Composite {
    fn new() -> Self {
        let workspace = Workspace::trusted();
        let root = workspace.root.clone();
        workspace.write(
            "settings.gradle.kts",
            "rootProject.name = \"outer\"\nincludeBuild(\"build-logic\")\n",
        );
        workspace.write("build.gradle.kts", "plugins { java }\n");
        workspace.write(
            "build-logic/settings.gradle.kts",
            "rootProject.name = \"build-logic\"\n",
        );
        workspace.write("build-logic/build.gradle.kts", "plugins { java }\n");
        let composite = Self {
            outer_runs: root.join("outer-runs.txt"),
            nested_runs: root.join("nested-runs.txt"),
            nested_started: root.join("nested-started.marker"),
            nested_release: root.join("nested-release.marker"),
            workspace,
        };
        gradle_wrapper(
            &root,
            &composite.outer_runs,
            "",
            r#"{"version":2,"build_system":"gradle","included_builds":["build-logic"],"modules":[{"id":":app","path":".","source_roots":[]}]}"#,
        );
        gradle_wrapper(
            &root.join("build-logic"),
            &composite.nested_runs,
            &pause(&composite.nested_started, &composite.nested_release),
            ROOT_MODULE_MODEL,
        );
        composite
    }

    /// Let the nested build's model runs through.
    fn release(&self) {
        fs::write(&self.nested_release, "").expect("the release marker is written");
    }

    /// Make the next nested model run wait again.
    fn hold(&self) {
        let _ = fs::remove_file(&self.nested_release);
        let _ = fs::remove_file(&self.nested_started);
    }
}

/// REQ-0678: two checks that both find the model stale serialize on
/// `.vlie/sync.lock`, and the second answers from the model the first
/// published.
#[test]
fn concurrent_callers_serialize_on_sync_lock_and_sync_only_once() {
    let workspace = Workspace::trusted();
    let root = workspace.root.clone();
    let runs = root.join("sync-count.txt");
    workspace.write("build.gradle.kts", "plugins { java }\n");
    gradle_wrapper(&root, &runs, "sleep 0.2", EMPTY_GRADLE_MODEL);
    sync(&root, &workspace.options()).unwrap();
    assert_eq!(line_count(&runs), 1);

    workspace.write("build.gradle.kts", "plugins { java }\n// concurrent\n");
    let check = || {
        let (root, options) = (root.clone(), workspace.options());
        std::thread::spawn(move || ensure_model_current(&root, &options, SyncCheckMode::AutoSync))
    };
    let (first, second) = (check(), check());
    let outcomes = [
        first.join().unwrap().unwrap(),
        second.join().unwrap().unwrap(),
    ];

    let synced = outcomes
        .iter()
        .filter(|o| matches!(o, ModelSyncOutcome::Synced { .. }))
        .count();
    let current = outcomes
        .iter()
        .filter(|o| matches!(o, ModelSyncOutcome::Current))
        .count();
    assert_eq!((synced, current), (1, 1), "{outcomes:?}");
    assert_eq!(
        line_count(&runs),
        2,
        "the second caller must find fresh hashes under the lock and run no sync"
    );
}

/// REQ-0678: a sync builds its whole model in memory, so a check that
/// arrives while a nested build is still syncing reads the last published
/// model with its hashes, waits on `.vlie/sync.lock`, and answers from the
/// one model the sync publishes, nested build and hashes included.
#[test]
fn a_check_arriving_while_a_nested_build_syncs_waits_for_the_one_publish() {
    let composite = Composite::new();
    let root = composite.workspace.root.clone();
    let nested = root.join("build-logic");
    let options = composite.workspace.options();
    composite.release();
    let published = sync(&root, &options).unwrap();
    let published_hashes = published.build_files.as_ref().unwrap();
    assert_eq!(
        load_project_config(&root)
            .unwrap()
            .unwrap()
            .build_files
            .as_ref(),
        Some(published_hashes)
    );

    // A build-file edit makes the model stale, and the next sync's nested
    // build stays open.
    composite.hold();
    composite
        .workspace
        .write("build.gradle.kts", "plugins { java }\n// v2\n");
    let check = || {
        let (root, options) = (root.clone(), options.clone());
        spawn_reporting(move || ensure_model_current(&root, &options, SyncCheckMode::AutoSync))
    };
    let (syncing, _) = check();
    wait_for(&composite.nested_started);

    // Mid-sync, the outer build's model is extracted and its nested build
    // isn't merged yet: the model on disk is still the last published one.
    assert!(root.join(".vlie/sync-output.json").is_file());
    assert_eq!(
        load_project_config(&root)
            .unwrap()
            .unwrap()
            .build_files
            .as_ref(),
        Some(published_hashes),
        "an in-flight sync must not replace the published model or drop its hashes"
    );
    let (arriving, hears) = check();
    assert!(
        still_waiting(&root, 1, &hears),
        "a check arriving mid-sync must wait on .vlie/sync.lock"
    );

    composite.release();
    assert!(matches!(
        syncing.join().unwrap().unwrap(),
        ModelSyncOutcome::Synced { .. }
    ));
    assert_eq!(
        arriving.join().unwrap().unwrap(),
        ModelSyncOutcome::Current,
        "the waiting check answers from the model the sync published"
    );
    assert_eq!(
        (
            line_count(&composite.outer_runs),
            line_count(&composite.nested_runs)
        ),
        (2, 2),
        "the waiting check must not run a second sync"
    );

    let loaded = load_project_config(&root).unwrap().unwrap();
    let ids: Vec<&str> = loaded.modules.iter().map(|m| m.id.as_str()).collect();
    assert!(ids.contains(&":build-logic"), "{ids:?}");
    let recorded = loaded.build_files.as_ref().unwrap();
    assert_ne!(recorded, published_hashes);
    assert_eq!(recorded, &collect_build_file_hashes(&root, Some(&loaded)));
    // The raw models go with the publish, and the nested build gets no
    // model or record of its own.
    assert!(!root.join(".vlie/sync-output.json").exists());
    assert!(!nested.join(".vlie/sync-output.json").exists());
    assert!(!nested.join(".vlie/sync-run.json").exists());
    assert!(!nested.join(".vlie/project.json").exists());
}

/// REQ-0678: `sync_gradle` and `sync_maven` wait on `.vlie/sync.lock` like
/// `sync`, and each publishes once with the build-file hashes.
#[test]
fn tool_specific_syncs_wait_on_the_lock_and_record_hashes() {
    let workspace = Workspace::trusted();
    let root = workspace.root.clone();
    let runs = root.join("runs.txt");
    workspace.write("build.gradle.kts", "plugins { java }\n");
    workspace.write("pom.xml", "<project/>");
    gradle_wrapper(&root, &runs, "", EMPTY_GRADLE_MODEL);
    maven_wrapper(&root, &runs, "", &["."]);

    // While another sync holds the lock, neither starts its build tool.
    let held = hold_sync_lock(&root);
    let (waiting, hears) = {
        let (root, options) = (root.clone(), workspace.options());
        spawn_reporting(move || sync_gradle(&root, &options))
    };
    assert!(
        still_waiting(&root, 1, &hears),
        "sync_gradle must wait on .vlie/sync.lock"
    );
    assert_eq!(line_count(&runs), 0);
    drop(held);

    let gradle = waiting.join().unwrap().unwrap();
    assert_eq!(gradle.build_system.as_deref(), Some("gradle"));
    assert!(
        gradle
            .build_files
            .as_ref()
            .is_some_and(|h| h.contains_key("build.gradle.kts"))
    );
    let maven = sync_maven(&root, &workspace.options()).unwrap();
    assert_eq!(maven.build_system.as_deref(), Some("maven"));
    let recorded = maven.build_files.as_ref().unwrap();
    assert!(recorded.contains_key("pom.xml"), "{recorded:?}");
    assert_eq!(
        load_project_config(&root)
            .unwrap()
            .unwrap()
            .build_files
            .as_ref(),
        Some(recorded),
        "the published model carries the hashes the sync returned"
    );
    assert!(!root.join(".vlie/sync-output.json").exists());
}

/// Two explicit syncs of one root that overlap run the build once: the one
/// that waited takes the first one's model. A sync that starts after both
/// ended is a refresh the user asked for, and runs the build.
#[test]
fn an_explicit_sync_that_waited_for_an_equal_one_reuses_its_model() {
    let workspace = Workspace::trusted();
    let root = workspace.root.clone();
    let runs = root.join("runs.txt");
    let started = root.join("started.marker");
    let release = root.join("release.marker");
    workspace.write("build.gradle.kts", "plugins { java }\n");
    gradle_wrapper(&root, &runs, &pause(&started, &release), EMPTY_GRADLE_MODEL);
    let explicit = |options: vlie_sync_dispatch::SyncOptions| {
        let root = root.clone();
        spawn_reporting(move || sync(&root, &options))
    };

    let (first, _) = explicit(workspace.options());
    wait_for(&started);
    let (second, hears) = explicit(workspace.options());
    assert!(
        still_waiting(&root, 1, &hears),
        "the second sync waits for the first"
    );
    // A sync that asks for something else is no equal of the one running.
    let (offline, offline_hears) = explicit(workspace.options().offline());
    assert!(still_waiting(&root, 2, &offline_hears));
    fs::write(&release, "").unwrap();

    let first = first.join().unwrap().unwrap();
    let second = second.join().unwrap().unwrap();
    offline.join().unwrap().unwrap();
    assert_eq!(
        first.synced_at, second.synced_at,
        "one model, returned twice"
    );
    assert_eq!(
        line_count(&runs),
        2,
        "the equal sync runs no build; the offline one runs its own"
    );

    sync(&root, &workspace.options()).unwrap();
    assert_eq!(
        line_count(&runs),
        3,
        "a later sync refreshes the model, whatever the build files"
    );
}

/// A sync that waited for an equal one that failed takes its failure, with
/// the reason, and runs no build of its own.
#[test]
fn an_explicit_sync_that_waited_for_an_equal_failed_one_reuses_its_failure() {
    let workspace = Workspace::trusted();
    let root = workspace.root.clone();
    let runs = root.join("runs.txt");
    let started = root.join("started.marker");
    let release = root.join("release.marker");
    workspace.write("build.gradle.kts", "plugins { java }\n");
    write_script(
        &root.join("gradlew"),
        &format!(
            "case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
             echo x >> '{}'\n\
             {}\n\
             echo 'BUILD FAILED: broken script' >&2\n\
             exit 1\n",
            runs.display(),
            pause(&started, &release)
        ),
    );
    let explicit = || {
        let (root, options) = (root.clone(), workspace.options());
        spawn_reporting(move || sync(&root, &options))
    };

    let (first, _) = explicit();
    wait_for(&started);
    let (second, hears) = explicit();
    assert!(still_waiting(&root, 1, &hears));
    fs::write(&release, "").unwrap();

    let first = first.join().unwrap().unwrap_err();
    let second = second.join().unwrap().unwrap_err();
    assert!(matches!(first, SyncError::GradleFailed(_)), "{first:?}");
    assert!(matches!(second, SyncError::Repeated(_)), "{second:?}");
    assert_eq!(first.to_string(), second.to_string());
    assert_eq!(line_count(&runs), 1);

    sync(&root, &workspace.options()).unwrap_err();
    assert_eq!(line_count(&runs), 2, "a later sync tries the build again");
}

/// A sync that waited for one in another environment runs its own build,
/// though the two differ only in a variable that names no build setting.
#[test]
fn a_waiting_sync_takes_no_failure_from_another_environment() {
    let workspace = Workspace::trusted();
    let root = workspace.root.clone();
    let runs = root.join("runs.txt");
    let started = root.join("started.marker");
    let release = root.join("release.marker");
    workspace.write("build.gradle.kts", "plugins { java }\n");
    write_script(
        &root.join("gradlew"),
        &format!(
            "case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
             echo x >> '{}'\n\
             {}\n\
             echo 'BUILD FAILED: broken script' >&2\n\
             exit 1\n",
            runs.display(),
            pause(&started, &release)
        ),
    );
    let explicit = |agent: &str| {
        let environment = std::env::vars_os()
            .chain([("SSH_AUTH_SOCK".into(), agent.into())])
            .collect();
        let (root, options) = (
            root.clone(),
            workspace.options().with_environment(environment),
        );
        spawn_reporting(move || sync(&root, &options))
    };

    let (first, _) = explicit("terminal");
    wait_for(&started);
    let (second, hears) = explicit("editor");
    assert!(still_waiting(&root, 1, &hears));
    fs::write(&release, "").unwrap();

    for run in [first, second] {
        let error = run.join().unwrap().unwrap_err();
        assert!(matches!(error, SyncError::GradleFailed(_)), "{error:?}");
    }
    assert_eq!(line_count(&runs), 2);
}

/// An outer sync and a direct sync of a build nested in it both use the
/// nested root's raw model file, so each holds the nested root's lock while
/// it does: neither reads or removes the other's file, whichever came
/// first.
#[test]
fn an_outer_sync_and_a_direct_sync_of_its_nested_build_take_turns() {
    let composite = Composite::new();
    let root = composite.workspace.root.clone();
    let nested = root.join("build-logic");
    composite.workspace.trust(&nested);
    let outer = || {
        let (root, options) = (root.clone(), composite.workspace.options());
        spawn_reporting(move || sync(&root, &options))
    };
    let direct = || {
        let (nested, options) = (nested.clone(), composite.workspace.options_for(&nested));
        spawn_reporting(move || sync(&nested, &options))
    };
    let assert_both_published = |nested_runs: usize| {
        assert_eq!(line_count(&composite.nested_runs), nested_runs);
        let outer_model = load_project_config(&root).unwrap().unwrap();
        let ids: Vec<&str> = outer_model.modules.iter().map(|m| m.id.as_str()).collect();
        assert!(ids.contains(&":build-logic"), "{ids:?}");
        assert!(outer_model.failed_builds.is_empty());
        let nested_model = load_project_config(&nested).unwrap().unwrap();
        assert_eq!(nested_model.modules.len(), 1);
        assert!(!root.join(".vlie/sync-output.json").exists());
        assert!(!nested.join(".vlie/sync-output.json").exists());
    };

    // The outer sync reaches the nested build first.
    let (outer_first, _) = outer();
    wait_for(&composite.nested_started);
    let (direct_second, hears) = direct();
    assert!(
        still_waiting(&nested, 1, &hears),
        "the direct sync waits for the outer sync to leave the nested root"
    );
    assert_eq!(line_count(&composite.nested_runs), 1);
    composite.release();
    outer_first.join().unwrap().unwrap();
    direct_second.join().unwrap().unwrap();
    assert_both_published(2);

    // The direct sync holds the nested root first.
    composite.hold();
    let (direct_first, _) = direct();
    wait_for(&composite.nested_started);
    let (outer_second, hears) = outer();
    assert!(
        still_waiting(&nested, 1, &hears),
        "the outer sync waits for the direct sync at the nested root"
    );
    assert_eq!(line_count(&composite.nested_runs), 3);
    composite.release();
    direct_first.join().unwrap().unwrap();
    outer_second.join().unwrap().unwrap();
    assert_both_published(4);
}

/// A build two outer builds both name, as an included build that another
/// included build also includes, is locked once by the sync that reads it
/// twice, and its Gradle runs once.
#[test]
fn a_nested_build_named_by_two_outer_builds_is_locked_and_run_once() {
    let workspace = Workspace::trusted();
    let root = workspace.root.clone();
    workspace.write(
        "settings.gradle.kts",
        "includeBuild(\"a\")\nincludeBuild(\"a/b\")\n",
    );
    workspace.write("build.gradle.kts", "plugins { java }\n");
    workspace.write("a/settings.gradle.kts", "includeBuild(\"b\")\n");
    workspace.write("a/build.gradle.kts", "plugins { java }\n");
    workspace.write("a/b/settings.gradle.kts", "rootProject.name = \"b\"\n");
    workspace.write("a/b/build.gradle.kts", "plugins { java }\n");
    let inner_runs = root.join("inner-runs.txt");
    gradle_wrapper(
        &root,
        &root.join("outer-runs.txt"),
        "",
        r#"{"version":2,"build_system":"gradle","included_builds":["a","a/b"],"modules":[{"id":":app","path":".","source_roots":[]}]}"#,
    );
    gradle_wrapper(
        &root.join("a"),
        &root.join("a-runs.txt"),
        "",
        r#"{"version":2,"build_system":"gradle","included_builds":["b"],"modules":[{"id":":","path":".","source_roots":[]}]}"#,
    );
    gradle_wrapper(&root.join("a/b"), &inner_runs, "", ROOT_MODULE_MODEL);

    let (syncing, hears) = {
        let (root, options) = (root.clone(), workspace.options());
        spawn_reporting(move || sync(&root, &options))
    };
    assert!(
        hears.recv_timeout(Duration::from_secs(60)).is_ok(),
        "the sync must not wait for a lock it holds itself"
    );
    let model = syncing.join().unwrap().unwrap();

    assert!(model.failed_builds.is_empty(), "{:?}", model.failed_builds);
    assert_eq!(line_count(&inner_runs), 1);
    assert!(!root.join("a/b/.vlie/sync-output.json").exists());
    assert!(!root.join("a/b/.vlie/sync-run.json").exists());
}

/// A build an included build includes through `..` is merged once, at the
/// path and under the module id it has when the outer build reaches it
/// directly.
#[test]
fn a_build_included_through_dotdot_by_a_nested_build_is_merged_once() {
    let workspace = Workspace::trusted();
    let root = workspace.root.clone();
    workspace.write("settings.gradle.kts", "includeBuild(\"a\")\n");
    workspace.write("build.gradle.kts", "plugins { java }\n");
    workspace.write("a/settings.gradle.kts", "includeBuild(\"../b\")\n");
    workspace.write("a/build.gradle.kts", "plugins { java }\n");
    workspace.write("b/settings.gradle.kts", "rootProject.name = \"b\"\n");
    workspace.write("b/build.gradle.kts", "plugins { java }\n");
    let b_runs = root.join("b-runs.txt");
    gradle_wrapper(
        &root,
        &root.join("outer-runs.txt"),
        "",
        r#"{"version":2,"build_system":"gradle","included_builds":["a"],"modules":[{"id":":app","path":".","source_roots":[]}]}"#,
    );
    gradle_wrapper(
        &root.join("a"),
        &root.join("a-runs.txt"),
        "",
        r#"{"version":2,"build_system":"gradle","included_builds":["../b"],"modules":[{"id":":","path":".","source_roots":[]}]}"#,
    );
    gradle_wrapper(
        &root.join("b"),
        &b_runs,
        "",
        r#"{"version":2,"build_system":"gradle","modules":[{"id":":","path":".","source_roots":[{"path":"src/main/java","kind":"source","language":"java"}]}]}"#,
    );

    let model = sync(&root, &workspace.options()).unwrap();

    assert!(model.failed_builds.is_empty(), "{:?}", model.failed_builds);
    assert_eq!(line_count(&b_runs), 1);
    let ids: Vec<&str> = model.modules.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, [":app", ":a", ":b"]);
    let b = &model.modules[2];
    assert_eq!(b.path.as_deref(), Some("b"));
    assert_eq!(b.source_roots[0].path, "b/src/main/java");
}
