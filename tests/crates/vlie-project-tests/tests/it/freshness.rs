// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The freshness check before an answer (REQ-0678): which files make a
//! model stale, which tool syncs it again, and what a failed sync leaves.

mod settings;

use std::fs;

use vlie_sync_dispatch::{
    BuildSystemOverride, Freshness, InputChange, MODEL_FEATURES, ModelSyncOutcome, ProjectConfig,
    StaleInput, SyncCheckMode, SyncError, check_model, collect_build_file_hashes,
    ensure_model_current, load_project_config, model_freshness, stale_anchors, sync,
    write_project_config,
};

use crate::support::{
    EMPTY_GRADLE_MODEL, Workspace, gradle_wrapper, line_count, maven_wrapper, write_script,
};

fn check(workspace: &Workspace) -> ModelSyncOutcome {
    ensure_model_current(
        &workspace.root,
        &workspace.options(),
        SyncCheckMode::AutoSync,
    )
    .expect("a trusted workspace's check answers")
}

/// REQ-0678, REQ-8722: only Gradle's resolved model names this nested
/// repository, because the settings script passes a variable to
/// `includeBuild`, so its files are hashed from the model a reload reads.
#[test]
fn included_build_hashes_survive_project_config_reload() {
    let workspace = Workspace::new();
    let root = &workspace.root;
    workspace.write("logic/.git/HEAD", "ref: refs/heads/main\n");
    workspace.write(
        "settings.gradle.kts",
        "val buildDir = \"logic\"\nincludeBuild(buildDir)\n",
    );
    let script = "logic/build.gradle.kts";
    workspace.write(script, "plugins { java }\n");
    let mut model: ProjectConfig = serde_json::from_str(
        r#"{"version":2,"build_system":"gradle","modules":[],"included_builds":["logic"]}"#,
    )
    .unwrap();
    let hashes = collect_build_file_hashes(root, Some(&model));
    assert!(hashes.contains_key(script));
    model.build_files = Some(hashes);
    write_project_config(root, &model).unwrap();

    let loaded = load_project_config(root).unwrap().unwrap();
    let recorded = loaded.build_files.as_ref().unwrap();
    assert_eq!(&collect_build_file_hashes(root, Some(&loaded)), recorded);

    workspace.write(script, "plugins { application }\n");
    let changed = collect_build_file_hashes(root, Some(&loaded));
    assert_ne!(changed[script], recorded[script]);
}

/// REQ-0678: a script an included build applies by `$rootDir` is a file of
/// that build, so the path is read from the included build's root, not the
/// outer one's, and an edit to it makes the reloaded model stale.
#[test]
fn a_script_an_included_build_applies_by_its_root_dir_is_hashed_after_reload() {
    let workspace = Workspace::new();
    let root = &workspace.root;
    workspace.write(
        "settings.gradle.kts",
        "rootProject.name = \"outer\"\nincludeBuild(\"logic\")\n",
    );
    workspace.write("build.gradle.kts", "plugins { java }\n");
    workspace.write(
        "logic/settings.gradle.kts",
        "rootProject.name = \"logic\"\n",
    );
    workspace.write(
        "logic/build.gradle.kts",
        "apply(from = \"$rootDir/gradle/conventions.gradle\")\n",
    );
    let conventions = "logic/gradle/conventions.gradle";
    workspace.write(conventions, "ext.release = 17\n");
    let mut model: ProjectConfig = serde_json::from_str(
        r#"{"version":2,"build_system":"gradle","modules":[],"included_builds":["logic"]}"#,
    )
    .unwrap();
    model.build_files = Some(collect_build_file_hashes(root, Some(&model)));
    write_project_config(root, &model).unwrap();

    let loaded = load_project_config(root).unwrap().unwrap();
    let recorded = loaded.build_files.as_ref().unwrap();
    assert!(recorded.contains_key(conventions), "{recorded:?}");
    assert_eq!(&collect_build_file_hashes(root, Some(&loaded)), recorded);

    workspace.write(conventions, "ext.release = 21\n");
    let changed = collect_build_file_hashes(root, Some(&loaded));
    assert_ne!(changed[conventions], recorded[conventions]);
}

