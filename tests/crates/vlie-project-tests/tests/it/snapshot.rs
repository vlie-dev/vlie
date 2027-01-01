// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The build files a sync's model is published for (REQ-0678): the ones its
//! build tool read, by their digests, whether the tool ran now or an
//! interrupted run left its raw model.

use std::fs;

use vlie_sync_dispatch::{
    ModelSyncOutcome, SyncCheckMode, SyncError, collect_build_file_hashes, ensure_model_current,
    load_project_config, sync,
};

use crate::support::{Workspace, gradle_wrapper, line_count, pause, wait_for, write_script};

/// REQ-0678: an edit to a build file the outer Gradle already read, made
/// while a nested build is still running, must not be published under the
/// edited file's hash. The sync discards the model, runs the build again,
/// and publishes the model of the files as they are.
#[test]
fn an_edit_while_a_nested_build_is_paused_is_not_published_as_current() {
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
    let outer_runs = root.join("outer-runs.txt");
    let nested_runs = root.join("nested-runs.txt");
    let nested_started = root.join("nested-started.marker");
    let nested_release = root.join("nested-release.marker");
    // The outer model names the revision of the build file Gradle read.
    let outer_model = |id: &str| {
        serde_json::json!({
            "version": 2,
            "build_system": "gradle",
            "included_builds": ["build-logic"],
            "modules": [{"id": id, "path": ".", "source_roots": []}]
        })
    };
    write_script(
        &root.join("gradlew"),
        &format!(
            "case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
             echo x >> '{runs}'\n\
             mkdir -p .vlie\n\
             if grep -q 'revision-b' build.gradle.kts; then\n\
               printf '%s' '{b}' > .vlie/sync-output.json\n\
             else\n\
               printf '%s' '{a}' > .vlie/sync-output.json\n\
             fi\n",
            runs = outer_runs.display(),
            a = outer_model(":a"),
            b = outer_model(":b"),
        ),
    );
    gradle_wrapper(
        &root.join("build-logic"),
        &nested_runs,
        &pause(&nested_started, &nested_release),
        r#"{"version":2,"build_system":"gradle","modules":[{"id":":","path":".","source_roots":[]}]}"#,
    );

    let syncing = {
        let (root, options) = (root.clone(), workspace.options());
        std::thread::spawn(move || sync(&root, &options))
    };
    wait_for(&nested_started);
    assert_eq!(
        line_count(&outer_runs),
        1,
        "the outer Gradle read revision a"
    );
    workspace.write("build.gradle.kts", "plugins { java }\n// revision-b\n");
    fs::write(&nested_release, "").unwrap();
    let published = syncing.join().unwrap().unwrap();

    assert_eq!(
        (line_count(&outer_runs), line_count(&nested_runs)),
        (2, 2),
        "the build runs again for the edited file"
    );
    let ids: Vec<&str> = published.modules.iter().map(|m| m.id.as_str()).collect();
    assert!(ids.contains(&":b"), "{ids:?}");
    assert!(!ids.contains(&":a"), "{ids:?}");
    let loaded = load_project_config(&root).unwrap().unwrap();
    assert_eq!(
        loaded.build_files,
        Some(collect_build_file_hashes(&root, Some(&loaded)))
    );
    assert_eq!(
        ensure_model_current(&root, &workspace.options(), SyncCheckMode::AutoSync).unwrap(),
        ModelSyncOutcome::Current
    );
    assert_eq!(line_count(&outer_runs), 2);
}

/// REQ-0678: a build that changes a build file in every run has no model
/// of the files as they are. The sync stops after its second run, writes no
/// model, and records no failure, so the next call tries again.
#[test]
fn build_files_that_change_in_every_run_publish_no_model() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    let runs = root.join("runs.txt");
    workspace.write("build.gradle.kts", "plugins { java }\n");
    gradle_wrapper(
        root,
        &runs,
        "echo '// touched by the build' >> build.gradle.kts",
        r#"{"version":2,"build_system":"gradle","modules":[]}"#,
    );

    let changed = sync(root, &workspace.options()).unwrap_err();

    assert!(
        matches!(changed, SyncError::BuildFilesChanged),
        "{changed:?}"
    );
    assert_eq!(line_count(&runs), 2);
    assert!(load_project_config(root).unwrap().is_none());
    assert!(!root.join(".vlie/sync-output.json").exists());

    let again = sync(root, &workspace.options()).unwrap_err();
    assert!(matches!(again, SyncError::BuildFilesChanged), "{again:?}");
    assert_eq!(line_count(&runs), 4, "nothing recorded stands in for a run");
}

/// REQ-0678: a build file only the model names, as the script of a module
/// in a repository cloned into the tree, which the walk doesn't enter, is in
/// no snapshot of a first sync, so only its time vouches for it. A build
/// that rewrites it with the same content makes that time new; the second
/// attempt snapshots every file the first model named and compares digests,
/// so the sync publishes instead of failing on a file that didn't change.
#[test]
fn a_rewritten_but_unchanged_file_only_the_model_names_publishes_on_the_retry() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    let runs = root.join("runs.txt");
    workspace.write("settings.gradle.kts", "rootProject.name = \"outer\"\n");
    workspace.write("build.gradle.kts", "plugins { java }\n");
    workspace.write("vendor/lib/.git/HEAD", "ref: refs/heads/main\n");
    workspace.write("vendor/lib/build.gradle.kts", "plugins { java }\n");
    assert!(
        !collect_build_file_hashes(root, None).contains_key("vendor/lib/build.gradle.kts"),
        "the walk alone must not find the module's script"
    );
    gradle_wrapper(
        root,
        &runs,
        "printf 'plugins { java }\\n' > vendor/lib/build.gradle.kts",
        r#"{"version":2,"build_system":"gradle","modules":[{"id":":lib","path":"vendor/lib","source_roots":[]}]}"#,
    );

    let published = sync(root, &workspace.options()).unwrap();

    assert_eq!(line_count(&runs), 2, "the first model is discarded once");
    let recorded = published.build_files.as_ref().unwrap();
    assert!(
        recorded.contains_key("vendor/lib/build.gradle.kts"),
        "{recorded:?}"
    );
    assert_eq!(recorded, &collect_build_file_hashes(root, Some(&published)));
}

