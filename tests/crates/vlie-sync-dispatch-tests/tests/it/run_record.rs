// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the record of a sync that wrote no model answers for (REQ-0678): the
//! same build over the same build files, and nothing where the user stopped
//! it.

use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use vlie_sync_dispatch::{
    BuildSystemOverride, ModelSyncOutcome, SyncCheckMode, SyncError, ensure_model_current, sync,
};

use crate::support::{
    EMPTY_GRADLE_MODEL, Workspace, gradle_wrapper, line_count, maven_wrapper, pause,
    spawn_reporting, still_waiting, wait_for, write_script,
};

/// REQ-0678: cancelling a sync says nothing about the build files, so the
/// next check syncs them instead of answering with the cancellation.
#[test]
fn a_cancelled_sync_is_not_taken_for_a_failure_of_its_build_files() {
    let workspace = Workspace::trusted();
    let root = workspace.root.clone();
    let runs = root.join("runs.txt");
    let started = root.join("started.marker");
    let release = root.join("release.marker");
    workspace.write("build.gradle.kts", "plugins { java }\n");
    gradle_wrapper(&root, &runs, &pause(&started, &release), EMPTY_GRADLE_MODEL);
    let mode = SyncCheckMode::AutoSyncIncludingFirst;
    let cancel = Arc::new(AtomicBool::new(false));

    let (checking, _) = {
        let (root, options) = (root.clone(), workspace.options());
        let options = options.cancellable(Arc::clone(&cancel));
        spawn_reporting(move || ensure_model_current(&root, &options, mode))
    };
    wait_for(&started);
    cancel.store(true, Ordering::SeqCst);
    let ModelSyncOutcome::SyncFailed { error, .. } = checking.join().unwrap().unwrap() else {
        panic!("a cancelled sync publishes no model");
    };
    assert!(error.contains("cancelled"), "{error}");
    fs::write(&release, "").unwrap();

    assert_eq!(
        ensure_model_current(&root, &workspace.options(), mode).unwrap(),
        ModelSyncOutcome::FirstSynced { modules: 0 }
    );
    assert_eq!(line_count(&runs), 2);
}

/// A sync that waits for another one ends once its caller cancels, not once
/// the other sync does.
#[test]
fn a_sync_that_waits_for_another_one_can_be_cancelled() {
    let workspace = Workspace::trusted();
    let root = workspace.root.clone();
    let runs = root.join("runs.txt");
    let started = root.join("started.marker");
    let release = root.join("release.marker");
    workspace.write("build.gradle.kts", "plugins { java }\n");
    gradle_wrapper(&root, &runs, &pause(&started, &release), EMPTY_GRADLE_MODEL);
    let cancel = Arc::new(AtomicBool::new(false));
    let run = |options: vlie_sync_dispatch::SyncOptions| {
        let root = root.clone();
        spawn_reporting(move || sync(&root, &options))
    };

    let (first, _) = run(workspace.options());
    wait_for(&started);
    let (second, hears) = run(workspace.options().cancellable(Arc::clone(&cancel)));
    assert!(still_waiting(&root, 1, &hears));
    cancel.store(true, Ordering::SeqCst);
    let second = second.join().unwrap();
    assert!(matches!(second, Err(SyncError::Cancelled)), "{second:?}");

    fs::write(&release, "").unwrap();
    first.join().unwrap().unwrap();
    assert_eq!(line_count(&runs), 1);
}

/// REQ-0678: at a root both tools can build, a failure of the tool the user
/// tried doesn't answer for the one the model comes from.
#[test]
fn a_failure_of_one_tool_does_not_answer_for_another() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    let pom = |version: &str| {
        format!(
            "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId>\
             <artifactId>a</artifactId><version>{version}</version></project>\n"
        )
    };
    workspace.write("build.gradle.kts", "plugins { java }\n");
    workspace.write("pom.xml", &pom("1"));
    maven_wrapper(root, &root.join("maven-runs.txt"), "", &["."]);
    write_script(
        &root.join("gradlew"),
        "case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
         echo 'BUILD FAILED: broken script' >&2\n\
         exit 1\n",
    );
    let maven = workspace.options().build_system(BuildSystemOverride::Maven);
    sync(root, &maven).unwrap();

    workspace.write("pom.xml", &pom("2"));
    let gradle = workspace
        .options()
        .build_system(BuildSystemOverride::Gradle);
    let failed = sync(root, &gradle).unwrap_err();
    assert!(matches!(failed, SyncError::GradleFailed(_)), "{failed:?}");

    let checked = ensure_model_current(root, &workspace.options(), SyncCheckMode::AutoSync);
    assert!(
        matches!(checked, Ok(ModelSyncOutcome::Synced { .. })),
        "{checked:?}"
    );
}