/// REQ-0678, REQ-0756, REQ-0757: the check's answer for a workspace never
/// synced, a model with no hashes, an unchanged one, a stale one with and
/// without trust, and a build that broke.
#[test]
fn ensure_model_current_handles_unsynced_legacy_stale_failed_and_no_sync() {
    let workspace = Workspace::new();
    let root = &workspace.root;
    let runs = root.join("sync-count.txt");
    workspace.write("build.gradle.kts", "plugins { java }\n");
    gradle_wrapper(
        root,
        &runs,
        "if grep -q 'BROKEN' build.gradle.kts; then\n\
           echo 'BUILD FAILED: broken script' >&2\n\
           exit 1\n\
         fi",
        EMPTY_GRADLE_MODEL,
    );
    let options = workspace.options();

    // Never synced: refuses nothing.
    assert_eq!(check(&workspace), ModelSyncOutcome::NotSynced);

    // A model with no hashes is stale even when untrusted.
    workspace.write(".vlie/project.json", EMPTY_GRADLE_MODEL);
    assert!(
        ensure_model_current(root, &options, SyncCheckMode::AutoSync)
            .unwrap_err()
            .is_untrusted()
    );

    // Automatic sync of the trusted workspace records the hashes.
    workspace.trust(root);
    assert_eq!(check(&workspace), ModelSyncOutcome::Synced { modules: 0 });
    let synced = load_project_config(root).unwrap().unwrap();
    assert_eq!(synced.model_features, MODEL_FEATURES);
    assert!(
        synced
            .build_files
            .as_ref()
            .is_some_and(|h| h.contains_key("build.gradle.kts"))
    );
    assert_eq!(line_count(&runs), 1);

    // Unchanged hashes: current, and Gradle doesn't run.
    assert_eq!(check(&workspace), ModelSyncOutcome::Current);
    assert_eq!(line_count(&runs), 1);

    // An edit with the trust revoked: refused, unless `--no-sync`.
    workspace.write("build.gradle.kts", "plugins { java }\n// v2\n");
    workspace.revoke(root);
    assert!(
        ensure_model_current(root, &options, SyncCheckMode::AutoSync)
            .unwrap_err()
            .is_untrusted()
    );
    assert_eq!(
        ensure_model_current(root, &options, SyncCheckMode::NoSync).unwrap(),
        ModelSyncOutcome::Skipped(Freshness::Stale {
            changed: vec![changed_input(root, "build.gradle.kts")]
        })
    );
    assert_eq!(line_count(&runs), 1);

    // Trusted again: synced once.
    workspace.trust(root);
    assert_eq!(check(&workspace), ModelSyncOutcome::Synced { modules: 0 });
    assert_eq!(line_count(&runs), 2);

    // A broken build fails once; the second check answers from the record.
    workspace.write("build.gradle.kts", "BROKEN\n");
    let ModelSyncOutcome::SyncFailed { error, .. } = check(&workspace) else {
        panic!("the broken build's sync must fail");
    };
    assert!(error.contains("broken script"), "{error}");
    assert_eq!(line_count(&runs), 3);
    assert_eq!(
        check(&workspace),
        ModelSyncOutcome::FailedSyncCached {
            error,
            stale: vec![changed_input(root, "build.gradle.kts")]
        }
    );
    assert_eq!(line_count(&runs), 3);
    // The last synced model stays on disk.
    assert!(load_project_config(root).unwrap().is_some());

    // Another edit is another build to try.
    workspace.write("build.gradle.kts", "plugins { java }\n// v3\n");
    assert_eq!(check(&workspace), ModelSyncOutcome::Synced { modules: 0 });
    assert_eq!(line_count(&runs), 4);
}

/// REQ-0678: a failure is run again while an input can't be read, and once
/// more after one that couldn't be read when the failed run began.
#[cfg(unix)]
#[test]
fn an_unreadable_input_keeps_a_failure_from_being_reused() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    let runs = root.join("runs.txt");
    workspace.write("build.gradle.kts", "BROKEN\n");
    gradle_wrapper(
        root,
        &runs,
        "echo 'broken script' >&2; exit 1",
        EMPTY_GRADLE_MODEL,
    );
    let options = workspace.options();
    let check =
        || ensure_model_current(root, &options, SyncCheckMode::AutoSyncIncludingFirst).unwrap();
    let unreadable = root.join("other.gradle");

    assert!(matches!(check(), ModelSyncOutcome::SyncFailed { .. }));
    assert!(matches!(check(), ModelSyncOutcome::FailedSyncCached { .. }));
    std::os::unix::fs::symlink(&unreadable, &unreadable).unwrap();
    assert!(matches!(check(), ModelSyncOutcome::SyncFailed { .. }));
    assert!(matches!(check(), ModelSyncOutcome::SyncFailed { .. }));
    assert_eq!(line_count(&runs), 3);

    // The digests are those of the failed run, which didn't see the file.
    fs::remove_file(&unreadable).unwrap();
    assert!(matches!(check(), ModelSyncOutcome::SyncFailed { .. }));
    assert!(matches!(check(), ModelSyncOutcome::FailedSyncCached { .. }));
    assert_eq!(line_count(&runs), 4);
}

