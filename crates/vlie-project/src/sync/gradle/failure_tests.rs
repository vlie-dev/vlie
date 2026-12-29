// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a Gradle sync fails and what it keeps when it half-succeeds, driven
//! by a fake wrapper in a temporary build.

use super::super::config::FailedBuild;
use std::path::Path;
use std::time::Duration;

use super::super::config::{ProjectConfig, SourceRootConfig};
use super::super::model_file::load_project_config;
use super::*;

/// The JVMs of a host with nothing installed beyond the environment's own.
fn no_jvms() -> Jvms {
    Jvms {
        default: String::new(),
        installed: Vec::new(),
    }
}

/// A model of one module `:app` whose roots are `paths`, as the init script
/// writes it.
fn model(paths: &[&str]) -> String {
    let mut config: ProjectConfig = serde_json::from_str(
        r#"{"version": 2, "build_system": "gradle",
            "modules": [{"id": ":app", "path": "app", "source_roots": []}]}"#,
    )
    .unwrap();
    config.modules[0].source_roots = paths
        .iter()
        .map(|path| SourceRootConfig {
            path: (*path).into(),
            kind: "source".into(),
            language: Some("kotlin".into()),
            generated: false,
            package_prefix: None,
            excludes: Vec::new(),
        })
        .collect();
    serde_json::to_string(&config).unwrap()
}

/// A build at a new temporary root whose `gradlew` logs each call to
/// `calls.log` and then runs `body` for the model task; the generation
/// task succeeds. The root it returns is canonical.
#[cfg(unix)]
fn build(body: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let wrapper = root.join("gradlew");
    vlie_test_support::write_executable(
        &wrapper,
        format!(
            "#!/bin/sh\necho \"$*\" >> \"$(dirname \"$0\")/calls.log\"\n\
             case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n{body}\n"
        ),
    )
    .unwrap();
    (tmp, root)
}

/// The script lines that write `model` as the run's output.
fn writes(model: &str) -> String {
    format!("mkdir -p .vlie && printf '%s' '{model}' > .vlie/sync-output.json")
}

/// The model task runs the fake wrapper ran.
fn model_runs(root: &Path) -> usize {
    std::fs::read_to_string(root.join("calls.log"))
        .unwrap_or_default()
        .lines()
        .filter(|l| l.contains("vlieProjectModel"))
        .count()
}

/// A preparation task that cannot be planned must leave a partial model
/// and an explicit failure, while permitting other classpath producers to run.
#[cfg(unix)]
#[test]
fn unplannable_classpath_producer_keeps_model_and_failure() {
    let body = format!(
        r#"case "$*" in *'--exclude-task :producer:prepareMetadata'*) {} ;;
         *) printf '%s\n' \
           "Could not determine the dependencies of task ':producer:prepareMetadata'." \
           "> missing input" >&2; exit 1 ;; esac"#,
        writes(&model(&["src/main/kotlin"]))
    );
    let (_tmp, root) = build(&body);
    let options = SyncOptions::new(root.clone());
    let synced = sync_gradle_on(&root, &options, &no_jvms()).unwrap();
    assert!(!synced.is_complete());
    assert!(synced.failed_builds.iter().any(|failure| {
        failure.error.contains(":producer:prepareMetadata")
            && failure.error.contains("missing input")
    }));
    assert_eq!(model_runs(&root), 2);
}

/// REQ-1130: a Gradle that runs past the timeout is killed, the sync fails
/// with the timeout, and no model is written.
#[cfg(unix)]
#[test]
fn a_gradle_running_past_the_timeout_fails_the_sync() {
    let (_tmp, root) = build("exec sleep 60");
    let options = SyncOptions::new(root.clone()).timeout(Duration::from_secs(2));
    let started = std::time::Instant::now();
    let synced = sync_gradle_on(&root, &options, &no_jvms());
    assert!(
        matches!(
            synced,
            Err(SyncError::Timeout {
                tool: BuildTool::Gradle,
                ..
            })
        ),
        "{synced:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(30));
    assert!(!root.join(".vlie/project.json").exists());
}

/// REQ-1139: a wrapper checked out without its executable bit gets it, and
/// the sync goes on.
#[cfg(unix)]
#[test]
fn a_wrapper_that_is_not_executable_is_made_executable_and_synced() {
    use std::os::unix::fs::PermissionsExt;
    let (_tmp, root) = build(&writes(&model(&[])));
    let wrapper = root.join("gradlew");
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o644)).unwrap();
    let synced = sync_gradle_on(&root, &SyncOptions::new(root.clone()), &no_jvms()).unwrap();
    assert!(synced.is_complete());
    let mode = std::fs::metadata(&wrapper).unwrap().permissions().mode();
    assert_eq!(mode & 0o111, 0o111);
}

/// REQ-1131: a wrapper that finds no JVM fails the sync with the request
/// for a JDK.
#[cfg(unix)]
#[test]
fn a_wrapper_without_a_jvm_asks_for_a_jdk() {
    let (_tmp, root) = build(
        "echo \"ERROR: JAVA_HOME is not set and no 'java' command could be found in your \
         PATH.\" >&2\nexit 1",
    );
    let synced = sync_gradle_on(&root, &SyncOptions::new(root.clone()), &no_jvms());
    let Err(error) = synced else {
        panic!("synced without a JVM");
    };
    assert!(matches!(error, SyncError::NoJvm), "{error:?}");
    assert!(error.to_string().contains("JDK 17+"), "{error}");
}