/// REQ-0678: the raw model an interrupted sync left stands in for a Gradle
/// run only when that run began with the build files as they are now, the
/// whole set by their digests. A deleted or edited build file means Gradle
/// runs again; a recovered model is completed as a fresh one is.
#[test]
fn an_interrupted_syncs_raw_model_is_recovered_only_for_the_same_build_files() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    let runs = root.join("runs.txt");
    let interrupt = root.join("interrupt.marker");
    let model = |id: &str| {
        serde_json::json!({
            "version": 2,
            "build_system": "gradle",
            "modules": [{
                "id": id,
                "path": ".",
                "source_roots": [
                    {"path": "src/main/java", "kind": "main"},
                    {"path": "build/generated-sources/kotlin-dsl/accessors", "kind": "main"}
                ]
            }]
        })
        .to_string()
    };
    workspace.write("build.gradle.kts", "plugins { java }\n");
    workspace.write("gradle.properties", "org.gradle.caching=true\n");
    write_script(
        &root.join("gradlew"),
        &format!(
            "case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
             echo x >> '{runs}'\n\
             mkdir -p .vlie\n\
             if [ -e '{interrupt}' ]; then\n\
               printf '%s' '{interrupted}' > .vlie/sync-output.json\n\
             else\n\
               printf '%s' '{fresh}' > .vlie/sync-output.json\n\
             fi\n",
            runs = runs.display(),
            interrupt = interrupt.display(),
            interrupted = model(":interrupted"),
            fresh = model(":fresh"),
        ),
    );
    let raw_output = root.join(".vlie/sync-output.json");
    let options = workspace.options();
    // A sync that stops between Gradle's model and the publish: a directory
    // stands where the model is written, so the write fails.
    let interrupt_a_sync = || {
        let model_path = root.join(".vlie/project.json");
        let published = fs::read(&model_path).ok();
        let _ = fs::remove_file(&model_path);
        fs::create_dir_all(model_path.join("held")).unwrap();
        fs::write(&interrupt, "").unwrap();
        sync(root, &options).unwrap_err();
        fs::remove_file(&interrupt).unwrap();
        fs::remove_dir_all(&model_path).unwrap();
        if let Some(published) = published {
            fs::write(&model_path, published).unwrap();
        }
        assert!(raw_output.is_file(), "the interrupted run leaves its model");
    };

    // The build files are as the interrupted run read them.
    interrupt_a_sync();
    assert_eq!(line_count(&runs), 1);
    let recovered = sync(root, &options).unwrap();
    assert_eq!(recovered.modules[0].id, ":interrupted");
    assert_eq!(
        line_count(&runs),
        1,
        "a recovered model needs no Gradle run"
    );
    let roots: Vec<&str> = recovered.modules[0]
        .source_roots
        .iter()
        .map(|r| r.path.as_str())
        .collect();
    assert_eq!(
        roots,
        ["src/main/java"],
        "a recovered model is completed as a fresh one is"
    );
    let recorded = recovered.build_files.as_ref().unwrap();
    assert!(recorded.contains_key("gradle.properties"), "{recorded:?}");
    assert!(!raw_output.exists(), "publishing removes the raw model");

    // A build file the interrupted run read is deleted: every file that
    // remains is as old as before, and the model is still of another build.
    interrupt_a_sync();
    assert_eq!(line_count(&runs), 2);
    fs::remove_file(root.join("gradle.properties")).unwrap();
    let fresh = sync(root, &options).unwrap();
    assert_eq!(fresh.modules[0].id, ":fresh");
    assert_eq!(
        line_count(&runs),
        3,
        "a model of a deleted build file must not be recovered"
    );
    let recorded = fresh.build_files.as_ref().unwrap();
    assert!(!recorded.contains_key("gradle.properties"), "{recorded:?}");

    // A build file is edited after the interrupted run.
    interrupt_a_sync();
    assert_eq!(line_count(&runs), 4);
    workspace.write("build.gradle.kts", "plugins { java }\n// edited\n");
    let fresh = sync(root, &options).unwrap();
    assert_eq!(fresh.modules[0].id, ":fresh");
    assert_eq!(
        line_count(&runs),
        5,
        "a stale raw model must not be recovered"
    );

    // A raw model no run of this build root recorded is no one's to recover.
    fs::remove_file(root.join(".vlie/sync-run.json")).unwrap();
    fs::write(&raw_output, model(":interrupted")).unwrap();
    let fresh = sync(root, &options).unwrap();
    assert_eq!(fresh.modules[0].id, ":fresh");
    assert_eq!(line_count(&runs), 6);
}