/// REQ-0678: a failed first sync is reused until a build input changes.
#[test]
fn first_sync_reuses_failure_until_build_files_change() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    let runs = root.join("runs.txt");
    workspace.write("build.gradle.kts", "BROKEN\n");
    gradle_wrapper(
        root,
        &runs,
        "if grep -q BROKEN build.gradle.kts; then echo 'broken script' >&2; exit 1; fi",
        EMPTY_GRADLE_MODEL,
    );
    let options = workspace.options();
    let check =
        || ensure_model_current(root, &options, SyncCheckMode::AutoSyncIncludingFirst).unwrap();

    let ModelSyncOutcome::SyncFailed { error, .. } = check() else {
        panic!("the first sync must report the build failure");
    };
    assert!(error.contains("broken script"), "{error}");
    assert!(load_project_config(root).unwrap().is_none());
    assert_eq!(
        check(),
        ModelSyncOutcome::FailedSyncCached {
            error,
            stale: Vec::new()
        }
    );
    assert_eq!(line_count(&runs), 1);

    workspace.write("build.gradle.kts", "plugins { java }\n");
    assert_eq!(check(), ModelSyncOutcome::FirstSynced { modules: 0 });
    assert_eq!(check(), ModelSyncOutcome::Current);
    assert_eq!(line_count(&runs), 2);
}

/// REQ-1142, REQ-0678: a `pom.xml` Maven can't read fails the sync with
/// Maven's own reason, leaves the last model as it was, and is answered
/// from the record by the second check, which runs no Maven.
#[test]
fn a_broken_pom_fails_once_with_mavens_reason_and_keeps_the_last_model() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    let runs = root.join("runs.txt");
    workspace.write(
        "pom.xml",
        "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId>\
         <artifactId>a</artifactId><version>1</version></project>\n",
    );
    maven_wrapper(
        root,
        &runs,
        "if grep -q 'BROKEN' pom.xml; then\n\
           echo '[ERROR] Non-parseable POM pom.xml: unexpected markup' >&2\n\
           exit 1\n\
         fi",
        &["."],
    );
    let good = sync(root, &workspace.options()).unwrap();
    assert_eq!(good.build_system.as_deref(), Some("maven"));
    assert_eq!(check(&workspace), ModelSyncOutcome::Current);

    workspace.write("pom.xml", "<project>BROKEN\n");
    let ModelSyncOutcome::SyncFailed { error, .. } = check(&workspace) else {
        panic!("a sync Maven reported nothing for must fail");
    };
    assert!(
        error.contains("Non-parseable POM pom.xml: unexpected markup"),
        "{error}"
    );
    let after_failure = line_count(&runs);
    let kept = load_project_config(root).unwrap().unwrap();
    assert_eq!(kept.build_files, good.build_files);
    assert_eq!(kept.synced_at, good.synced_at);

    assert_eq!(
        check(&workspace),
        ModelSyncOutcome::FailedSyncCached {
            error,
            stale: vec![changed_input(root, "pom.xml")]
        }
    );
    assert_eq!(
        line_count(&runs),
        after_failure,
        "the second check must not run Maven again"
    );
    assert_eq!(
        load_project_config(root).unwrap().unwrap().synced_at,
        good.synced_at,
        "the last model Maven vouched for stays published"
    );
}