/// REQ-1140: a Gradle that couldn't reach a repository and wrote no model
/// fails the sync with the suggestion to sync offline.
#[cfg(unix)]
#[test]
fn an_unreachable_repository_suggests_an_offline_sync() {
    let (_tmp, root) = build(
        "echo '> Could not resolve com.x:y:1.' >&2\n\
         echo '   > Could not GET https://repo/x. java.net.UnknownHostException: repo' >&2\n\
         exit 1",
    );
    let synced = sync_gradle_on(&root, &SyncOptions::new(root.clone()), &no_jvms());
    let Err(error) = synced else {
        panic!("synced without a network");
    };
    assert!(
        matches!(error, SyncError::Download(ref failures) if failures.iter().all(|f| !f.offline)),
        "{error:?}"
    );
    assert!(
        error.to_string().contains("`vlie sync --offline`"),
        "{error}"
    );
}

/// REQ-1142: a build script that fails gives the sync error the failure
/// report's blocks, not the advice or the noise around them.
#[cfg(unix)]
#[test]
fn a_failing_build_script_gives_what_went_wrong() {
    let (_tmp, root) = build(
        "cat >&2 <<'EOF'\nStarting a Gradle Daemon\n\nFAILURE: Build failed with an \
         exception.\n\n* Where:\nBuild file '/p/build.gradle' line: 7\n\n* What went \
         wrong:\nCould not find method implementatoin()\n\n* Try:\n> Run with --stacktrace.\n\n\
         BUILD FAILED in 2s\nEOF\nexit 1",
    );
    let synced = sync_gradle_on(&root, &SyncOptions::new(root.clone()), &no_jvms());
    let Err(SyncError::GradleFailed(lines)) = synced else {
        panic!("{synced:?}");
    };
    assert_eq!(
        lines,
        "* Where:\nBuild file '/p/build.gradle' line: 7\n* What went wrong:\n\
         Could not find method implementatoin()"
    );
}

/// REQ-8698: a model salvaged from a Gradle that failed after writing it is
/// written, and its root build is recorded as failed, so the model isn't
/// complete.
#[cfg(unix)]
#[test]
fn a_model_from_a_failed_build_is_not_complete() {
    let (_tmp, root) = build(&format!(
        "{}\necho '* What went wrong:' >&2\necho 'Deprecated Gradle features were used' >&2\n\
         exit 1",
        writes(&model(&[]))
    ));
    let synced = sync_gradle_on(&root, &SyncOptions::new(root.clone()), &no_jvms()).unwrap();
    assert!(!synced.is_complete());
    assert_eq!(synced.failed_builds[0].path, ".");
    assert!(
        synced.failed_builds[0]
            .error
            .contains("Deprecated Gradle features"),
        "{:?}",
        synced.failed_builds
    );
    let written = load_project_config(&root).unwrap().unwrap();
    assert_eq!(written.failed_builds, synced.failed_builds);
    assert!(!root.join(".vlie/sync-output.json").exists());
}

/// REQ-8698: a model an interrupted run left is recovered without running
/// Gradle, post-processed as a fresh one is, and recorded as incomplete.
#[cfg(unix)]
#[test]
fn a_recovered_model_is_post_processed_and_not_complete() {
    let (_tmp, root) = build(&writes(&model(&[])));
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(
        root.join(".vlie/sync-output.json"),
        model(&[
            "app/src/main/kotlin",
            "app/build/generated-sources/kotlin-dsl-accessors/kotlin",
        ]),
    )
    .unwrap();
    let synced = sync_gradle_on(&root, &SyncOptions::new(root.clone()), &no_jvms()).unwrap();
    assert_eq!(model_runs(&root), 0, "a recovery runs no Gradle");
    let roots: Vec<&str> = synced.modules[0]
        .source_roots
        .iter()
        .map(|r| r.path.as_str())
        .collect();
    assert_eq!(
        roots,
        ["app/src/main/kotlin"],
        "the Kotlin DSL root is dropped"
    );
    assert!(!synced.is_complete());
    assert_eq!(synced.failed_builds[0].path, ".");
    assert!(synced.failed_builds[0].error.contains("--resync"));
}

/// REQ-8698: under `--resync` an interrupted run's model is discarded and
/// Gradle runs again, so the model is complete.
#[cfg(unix)]
#[test]
fn a_resync_discards_an_interrupted_model_and_runs_gradle() {
    let (_tmp, root) = build(&writes(&model(&["app/src/main/kotlin"])));
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(root.join(".vlie/sync-output.json"), model(&["stale"])).unwrap();
    let options = SyncOptions::new(root.clone()).resync();
    let synced = sync_gradle_on(&root, &options, &no_jvms()).unwrap();
    assert_eq!(model_runs(&root), 1);
    assert!(synced.is_complete(), "{:?}", synced.failed_builds);
    assert_eq!(
        synced.modules[0].source_roots[0].path,
        "app/src/main/kotlin"
    );
}

/// A run killed while writing its output leaves a file that doesn't parse,
/// which is never recovered: Gradle runs again and only its output is read.
#[cfg(unix)]
#[test]
fn a_truncated_interrupted_model_is_not_recovered() {
    let (_tmp, root) = build(&writes(&model(&["app/src/main/kotlin"])));
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(
        root.join(".vlie/sync-output.json"),
        r#"{"version": 2, "mod"#,
    )
    .unwrap();
    let synced = sync_gradle_on(&root, &SyncOptions::new(root.clone()), &no_jvms()).unwrap();
    assert_eq!(model_runs(&root), 1);
    assert!(synced.is_complete());
}

/// A Gradle that failed without writing a model doesn't pick up a stale
/// output file an earlier run left that didn't parse.
#[cfg(unix)]
#[test]
fn a_failed_run_reads_no_stale_output() {
    let (_tmp, root) = build("echo '* What went wrong:' >&2\necho 'broken' >&2\nexit 1");
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(root.join(".vlie/sync-output.json"), "{").unwrap();
    let synced = sync_gradle_on(&root, &SyncOptions::new(root.clone()), &no_jvms());
    assert!(
        matches!(synced, Err(SyncError::GradleFailed(_))),
        "{synced:?}"
    );
}

