// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The freshness check before an answer (REQ-0678): which files make a
//! model stale, which tool syncs it again, and what a failed sync leaves.

use std::fs;

use vlie_project::{
    BuildSystemOverride, ModelSyncOutcome, ProjectConfig, SyncCheckMode, SyncError,
    collect_build_file_hashes, ensure_model_current, load_project_config, sync,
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

    // A model with no hashes counts as current even when untrusted.
    workspace.write(".vlie/project.json", EMPTY_GRADLE_MODEL);
    assert_eq!(check(&workspace), ModelSyncOutcome::Current);

    // An explicit sync of the trusted workspace records the hashes.
    workspace.trust(root);
    let synced = sync(root, &options).unwrap();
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
        ModelSyncOutcome::Skipped
    );
    assert_eq!(line_count(&runs), 1);

    // Trusted again: synced once.
    workspace.trust(root);
    assert_eq!(check(&workspace), ModelSyncOutcome::Synced { modules: 0 });
    assert_eq!(line_count(&runs), 2);

    // A broken build fails once; the second check answers from the record.
    workspace.write("build.gradle.kts", "BROKEN\n");
    let ModelSyncOutcome::SyncFailed { error } = check(&workspace) else {
        panic!("the broken build's sync must fail");
    };
    assert!(error.contains("broken script"), "{error}");
    assert_eq!(line_count(&runs), 3);
    assert_eq!(
        check(&workspace),
        ModelSyncOutcome::FailedSyncCached { error }
    );
    assert_eq!(line_count(&runs), 3);
    // The last synced model stays on disk.
    assert!(load_project_config(root).unwrap().is_some());

    // Another edit is another build to try.
    workspace.write("build.gradle.kts", "plugins { java }\n// v3\n");
    assert_eq!(check(&workspace), ModelSyncOutcome::Synced { modules: 0 });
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

    let ModelSyncOutcome::SyncFailed { error } = check() else {
        panic!("the first sync must report the build failure");
    };
    assert!(error.contains("broken script"), "{error}");
    assert!(load_project_config(root).unwrap().is_none());
    assert_eq!(check(), ModelSyncOutcome::FailedSyncCached { error });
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
    let ModelSyncOutcome::SyncFailed { error } = check(&workspace) else {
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
        ModelSyncOutcome::FailedSyncCached { error }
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

    let ModelSyncOutcome::SyncFailed { error } = check(&workspace) else {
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
    let ModelSyncOutcome::SyncFailed { error } = check(&workspace) else {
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