/// REQ-0678: a root that holds both tools' files keeps the tool the user
/// synced it with when a build file changes, and when a plain sync runs;
/// only naming the other tool changes it.
#[test]
fn a_mixed_root_is_refreshed_with_the_tool_it_was_synced_with() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    let gradle_runs = root.join("gradle-runs.txt");
    let maven_runs = root.join("maven-runs.txt");
    workspace.write("build.gradle.kts", "plugins { java }\n");
    workspace.write(
        "pom.xml",
        "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId>\
         <artifactId>a</artifactId><version>1</version></project>\n",
    );
    gradle_wrapper(root, &gradle_runs, "", EMPTY_GRADLE_MODEL);
    maven_wrapper(root, &maven_runs, "", &["."]);

    let chosen = workspace.options().build_system(BuildSystemOverride::Maven);
    assert_eq!(
        sync(root, &chosen).unwrap().build_system.as_deref(),
        Some("maven")
    );

    workspace.write(
        "pom.xml",
        "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId>\
         <artifactId>a</artifactId><version>2</version></project>\n",
    );
    assert!(matches!(check(&workspace), ModelSyncOutcome::Synced { .. }));
    assert_eq!(
        load_project_config(root)
            .unwrap()
            .unwrap()
            .build_system
            .as_deref(),
        Some("maven"),
        "the automatic sync keeps the chosen tool"
    );
    assert_eq!(
        sync(root, &workspace.options())
            .unwrap()
            .build_system
            .as_deref(),
        Some("maven"),
        "a sync that names no tool keeps the chosen one"
    );
    assert_eq!(line_count(&gradle_runs), 0);

    let other = workspace
        .options()
        .build_system(BuildSystemOverride::Gradle);
    assert_eq!(
        sync(root, &other).unwrap().build_system.as_deref(),
        Some("gradle")
    );
    assert_eq!(line_count(&gradle_runs), 1);
}

/// REQ-0678: a failure the sync can't record is reported with the reason
/// the record wasn't written beside the build's own failure, since the next
/// check has no record to answer from. A sync that can't record that it
/// began starts no build and says why.
#[test]
fn a_failure_that_cannot_be_recorded_is_reported_with_the_reason() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    let runs = root.join("runs.txt");
    workspace.write("build.gradle.kts", "plugins { java }\n");
    gradle_wrapper(root, &runs, "", EMPTY_GRADLE_MODEL);
    sync(root, &workspace.options()).unwrap();

    // The build breaks, and its run puts a directory where the record goes.
    write_script(
        &root.join("gradlew"),
        &format!(
            "case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
             echo x >> '{}'\n\
             rm -f .vlie/sync-run.json && mkdir -p .vlie/sync-run.json/held\n\
             echo 'BUILD FAILED: broken script' >&2\n\
             exit 1\n",
            runs.display()
        ),
    );
    workspace.write("build.gradle.kts", "plugins { java }\n// broken\n");

    let ModelSyncOutcome::SyncFailed { error, .. } = check(&workspace) else {
        panic!("the broken build's sync must fail");
    };
    assert!(error.contains("broken script"), "{error}");
    assert!(
        error.contains("the failure couldn't be recorded in .vlie/sync-run.json"),
        "{error}"
    );
    assert_eq!(line_count(&runs), 2);

    // With the record still unwritable, no build starts, and the check says
    // why instead of failing the same way in silence.
    let ModelSyncOutcome::SyncFailed { error, .. } = check(&workspace) else {
        panic!("a sync that can't record its run must fail");
    };
    assert!(
        error.contains("couldn't record its run in .vlie/sync-run.json"),
        "{error}"
    );
    assert_eq!(line_count(&runs), 2);
    let explicit = sync(root, &workspace.options()).unwrap_err();
    assert!(
        matches!(explicit, SyncError::RunUnrecorded(_)),
        "{explicit:?}"
    );

    // Once the record can be written, the failure is recorded and answers
    // the next check.
    fs::remove_dir_all(root.join(".vlie/sync-run.json")).unwrap();
    write_script(
        &root.join("gradlew"),
        &format!(
            "case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
             echo x >> '{}'\n\
             echo 'BUILD FAILED: broken script' >&2\n\
             exit 1\n",
            runs.display()
        ),
    );
    assert!(matches!(
        check(&workspace),
        ModelSyncOutcome::SyncFailed { .. }
    ));
    assert_eq!(line_count(&runs), 3);
    assert!(matches!(
        check(&workspace),
        ModelSyncOutcome::FailedSyncCached { .. }
    ));
    assert_eq!(line_count(&runs), 3);
}