/// REQ-1142, REQ-8698: a failing Gradle that leaves a truncated
/// `sync-output.json` reports Gradle's failure lines and removes the corrupt
/// file rather than surfacing a JSON parse error.
#[cfg(unix)]
#[test]
fn a_failed_build_with_truncated_output_reports_gradles_error() {
    let (_tmp, root) = build(
        "mkdir -p .vlie && printf '%s' '{\"version\": 2, \"mod' > .vlie/sync-output.json\n\
         echo '* What went wrong:' >&2\necho 'script blew up' >&2\nexit 1",
    );
    let synced = sync_gradle_on(&root, &SyncOptions::new(root.clone()), &no_jvms());
    let Err(SyncError::GradleFailed(lines)) = synced else {
        panic!("{synced:?}");
    };
    assert!(lines.contains("script blew up"), "{lines}");
    assert!(!root.join(".vlie/sync-output.json").exists());
    assert!(!root.join(".vlie/project.json").exists());
}

/// REQ-1127: a built model that breaks a rule fails the sync with the rule
/// and module, whether Gradle then exits zero or not, and nothing is kept.
#[cfg(unix)]
#[test]
fn a_built_model_breaking_a_rule_fails_the_sync_whatever_the_exit_code() {
    for code in [0, 1] {
        let (_tmp, root) = build(&format!(
            "{}\necho '* What went wrong:' >&2\necho 'late failure' >&2\nexit {code}",
            writes(&model(&["../outside/src"]))
        ));
        let synced = sync_gradle_on(&root, &SyncOptions::new(root.clone()), &no_jvms());
        let Err(SyncError::InvalidModel(violation)) = synced else {
            panic!("exit {code}: {synced:?}");
        };
        assert_eq!(violation.module.as_deref(), Some(":app"), "exit {code}");
        assert_eq!(violation.rule, "invalid source path or archive reference");
        assert!(!root.join(".vlie/sync-output.json").exists());
        assert!(!root.join(".vlie/project.json").exists());
    }
}

/// REQ-9907: a Gradle sync keeps the working set the model on disk names,
/// in the model it writes and in the one it returns.
#[cfg(unix)]
#[test]
fn a_gradle_sync_keeps_the_working_set() {
    let (_tmp, root) = build(&writes(&model(&[])));
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{"version": 2, "modules": [], "working_set": [":core"]}"#,
    )
    .unwrap();
    let synced = sync_gradle_on(&root, &SyncOptions::new(root.clone()), &no_jvms()).unwrap();
    assert_eq!(synced.working_set, [":core"]);
    let written = load_project_config(&root).unwrap().unwrap();
    assert_eq!(written.working_set, [":core"]);
}

/// REQ-8698: a Gradle sync run on its own discards the earlier model under
/// `--resync` as [`sync`](super::super::sync) does, so one whose Gradle
/// writes no model leaves none; a plain sync that fails the same way leaves
/// the model it found.
#[cfg(unix)]
#[test]
fn a_failed_gradle_resync_leaves_no_model() {
    for resync in [false, true] {
        let (_tmp, root) = build("echo '* What went wrong:' >&2\necho 'broken' >&2\nexit 1");
        let model = root.join(".vlie/project.json");
        std::fs::create_dir_all(root.join(".vlie")).unwrap();
        std::fs::write(
            &model,
            r#"{"version": 2, "modules": [], "working_set": [":core"]}"#,
        )
        .unwrap();
        let options = SyncOptions::new(root.clone()).resync_if(resync);
        let synced = sync_gradle_on(&root, &options, &no_jvms());
        assert!(
            matches!(synced, Err(SyncError::GradleFailed(_))),
            "resync {resync}: {synced:?}"
        );
        assert_eq!(model.exists(), !resync, "resync {resync}");
    }
}

/// REQ-8698, REQ-9907: a Gradle `--resync` replaces a pre-existing model
/// while keeping the user's working set.
#[cfg(unix)]
#[test]
fn a_gradle_resync_replaces_the_model_and_keeps_the_working_set() {
    let (_tmp, root) = build(&writes(&model(&["app/src/main/kotlin"])));
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        concat!(
            r#"{"version": 2, "working_set": [":core"], "#,
            r#""modules": [{"id": ":stale", "source_roots": []}]}"#,
        ),
    )
    .unwrap();
    let options = SyncOptions::new(root.clone()).resync();
    let synced = sync_gradle_on(&root, &options, &no_jvms()).unwrap();
    assert_eq!(synced.working_set, [":core"]);
    let written = load_project_config(&root).unwrap().unwrap();
    assert_eq!(written.modules.len(), 1);
    assert_eq!(written.modules[0].id, ":app");
    assert_eq!(written.working_set, [":core"]);
}

/// REQ-1127: a sync that ends because its model breaks a rule keeps no raw
/// model, so the next sync runs Gradle again instead of recovering the one
/// that was rejected.
#[cfg(unix)]
#[test]
fn a_rejected_model_is_not_recovered_by_the_next_sync() {
    let (_tmp, root) = build(&writes(&model(&["app/src/main/kotlin"])));
    let options =
        SyncOptions::new(root.clone()).with_trust_policy(crate::TrustPolicy::ClientTrusted);
    let mut flight = super::super::InFlight::starting();
    super::super::build_model(
        &root,
        &options,
        crate::BuildSystem::Gradle,
        None,
        None,
        &mut flight,
    )
    .unwrap();
    assert!(root.join(".vlie/sync-output.json").exists());

    let rejected = crate::sync::refinement::validate_version(0).unwrap_err();
    let _ = flight.record_failure(rejected.into());

    assert!(!root.join(".vlie/sync-output.json").exists());
    sync_gradle_on(&root, &options, &no_jvms()).unwrap();
    assert_eq!(model_runs(&root), 2);
}