/// A model recording the hashes of `workspace`'s build files now.
fn recorded(workspace: &Workspace) -> ProjectConfig {
    recorded_at(&workspace.root)
}

/// The input `name` under `root` with other content than recorded.
fn changed_input(root: &std::path::Path, name: &str) -> StaleInput {
    StaleInput {
        path: root.join(name),
        change: InputChange::Changed,
    }
}

/// A model recording the hashes of the build files of `root` now.
fn recorded_at(root: &std::path::Path) -> ProjectConfig {
    let mut model: ProjectConfig =
        serde_json::from_str(EMPTY_GRADLE_MODEL).expect("the empty model parses");
    model.build_files = Some(collect_build_file_hashes(root, Some(&model)));
    model.model_features = MODEL_FEATURES;
    model
}

/// REQ-1132: a model is current until a build file is edited, added or
/// removed, and names each such file.
#[test]
fn a_model_is_stale_once_a_build_file_is_edited_added_or_removed() {
    let workspace = Workspace::new();
    let root = &workspace.root;
    workspace.write("build.gradle.kts", "plugins { java }\n");
    workspace.write("gradle.properties", "a=b\n");
    let model = recorded(&workspace);
    assert_eq!(model_freshness(root, &model), Freshness::Current);

    workspace.write("build.gradle.kts", "plugins { application }\n");
    workspace.write("settings.gradle.kts", "rootProject.name = \"a\"\n");
    fs::remove_file(root.join("gradle.properties")).unwrap();
    let changed = [
        ("build.gradle.kts", InputChange::Changed),
        ("gradle.properties", InputChange::Deleted),
        ("settings.gradle.kts", InputChange::Created),
    ]
    .map(|(name, change)| StaleInput {
        path: root.join(name),
        change,
    })
    .into();
    let freshness = model_freshness(root, &model);
    assert_eq!(freshness, Freshness::Stale { changed });
    assert_eq!(
        stale_anchors(root, freshness.changed()),
        ["build.gradle.kts", "settings.gradle.kts"].map(|name| root.join(name)),
        "a removed file holds no diagnostic"
    );
}

/// REQ-1132: when every change is a removal, the diagnostic goes on the
/// root's build descriptor, or on the model where the build is gone.
#[test]
fn a_removal_is_anchored_at_the_root_descriptor() {
    let workspace = Workspace::new();
    let root = &workspace.root;
    let gone = [StaleInput {
        path: root.join("gradle.properties"),
        change: InputChange::Deleted,
    }];
    assert_eq!(
        stale_anchors(root, &gone),
        [root.join(".vlie/project.json")]
    );
    workspace.write("build.gradle", "plugins { id 'java' }\n");
    assert_eq!(stale_anchors(root, &gone), [root.join("build.gradle")]);
    assert!(stale_anchors(root, &[]).is_empty());
}

/// REQ-1127, REQ-0678: the model's information level and hash presence
/// determine freshness independently of its timestamp or writer release.
#[test]
fn older_model_features_trigger_automatic_sync() {
    let workspace = Workspace::new();
    let root = &workspace.root;
    let runs = root.join("runs");
    workspace.write("build.gradle.kts", "plugins { java }\n");
    gradle_wrapper(root, &runs, "", EMPTY_GRADLE_MODEL);
    let mut model = recorded(&workspace);
    model.model_features = MODEL_FEATURES - 1;
    write_project_config(root, &model).unwrap();
    let stale = Freshness::Stale {
        changed: vec![changed_input(root, ".vlie/project.json")],
    };
    assert_eq!(model_freshness(root, &model), stale);
    assert_eq!(
        ensure_model_current(root, &workspace.options(), SyncCheckMode::NoSync).unwrap(),
        ModelSyncOutcome::Skipped(stale.clone())
    );
    assert!(
        ensure_model_current(root, &workspace.options(), SyncCheckMode::AutoSync)
            .unwrap_err()
            .is_untrusted()
    );
    assert_eq!(line_count(&runs), 0);
    workspace.trust(root);
    assert_eq!(check(&workspace), ModelSyncOutcome::Synced { modules: 0 });
    let mut model = load_project_config(root).unwrap().unwrap();
    assert_eq!(model.model_features, MODEL_FEATURES);
    assert_eq!(check(&workspace), ModelSyncOutcome::Current);
    assert_eq!(line_count(&runs), 1);

    let path = root.join(".vlie/project.json");
    let mut json: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    json["writer_version"] = serde_json::json!("0.0.1");
    fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
    assert_eq!(check(&workspace), ModelSyncOutcome::Current);
    assert_eq!(line_count(&runs), 1);

    model.model_features = MODEL_FEATURES + 1;
    assert_eq!(model_freshness(root, &model), Freshness::Current);
    model.model_features = MODEL_FEATURES;
    model.build_files = None;
    model.synced_at = Some("2999-01-01T00:00:00Z".into());
    assert_eq!(model_freshness(root, &model), stale);
}

/// A hand-written model can be stale even without a build tool to refresh it.
#[test]
fn stale_model_without_a_build_tool_can_still_be_used() {
    let workspace = Workspace::new();
    let root = &workspace.root;
    workspace.write(".vlie/project.json", EMPTY_GRADLE_MODEL);
    assert_eq!(
        check(&workspace),
        ModelSyncOutcome::Skipped(Freshness::Stale {
            changed: vec![changed_input(root, ".vlie/project.json")]
        })
    );
    assert!(!root.join(".vlie/sync.lock").exists());
}

/// REQ-1132, REQ-0756: `--no-sync` reports a stale model in an untrusted
/// workspace, and runs no build and takes no lock.
#[test]
fn no_sync_reports_a_stale_model_without_running_a_build() {
    let workspace = Workspace::new();
    let root = &workspace.root;
    let runs = root.join("sync-count.txt");
    workspace.write("build.gradle.kts", "plugins { java }\n");
    gradle_wrapper(root, &runs, "", EMPTY_GRADLE_MODEL);
    let no_sync = || {
        ensure_model_current(root, &workspace.options(), SyncCheckMode::NoSync)
            .expect("`--no-sync` refuses nothing")
    };
    assert_eq!(no_sync(), ModelSyncOutcome::Skipped(Freshness::Unknown));
    assert!(no_sync().stale_build_files().is_empty());

    write_project_config(root, &recorded(&workspace)).unwrap();
    assert_eq!(no_sync(), ModelSyncOutcome::Skipped(Freshness::Current));

    workspace.write("build.gradle.kts", "plugins { application }\n");
    assert_eq!(
        no_sync().stale_build_files(),
        [changed_input(root, "build.gradle.kts")]
    );
    assert_eq!(line_count(&runs), 0);
    assert!(!root.join(".vlie/sync.lock").exists());
}

/// REQ-1132: a check that waited while another sync published a model, and
/// then finds its own build failing, names what differs from that model, not
/// from the one it read first.
#[test]
fn a_failure_after_waiting_names_what_changed_since_the_published_model() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    workspace.write("build.gradle.kts", "plugins { java }\n");
    write_script(&root.join("gradlew"), "#!/bin/sh\nexit 1\n");
    write_project_config(root, &recorded(&workspace)).unwrap();
    workspace.write("build.gradle.kts", "plugins { application }\n");

    let lock = fs::File::create(root.join(".vlie/sync.lock")).unwrap();
    lock.lock().unwrap();
    let outcome = std::thread::scope(|scope| {
        let waiting = scope.spawn(|| check(&workspace));
        // Long enough for the check to compare once and wait for the lock.
        std::thread::sleep(std::time::Duration::from_secs(2));
        write_project_config(root, &recorded(&workspace)).unwrap();
        workspace.write("settings.gradle.kts", "rootProject.name = \"a\"\n");
        lock.unlock().unwrap();
        waiting.join().unwrap()
    });
    assert!(
        matches!(outcome, ModelSyncOutcome::SyncFailed { .. }),
        "{outcome:?}"
    );
    let settings = [StaleInput {
        path: root.join("settings.gradle.kts"),
        change: InputChange::Created,
    }];
    assert_eq!(outcome.stale_build_files(), settings);
    let cached = check(&workspace);
    assert!(
        matches!(cached, ModelSyncOutcome::FailedSyncCached { .. }),
        "{cached:?}"
    );
    assert_eq!(cached.stale_build_files(), settings);
}