/// A model whose module `:app` the init script reports unresolved
/// dependencies for, as its `failed_builds` entry for the root says.
fn model_with_unresolved() -> String {
    let mut config: ProjectConfig = serde_json::from_str(&model(&[])).unwrap();
    config.failed_builds.push(FailedBuild {
        path: ".".into(),
        error: "module :app: 1 unresolved or skipped dependency: org.missing:lib:1.0 (main)".into(),
        unresolved_only: true,
        downloads: Vec::new(),
    });
    serde_json::to_string(&config).unwrap()
}

/// REQ-1140: the text of an exception the init script writes into its model
/// never passed the process runner, so it is rewritten before the model is
/// published, and before an interrupted run's model is recovered.
#[cfg(unix)]
#[test]
fn credentials_in_the_scripts_errors_reach_no_model() {
    let mut said: ProjectConfig = serde_json::from_str(&model(&[])).unwrap();
    said.failed_builds.push(FailedBuild {
        path: ".".into(),
        error: "Could not GET https://me:url-s3cret@repo.example/a.pom, password=field-s3cret"
            .into(),
        unresolved_only: true,
        downloads: Vec::new(),
    });
    let said = serde_json::to_string(&said).unwrap();
    for interrupted in [false, true] {
        let (_tmp, root) = build(&writes(&said));
        if interrupted {
            std::fs::create_dir_all(root.join(".vlie")).unwrap();
            std::fs::write(root.join(".vlie/sync-output.json"), &said).unwrap();
        }
        let synced = sync_gradle_on(&root, &SyncOptions::new(root.clone()), &no_jvms()).unwrap();
        assert_eq!(model_runs(&root), usize::from(!interrupted));
        let error = &synced.failed_builds[0].error;
        assert!(error.contains("repo.example"), "{error}");
        for file in std::fs::read_dir(root.join(".vlie")).unwrap().flatten() {
            let text = std::fs::read_to_string(file.path()).unwrap_or_default();
            assert!(!text.contains("s3cret"), "{:?}: {text}", file.path());
        }
        assert!(!format!("{:?}", synced.failed_builds).contains("s3cret"));
    }
}

/// REQ-8661, REQ-1129: a Gradle that exits successfully with a model that
/// names unresolved dependencies leaves the model incomplete, with the
/// module's report as the root build's one entry.
#[cfg(unix)]
#[test]
fn unresolved_dependencies_in_a_successful_run_make_the_model_incomplete() {
    let (_tmp, root) = build(&writes(&model_with_unresolved()));
    let synced = sync_gradle_on(&root, &SyncOptions::new(root.clone()), &no_jvms()).unwrap();
    assert!(!synced.is_complete());
    assert_eq!(synced.modules.len(), 1);
    assert_eq!(synced.failed_builds.len(), 1, "{:?}", synced.failed_builds);
    assert_eq!(synced.failed_builds[0].path, ".");
    assert!(synced.failed_builds[0].unresolved_only);
    assert!(
        synced.failed_builds[0]
            .error
            .contains("org.missing:lib:1.0")
    );
}

/// REQ-8698, REQ-8661: a run that fails after writing a model with
/// unresolved dependencies keeps both causes in the root build's one entry.
#[cfg(unix)]
#[test]
fn a_failed_run_and_unresolved_dependencies_share_the_root_entry() {
    let (_tmp, root) = build(&format!(
        "{}\necho '* What went wrong:' >&2\necho 'a task failed' >&2\nexit 1",
        writes(&model_with_unresolved())
    ));
    let synced = sync_gradle_on(&root, &SyncOptions::new(root.clone()), &no_jvms()).unwrap();
    assert_eq!(synced.failed_builds.len(), 1, "{:?}", synced.failed_builds);
    assert!(!synced.failed_builds[0].unresolved_only);
    let error = &synced.failed_builds[0].error;
    assert!(error.contains("a task failed"), "{error}");
    assert!(error.contains("org.missing:lib:1.0"), "{error}");
    assert!(
        error.find("a task failed") < error.find("org.missing"),
        "{error}"
    );
}

/// REQ-1127, REQ-8721: a nested Gradle build whose source root traverses up
/// via `..` into the enclosing repository is accepted during nested extraction,
/// rebased onto the enclosing root, and merged without failing the sync.
#[cfg(unix)]
#[test]
fn nested_gradle_build_with_parent_source_root_merges_and_rebases_cleanly() {
    let outer_model = r#"{
        "version": 2,
        "build_system": "gradle",
        "included_builds": ["repo/gradle-build-conventions"],
        "modules": [{
            "id": ":app",
            "path": "app",
            "source_roots": [{"path": "app/src/main/kotlin", "kind": "source", "language": "kotlin"}],
            "compilations": [{"name": "main", "source_roots": ["app/src/main/kotlin"], "scopes": ["compile"]}]
        }]
    }"#;
    let nested_model = r#"{
        "version": 2,
        "build_system": "gradle",
        "modules": [{
            "id": ":conv",
            "path": ".",
            "source_roots": [{"path": "../../libraries/src", "kind": "source", "language": "kotlin"}],
            "compilations": [{"name": "main", "source_roots": ["../../libraries/src"], "scopes": ["compile"]}]
        }]
    }"#;
    let (_tmp, root) = build(&writes(outer_model));
    std::fs::write(root.join("settings.gradle"), "rootProject.name = 'outer'\n").unwrap();
    std::fs::create_dir_all(root.join("app/src/main/kotlin")).unwrap();
    std::fs::write(root.join("app/src/main/kotlin/App.kt"), "class App\n").unwrap();
    std::fs::create_dir_all(root.join("libraries/src")).unwrap();
    std::fs::write(root.join("libraries/src/Shared.kt"), "class Shared\n").unwrap();

    let nested = root.join("repo/gradle-build-conventions");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(
        nested.join("settings.gradle"),
        "rootProject.name = 'conv'\n",
    )
    .unwrap();
    let nested_wrapper = nested.join("gradlew");
    vlie_test_support::write_executable(
        &nested_wrapper,
        format!(
            "#!/bin/sh\ncase \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n{}\n",
            writes(nested_model)
        ),
    )
    .unwrap();

    let options =
        SyncOptions::new(root.clone()).with_trust_policy(crate::TrustPolicy::ClientTrusted);
    let synced = super::super::sync(&root, &options).unwrap();
    assert!(synced.is_complete(), "{:?}", synced.failed_builds);
    let conv = synced
        .modules
        .iter()
        .find(|m| m.id.ends_with(":conv"))
        .expect("nested module merged");
    assert_eq!(
        conv.source_roots
            .iter()
            .map(|r| r.path.as_str())
            .collect::<Vec<_>>(),
        ["libraries/src"]
    );
    assert_eq!(conv.compilations[0].source_roots, ["libraries/src"]);
}

/// REQ-1113, REQ-8661, REQ-8698: a failed or unresolvable source generator
/// during `vlieGenerate` marks only its owning compilation(s)
/// `generated_sources_incomplete` (leaving complete siblings untouched,
/// including a complete `main` beside a failed test-only generator), makes
/// `ProjectConfig::is_complete()` false, and prevents `template::store` from
/// caching the partial model as a complete template.
#[cfg(unix)]
#[test]
fn failed_source_generator_marks_affected_compilation_classpath_incomplete() {
    let raw_model = r#"{
        "version": 2,
        "build_system": "gradle",
        "modules": [
            {
                "id": ":app",
                "path": "app",
                "source_roots": [
                    {"path": "app/src/main/kotlin", "kind": "source", "language": "kotlin"},
                    {"path": "app/src/test/kotlin", "kind": "test", "language": "kotlin"}
                ],
                "compilations": [
                    {"name": "main", "source_roots": ["app/src/main/kotlin"], "scopes": ["compile"]},
                    {"name": "test", "source_roots": ["app/src/test/kotlin"], "scopes": ["test"]}
                ]
            },
            {
                "id": ":scoped",
                "path": "scoped",
                "source_roots": [
                    {"path": "scoped/src/main/kotlin", "kind": "source", "language": "kotlin"},
                    {"path": "scoped/src/test/kotlin", "kind": "test", "language": "kotlin"}
                ],
                "compilations": [
                    {"name": "main", "source_roots": ["scoped/src/main/kotlin"], "scopes": ["compile"]},
                    {"name": "test", "source_roots": ["scoped/src/test/kotlin"], "scopes": ["test"], "depends_on": ["main"]}
                ]
            },
            {
                "id": ":clean",
                "path": "clean",
                "source_roots": [{"path": "clean/src/main/kotlin", "kind": "source", "language": "kotlin"}],
                "compilations": [{"name": "main", "source_roots": ["clean/src/main/kotlin"], "scopes": ["compile"]}]
            }
        ]
    }"#;
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(root.join("settings.gradle"), "rootProject.name = 'demo'\n").unwrap();
    let wrapper = root.join("gradlew");
    vlie_test_support::write_executable(
        &wrapper,
        format!(
            "#!/bin/sh\n\
             case \"$*\" in\n\
               *vlieGenerate*)\n\
                 echo 'vlie-generator-owner: :scoped:generateTestFixtures :scoped test' >&2\n\
                 echo 'vlie-generator-warning: source generator of the main source set in :app cannot be resolved: boom' >&2\n\
                 echo '> Task :scoped:generateTestFixtures FAILED'\n\
                 exit 1\n\
                 ;;\n\
               *vlieProjectModel*)\n\
                 {}\n\
                 exit 0\n\
                 ;;\n\
             esac\n",
            writes(raw_model)
        ),
    )
    .unwrap();

    let options = SyncOptions::new(root.clone());
    let synced = sync_gradle_on(&root, &options, &no_jvms()).unwrap();
    assert!(
        !synced.is_complete(),
        "generator-only failure must make ProjectConfig::is_complete() false"
    );
    assert!(synced.incomplete_report().is_some());

    let is_gen_incomplete = |module: &str, comp: &str| {
        synced
            .modules
            .iter()
            .find(|m| m.id == module)
            .unwrap()
            .compilations
            .iter()
            .find(|c| c.name == comp)
            .unwrap()
            .generated_sources_incomplete
    };
    assert!(is_gen_incomplete(":app", "main"));
    assert!(!is_gen_incomplete(":app", "test"));
    assert!(
        !is_gen_incomplete(":scoped", "main"),
        "a failed test-only generator must not mark the complete main compilation incomplete"
    );
    assert!(is_gen_incomplete(":scoped", "test"));
    assert!(!is_gen_incomplete(":clean", "main"));

    // REQ-8698: template::store must not store an incomplete generator model.
    let cache = tempfile::TempDir::new().unwrap();
    let cache_options = options.with_cache_root(cache.path().to_path_buf());
    if let Some(inputs) =
        crate::sync::template::inputs(&root, crate::wrapper::BuildSystem::Gradle, &cache_options)
    {
        crate::sync::template::store(&root, &cache_options, &inputs, &synced);
        let lock = crate::sync::run::acquire_sync_lock(&root).unwrap();
        assert!(
            crate::sync::template::reuse(
                &lock,
                &root,
                &cache_options,
                crate::wrapper::BuildSystem::Gradle,
            )
            .unwrap()
            .is_none(),
            "partial model with failed source generators must never be cached as a complete template"
        );
    }
}