/// REQ-1132: what a watcher must cover are the inputs the hashes are read
/// from: files of any name, declared files that are missing, and directories
/// outside the folder.
#[test]
fn a_change_to_any_build_input_is_recognized() {
    let workspace = Workspace::new();
    let root = workspace.root.join("app");
    let write = |rel: &str, text: &str| workspace.write(rel, text);
    write(
        "app/settings.gradle",
        "includeBuild('../shared')\n\
         dependencyResolutionManagement { versionCatalogs { \
         create('c') { from(files('gradle/custom-deps.toml')) } } }\n",
    );
    write("app/build.gradle", "apply from: 'scripts/later.txt'\n");
    write(
        "app/pom.xml",
        "<project><parent><relativePath>../company.xml</relativePath></parent></project>",
    );
    write("company.xml", "<project/>");
    write("shared/build.gradle", "plugins { id 'java' }\n");
    write("app/buildSrc/src/main/resources/conventions.txt", "1\n");
    let model = recorded_at(&root);
    let (_, inputs) = check_model(&root, Some(&model));

    let base = &workspace.root;
    for input in [
        "company.xml",
        // Declared, and not there yet.
        "app/gradle/custom-deps.toml",
        "app/scripts/later.txt",
        "app/buildSrc/src/main/resources/conventions.txt",
        "app/buildSrc/src/main/resources/added.txt",
        // A removed or moved directory takes its build files along.
        "shared",
        "app/buildSrc",
        "shared/sub/build.gradle",
        "app/.vlie/project.json",
    ] {
        assert!(inputs.affected_by(&base.join(input)), "{input}");
    }
    for other in [
        "app/src/main/java/App.java",
        "app/notes.txt",
        "app/build/tmp/build.gradle",
        "app/.vlie/sync.lock",
        "elsewhere/build.gradle",
    ] {
        assert!(!inputs.affected_by(&base.join(other)), "{other}");
    }
}

/// REQ-0678: a failure is answered from its record while the files the build
/// read are the same, and dependency verification reads its checksums, so
/// adding the missing one runs the build again.
#[test]
fn a_failed_verification_is_retried_once_its_metadata_changes() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    let runs = root.join("runs");
    workspace.write("build.gradle", "plugins { id 'java' }\n");
    workspace.write("gradle/verification-metadata.xml", "<components/>\n");
    gradle_wrapper(
        root,
        &runs,
        "grep -q checksum gradle/verification-metadata.xml || exit 1",
        EMPTY_GRADLE_MODEL,
    );
    write_project_config(root, &recorded(&workspace)).unwrap();
    workspace.write("gradle.properties", "a=b\n");

    assert!(matches!(
        check(&workspace),
        ModelSyncOutcome::SyncFailed { .. }
    ));
    assert!(matches!(
        check(&workspace),
        ModelSyncOutcome::FailedSyncCached { .. }
    ));
    assert_eq!(line_count(&runs), 1);

    workspace.write("gradle/verification-metadata.xml", "<checksum/>\n");
    assert_eq!(check(&workspace), ModelSyncOutcome::Synced { modules: 0 });
}

/// REQ-0678: a build that writes its own lockfile changes an input while it
/// runs. The second run writes the same one, so the sync publishes and the
/// next check finds the model current instead of running the build forever.
#[test]
fn a_lockfile_the_build_writes_settles_on_the_second_run() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    let runs = root.join("runs");
    workspace.write("build.gradle", "plugins { id 'java' }\n");
    gradle_wrapper(
        root,
        &runs,
        "echo 'com.acme:lib:1.0=compileClasspath' > gradle.lockfile",
        EMPTY_GRADLE_MODEL,
    );

    let published = sync(root, &workspace.options()).unwrap();

    assert_eq!(line_count(&runs), 2);
    let recorded = published.build_files.as_ref().unwrap();
    assert!(recorded.contains_key("gradle.lockfile"), "{recorded:?}");
    assert_eq!(check(&workspace), ModelSyncOutcome::Current);
    assert_eq!(line_count(&runs), 2);
}