/// REQ-1113, REQ-8698: skipping a missing native protoc plugin via
/// `-PvlieSkipNativeCodegen=true` preserves the affected compilation's
/// `generated_sources_incomplete` status even when the retry succeeds and
/// across a subsequent model retry.
#[cfg(unix)]
#[test]
fn skipped_native_protoc_plugin_preserves_incomplete_mark_across_retries() {
    let raw_model = r#"{
        "version": 2,
        "build_system": "gradle",
        "modules": [
            {
                "id": ":proto",
                "path": "proto",
                "source_roots": [
                    {"path": "proto/src/main/java", "kind": "source", "language": "java"},
                    {"path": "proto/src/test/java", "kind": "test", "language": "java"}
                ],
                "compilations": [
                    {"name": "main", "source_roots": ["proto/src/main/java"], "scopes": ["compile"]},
                    {"name": "test", "source_roots": ["proto/src/test/java"], "scopes": ["test"], "depends_on": ["main"]}
                ]
            },
            {
                "id": ":clean",
                "path": "clean",
                "source_roots": [{"path": "clean/src/main/java", "kind": "source", "language": "java"}],
                "compilations": [{"name": "main", "source_roots": ["clean/src/main/java"], "scopes": ["compile"]}]
            }
        ]
    }"#;
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let wrapper = root.join("gradlew");
    vlie_test_support::write_executable(
        &wrapper,
        format!(
            "#!/bin/sh\n\
             case \"$*\" in\n\
               *vlieGenerate*)\n\
                 case \"$*\" in\n\
                   *vlieSkipNativeCodegen*)\n\
                     echo 'vlie-generator-skipped: :proto:generateProto main' >&2\n\
                     exit 0\n\
                     ;;\n\
                   *)\n\
                     echo 'vlie-generator-owner: :proto:generateProto :proto main' >&2\n\
                     echo 'vlie-native-codegen: :proto:generateProto grpc' >&2\n\
                     exit 1\n\
                     ;;\n\
                 esac\n\
                 ;;\n\
               *vlieProjectModel*)\n\
                 case \"$*\" in\n\
                   *vlieSubstituteDeadJcenterPlugins*)\n\
                     {}\n\
                     exit 0\n\
                     ;;\n\
                   *)\n\
                     echo \"Could not resolve all files for configuration ':classpath'.\" >&2\n\
                     echo 'Could not find org.jfrog.buildinfo:build-info-extractor:2.24.2.' >&2\n\
                     exit 1\n\
                     ;;\n\
                 esac\n\
                 ;;\n\
             esac\n",
            writes(raw_model)
        ),
    )
    .unwrap();

    let synced = sync_gradle_on(&root, &SyncOptions::new(root.clone()), &no_jvms()).unwrap();
    assert!(!synced.is_complete());
    let incomplete = synced.incomplete_compilations();
    assert!(incomplete.contains(&(":proto".into(), "main".into())));
    assert!(
        incomplete.contains(&(":proto".into(), "test".into())),
        "test compilation depending on proto:main must inherit missing generated sources"
    );
    assert!(!incomplete.contains(&(":clean".into(), "main".into())));
}

/// REQ-1113, REQ-8698: a global `:vlieGenerate` planning failure marks all
/// compilations incomplete, and interrupted raw-model recovery restores the
/// persisted generation-failure attribution from `sync-generation.json`.
#[cfg(unix)]
#[test]
fn global_generation_failure_and_interrupted_recovery_preserve_incomplete_marks() {
    let raw_model = r#"{
        "version": 2,
        "build_system": "gradle",
        "modules": [
            {
                "id": ":app",
                "path": "app",
                "source_roots": [
                    {"path": "app/src/main/kotlin", "kind": "source", "language": "kotlin"},
                    {"path": "app/src/test/kotlin", "kind": "test", "language": "kotlin"}
                ],
                "compilations": [
                    {"name": "main", "source_roots": ["app/src/main/kotlin"], "scopes": ["compile"]},
                    {"name": "test", "source_roots": ["app/src/test/kotlin"], "scopes": ["test"]}
                ]
            }
        ]
    }"#;

    // Case 1: `:vlieGenerate` itself cannot be planned, while `vlieProjectModel` succeeds.
    {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let wrapper = root.join("gradlew");
        vlie_test_support::write_executable(
            &wrapper,
            format!(
                "#!/bin/sh\n\
                 case \"$*\" in\n\
                   *vlieGenerate*)\n\
                     echo \"Could not determine the dependencies of task ':vlieGenerate'.\" >&2\n\
                     echo '> configuration broke' >&2\n\
                     exit 1\n\
                     ;;\n\
                   *vlieProjectModel*)\n\
                     {}\n\
                     exit 0\n\
                     ;;\n\
                 esac\n",
                writes(raw_model)
            ),
        )
        .unwrap();

        let synced = sync_gradle_on(&root, &SyncOptions::new(root.clone()), &no_jvms()).unwrap();
        assert!(!synced.is_complete());
        assert!(synced.modules[0].compilations[0].generated_sources_incomplete);
        assert!(synced.modules[0].compilations[1].generated_sources_incomplete);
    }

    // Case 2: interrupted sync left raw `sync-output.json` + `sync-generation.json`.
    {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let wrapper = root.join("gradlew");
        vlie_test_support::write_executable(&wrapper, "#!/bin/sh\nexit 99\n").unwrap();
        let vlie_dir = root.join(".vlie");
        std::fs::create_dir_all(&vlie_dir).unwrap();
        std::fs::write(vlie_dir.join("sync-output.json"), raw_model).unwrap();
        std::fs::write(
            vlie_dir.join("sync-generation.json"),
            r#"{"all_failed":false,"failed_modules":[],"failed_compilations":[[":app","test"]],"reasons":["source generator task :app:generateTestSources failed"]}"#,
        )
        .unwrap();

        let synced = sync_gradle_on(&root, &SyncOptions::new(root.clone()), &no_jvms()).unwrap();
        assert!(!synced.is_complete());
        assert!(!synced.modules[0].compilations[0].generated_sources_incomplete);
        assert!(synced.modules[0].compilations[1].generated_sources_incomplete);
        assert!(
            !vlie_dir.join("sync-generation.json").exists(),
            "sidecar generation state must be removed once the recovered model is published"
        );
    }
}

/// A compile task that fails on the user's own Java, Kotlin, or mixed sources
/// during `vlieGenerate` must not mark the model or compilation incomplete,
/// while a real generator task failing in the same run still marks its owning
/// compilation incomplete.
#[cfg(unix)]
#[test]
fn compile_task_failing_on_user_sources_does_not_mark_model_incomplete() {
    let run_case = |label: &str, raw_model: &str, generate_body: &str| {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let wrapper = root.join("gradlew");
        vlie_test_support::write_executable(
            &wrapper,
            format!(
                "#!/bin/sh\n\
                 case \"$*\" in\n\
                   *vlieGenerate*)\n\
                     {generate_body}\n\
                     ;;\n\
                   *vlieProjectModel*)\n\
                     {}\n\
                     exit 0\n\
                     ;;\n\
                 esac\n",
                writes(raw_model)
            ),
        )
        .unwrap();
        sync_gradle_on(&root, &SyncOptions::new(root.clone()), &no_jvms())
            .unwrap_or_else(|e| panic!("{label}: sync failed: {e}"))
    };

    // Case 1: Java module whose :app:compileJava fails on a user type error.
    let java_model = r#"{
        "version": 2,
        "build_system": "gradle",
        "modules": [{
            "id": ":app",
            "path": "app",
            "source_roots": [{"path": "app/src/main/java", "kind": "source", "language": "java"}],
            "compilations": [{"name": "main", "source_roots": ["app/src/main/java"], "scopes": ["compile"]}]
        }]
    }"#;
    let synced = run_case(
        "java",
        java_model,
        "cat >&2 <<'EOF'\n\
         FAILURE: Build failed with an exception.\n\
         \n\
         * What went wrong:\n\
         Execution failed for task ':app:compileJava'.\n\
         > Compilation failed; see the compiler output below.\n\
           /p/app/src/main/java/example/App.java:6: error: incompatible types: String cannot be converted to int\n\
               int broken = \"wrong\";\n\
                            ^\n\
           1 error\n\
         EOF\n\
         exit 1",
    );
    assert!(
        synced.is_complete(),
        "Java compile error on user sources must not make model incomplete: {:?}",
        synced.failed_builds
    );
    assert!(synced.incomplete_compilations().is_empty());

    // Case 2: Kotlin module whose :app:compileKotlin fails on a user type error.
    let kotlin_model = r#"{
        "version": 2,
        "build_system": "gradle",
        "modules": [{
            "id": ":app",
            "path": "app",
            "source_roots": [{"path": "app/src/main/kotlin", "kind": "source", "language": "kotlin"}],
            "compilations": [{"name": "main", "source_roots": ["app/src/main/kotlin"], "scopes": ["compile"]}]
        }]
    }"#;
    let synced = run_case(
        "kotlin",
        kotlin_model,
        "cat >&2 <<'EOF'\n\
         e: file:///p/app/src/main/kotlin/App.kt:3:14 Initializer type mismatch: expected 'Int', actual 'String'.\n\
         \n\
         FAILURE: Build failed with an exception.\n\
         \n\
         * What went wrong:\n\
         Execution failed for task ':app:compileKotlin'.\n\
         > A failure occurred while executing org.jetbrains.kotlin.compilerRunner.GradleCompilerRunnerWithWorkers$GradleKotlinCompilerWorkAction\n\
            > Compilation error. See log for more details\n\
         EOF\n\
         exit 1",
    );
    assert!(
        synced.is_complete(),
        "Kotlin compile error on user sources must not make model incomplete: {:?}",
        synced.failed_builds
    );
    assert!(synced.incomplete_compilations().is_empty());

    // Case 3: Mixed Java + Kotlin root module (like tools/acceptance/gradle)
    // where :compileJava fails on a user type error.
    let mixed_model = r#"{
        "version": 2,
        "build_system": "gradle",
        "modules": [{
            "id": ":",
            "path": ".",
            "source_roots": [
                {"path": "src/main/java", "kind": "source", "language": "java"},
                {"path": "src/main/kotlin", "kind": "source", "language": "kotlin"}
            ],
            "compilations": [{
                "name": "main",
                "source_roots": ["src/main/java", "src/main/kotlin"],
                "scopes": ["compile"]
            }]
        }]
    }"#;
    let synced = run_case(
        "mixed",
        mixed_model,
        "cat >&2 <<'EOF'\n\
         FAILURE: Build failed with an exception.\n\
         \n\
         * What went wrong:\n\
         Execution failed for task ':compileJava'.\n\
         > Compilation failed; see the compiler output below.\n\
           /p/src/main/java/example/App.java:10: error: incompatible types: String cannot be converted to int\n\
               int broken = \"wrong\";\n\
                            ^\n\
           1 error\n\
         EOF\n\
         exit 1",
    );
    assert!(
        synced.is_complete(),
        "mixed Java/Kotlin module with Java compile error must stay complete: {:?}",
        synced.failed_builds
    );
    assert!(synced.incomplete_compilations().is_empty());

    // Case 4: Combined run where :clean:compileJava fails on user sources and
    // :gen:generateSources (a real generator) fails in the same build.
    let combined_model = r#"{
        "version": 2,
        "build_system": "gradle",
        "modules": [
            {
                "id": ":clean",
                "path": "clean",
                "source_roots": [{"path": "clean/src/main/java", "kind": "source", "language": "java"}],
                "compilations": [{"name": "main", "source_roots": ["clean/src/main/java"], "scopes": ["compile"]}]
            },
            {
                "id": ":gen",
                "path": "gen",
                "source_roots": [{"path": "gen/src/main/java", "kind": "source", "language": "java"}],
                "compilations": [{"name": "main", "source_roots": ["gen/src/main/java"], "scopes": ["compile"]}]
            }
        ]
    }"#;
    let synced = run_case(
        "combined",
        combined_model,
        "cat >&2 <<'EOF'\n\
         vlie-generator-owner: :gen:generateSources :gen main\n\
         FAILURE: Build completed with 2 failures.\n\
         \n\
         1: Task failed with an exception.\n\
         -----------\n\
         * What went wrong:\n\
         Execution failed for task ':clean:compileJava'.\n\
         > Compilation failed; see the compiler output below.\n\
           /p/clean/src/main/java/App.java:3: error: incompatible types\n\
         ==============================================================================\n\
         \n\
         2: Task failed with an exception.\n\
         -----------\n\
         * What went wrong:\n\
         Execution failed for task ':gen:generateSources'.\n\
         > generator failed\n\
         ==============================================================================\n\
         EOF\n\
         exit 1",
    );
    assert!(!synced.is_complete());
    let incomplete = synced.incomplete_compilations();
    assert!(
        incomplete.contains(&(":gen".into(), "main".into())),
        "failed real generator task must mark its owning compilation incomplete: {incomplete:?}"
    );
    assert!(
        !incomplete.contains(&(":clean".into(), "main".into())),
        "user Java compile error must not mark :clean incomplete beside a real generator failure: {incomplete:?}"
    );
}