/// REQ-0678: a model that an earlier version synced doesn't record an input
/// that version didn't know, which costs one sync.
#[test]
fn an_input_a_model_does_not_record_costs_one_sync() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    let runs = root.join("runs");
    workspace.write("build.gradle", "plugins { id 'java' }\n");
    workspace.write("gradle.lockfile", "com.acme:lib:1.0=compileClasspath\n");
    gradle_wrapper(root, &runs, "", EMPTY_GRADLE_MODEL);
    let mut earlier = recorded(&workspace);
    let files = earlier.build_files.as_mut().unwrap();
    assert!(files.remove("gradle.lockfile").is_some());
    write_project_config(root, &earlier).unwrap();

    assert_eq!(check(&workspace), ModelSyncOutcome::Synced { modules: 0 });
    assert_eq!(check(&workspace), ModelSyncOutcome::Current);
    assert_eq!(line_count(&runs), 1);
}

/// REQ-0678: `SyncOptions::with_on_start` fires only immediately before a
/// build tool starts, never for current, skipped, untrusted, or cached-failed
/// outcomes.
#[test]
fn with_on_start_stays_silent_unless_a_build_tool_starts() {
    use parking_lot::Mutex;
    use std::sync::Arc;
    use vlie_sync_dispatch::SyncStart;

    let workspace = Workspace::new();
    let root = &workspace.root;
    let runs = root.join("sync-count.txt");
    workspace.write("build.gradle.kts", "plugins { java }\n");
    gradle_wrapper(
        root,
        &runs,
        "if grep -q 'BROKEN' build.gradle.kts; then\n\
           echo 'BUILD FAILED: broken script' >&2\n\
           exit 1\n\
         fi",
        EMPTY_GRADLE_MODEL,
    );

    let events: Arc<Mutex<Vec<SyncStart>>> = Arc::new(Mutex::new(Vec::new()));
    let options = || {
        let log = Arc::clone(&events);
        workspace.options().with_on_start(move |start| {
            log.lock().push(start);
        })
    };
    let take_events = || std::mem::take(&mut *events.lock());

    // Untrusted first sync -> UntrustedUnsynced, hook stays silent.
    let outcome =
        ensure_model_current(root, &options(), SyncCheckMode::AutoSyncIncludingFirst).unwrap();
    assert_eq!(
        outcome,
        ModelSyncOutcome::UntrustedUnsynced {
            build_tool: "Gradle",
        }
    );
    assert!(take_events().is_empty());

    // `--no-sync` -> Skipped, hook stays silent.
    let outcome = ensure_model_current(root, &options(), SyncCheckMode::NoSync).unwrap();
    assert!(matches!(outcome, ModelSyncOutcome::Skipped(_)));
    assert!(take_events().is_empty());

    // Trusted first sync -> fires once with `first_sync: true`.
    workspace.trust(root);
    let outcome =
        ensure_model_current(root, &options(), SyncCheckMode::AutoSyncIncludingFirst).unwrap();
    assert_eq!(outcome, ModelSyncOutcome::FirstSynced { modules: 0 });
    assert_eq!(
        take_events(),
        vec![SyncStart {
            build_tool: "Gradle",
            first_sync: true,
        }]
    );

    // Current model -> hook stays silent.
    let outcome =
        ensure_model_current(root, &options(), SyncCheckMode::AutoSyncIncludingFirst).unwrap();
    assert_eq!(outcome, ModelSyncOutcome::Current);
    assert!(take_events().is_empty());

    // Revoke trust and edit build file -> Untrusted error, hook stays silent.
    workspace.revoke(root);
    workspace.write("build.gradle.kts", "plugins { java }\n// untrusted edit\n");
    let err =
        ensure_model_current(root, &options(), SyncCheckMode::AutoSyncIncludingFirst).unwrap_err();
    assert!(err.is_untrusted(), "{err}");
    assert!(take_events().is_empty());

    // Re-trust with a broken build -> SyncFailed fires once, then cached
    // failure keeps the hook silent.
    workspace.trust(root);
    workspace.write("build.gradle.kts", "BROKEN\n");
    let failed =
        ensure_model_current(root, &options(), SyncCheckMode::AutoSyncIncludingFirst).unwrap();
    assert!(matches!(failed, ModelSyncOutcome::SyncFailed { .. }));
    assert_eq!(
        take_events(),
        vec![SyncStart {
            build_tool: "Gradle",
            first_sync: false,
        }]
    );

    let cached =
        ensure_model_current(root, &options(), SyncCheckMode::AutoSyncIncludingFirst).unwrap();
    assert!(matches!(cached, ModelSyncOutcome::FailedSyncCached { .. }));
    assert!(take_events().is_empty());
}