/// When the `-PvlieSkipNativeCodegen=true` generation retry fails solely on a
/// user compile error, the skip flag stays in the subsequent `vlieProjectModel`
/// arguments and only the skipped proto compilation is marked incomplete.
#[cfg(unix)]
#[test]
fn native_codegen_retry_ignoring_user_compile_error_keeps_skip_flag() {
    let raw_model = r#"{
        "version": 2,
        "build_system": "gradle",
        "modules": [
            {
                "id": ":proto",
                "path": "proto",
                "source_roots": [{"path": "proto/src/main/java", "kind": "source", "language": "java"}],
                "compilations": [{"name": "main", "source_roots": ["proto/src/main/java"], "scopes": ["compile"]}]
            },
            {
                "id": ":app",
                "path": "app",
                "source_roots": [{"path": "app/src/main/java", "kind": "source", "language": "java"}],
                "compilations": [{"name": "main", "source_roots": ["app/src/main/java"], "scopes": ["compile"]}]
            }
        ]
    }"#;
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let wrapper = root.join("gradlew");
    vlie_test_support::write_executable(
        &wrapper,
        format!(
            "#!/bin/sh\n\
             echo \"$*\" >> \"$(dirname \"$0\")/calls.log\"\n\
             case \"$*\" in\n\
               *vlieGenerate*)\n\
                 case \"$*\" in\n\
                   *vlieSkipNativeCodegen*)\n\
                     cat >&2 <<'EOF'\n\
                     vlie-generator-skipped: :proto:generateProto main\n\
                     FAILURE: Build failed with an exception.\n\
                     \n\
                     * What went wrong:\n\
                     Execution failed for task ':app:compileJava'.\n\
                     > Compilation failed; see the compiler output below.\n\
                       /p/app/src/main/java/App.java:3: error: incompatible types\n\
                     EOF\n\
                     exit 1\n\
                     ;;\n\
                   *)\n\
                     echo 'vlie-generator-owner: :proto:generateProto :proto main' >&2\n\
                     echo 'vlie-native-codegen: :proto:generateProto grpc' >&2\n\
                     exit 1\n\
                     ;;\n\
                 esac\n\
                 ;;\n\
               *vlieProjectModel*)\n\
                 {}\n\
                 exit 0\n\
                 ;;\n\
             esac\n",
            writes(raw_model)
        ),
    )
    .unwrap();

    let synced = sync_gradle_on(&root, &SyncOptions::new(root.clone()), &no_jvms()).unwrap();
    assert!(!synced.is_complete());
    let incomplete = synced.incomplete_compilations();
    assert!(incomplete.contains(&(":proto".into(), "main".into())));
    assert!(
        !incomplete.contains(&(":app".into(), "main".into())),
        "user Java compile error during native-codegen retry must not mark :app incomplete: {incomplete:?}"
    );
    let calls = std::fs::read_to_string(root.join("calls.log")).unwrap();
    let model_call = calls
        .lines()
        .find(|l| l.contains("vlieProjectModel"))
        .expect("vlieProjectModel call");
    assert!(
        model_call.contains("-PvlieSkipNativeCodegen=true"),
        "skip flag must remain in model_args after compile-only retry failure: {model_call}"
    );
}
