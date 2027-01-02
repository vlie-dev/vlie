// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Generator failure attribution and interrupted-run recovery.

use super::*;
use vlie_core::{ProcessOutput, ProcessRequest};
use vlie_sync_gradle::jvm::Jvms;
use vlie_test_mocks::MockProcessRunner;

fn runs_task(request: &ProcessRequest, task: &str) -> bool {
    request.args.iter().any(|arg| arg == task)
}

fn output(success: bool, stdout: &str, stderr: &str) -> ProcessOutput {
    ProcessOutput {
        success,
        code: Some(i32::from(!success)),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.as_bytes().to_vec(),
    }
}

/// Script generator and model responses while the real Gradle extractor owns
/// generation attribution, retries, raw model recovery and publication.
fn scripted_model(
    model: &str,
    response: impl Fn(&ProcessRequest) -> Option<ProcessOutput> + Send + Sync + 'static,
) -> MockProcessRunner {
    let runner = MockProcessRunner::new();
    let model = model.to_owned();
    runner.script_with("gradle", move |request| {
        if let Some(output) = response(request) {
            return Ok(output);
        }
        if runs_task(request, "vlieProjectModel") {
            let path = request
                .current_dir
                .as_ref()
                .unwrap()
                .join(".vlie/sync-output.json");
            std::fs::create_dir_all(path.parent().unwrap())?;
            std::fs::write(path, &model)?;
        }
        Ok(output(true, "", ""))
    });
    runner
}

fn sync_scripted(
    root: &Path,
    options: &SyncOptions,
    runner: &MockProcessRunner,
) -> Result<ProjectConfig, SyncError> {
    let options = options
        .clone()
        .with_environment(std::iter::empty::<(&str, &str)>().collect())
        .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted);
    let jvms = Jvms {
        default: String::new(),
        installed: Vec::new(),
    };
    vlie_test_mocks::sync_backend::publish_extraction(root, &options, || {
        vlie_sync_gradle::extract_with_runners(
            root,
            &options,
            &jvms,
            Path::new("gradle"),
            ExtractionScope::Root,
            runner,
            runner,
        )
    })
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
    std::fs::write(root.join("gradlew"), "").unwrap();
    let runner = scripted_model(raw_model, |request| {
        runs_task(request, "vlieGenerate").then(|| output(false,
            "> Task :scoped:generateTestFixtures FAILED\n",
            "vlie-generator-owner: :scoped:generateTestFixtures :scoped test\n\
             vlie-generator-warning: source generator of the main source set in :app cannot be resolved: boom\n",
        ))
    });
    let options = SyncOptions::new(root.clone());
    let synced = sync_scripted(&root, &options, &runner).unwrap();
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
    if let Some(inputs) = vlie_sync_core::template::inputs(
        &root,
        vlie_project_model::wrapper::BuildSystem::Gradle,
        &cache_options,
    ) {
        vlie_sync_core::template::store(&root, &cache_options, &inputs, &synced);
        let lock = vlie_sync_core::run::await_sync_lock(&root, &cache_options).unwrap();
        assert!(
            vlie_sync_core::template::reuse(
                &lock,
                &root,
                &cache_options,
                vlie_project_model::wrapper::BuildSystem::Gradle,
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
    let runner = scripted_model(raw_model, |request| {
        if runs_task(request, "vlieGenerate") {
            let skipped = request
                .args
                .iter()
                .any(|arg| arg == "-PvlieSkipNativeCodegen=true");
            Some(if skipped {
                output(
                    true,
                    "",
                    "vlie-generator-skipped: :proto:generateProto main\n",
                )
            } else {
                output(
                    false,
                    "",
                    "vlie-generator-owner: :proto:generateProto :proto main\n\
                    vlie-native-codegen: :proto:generateProto grpc\n",
                )
            })
        } else if runs_task(request, "vlieProjectModel")
            && !request
                .args
                .iter()
                .any(|arg| arg == "-PvlieSubstituteDeadJcenterPlugins=true")
        {
            Some(output(
                false,
                "",
                "Could not resolve all files for configuration ':classpath'.\n\
                Could not find org.jfrog.buildinfo:build-info-extractor:2.24.2.\n",
            ))
        } else {
            None
        }
    });
    let synced = sync_scripted(&root, &SyncOptions::new(root.clone()), &runner).unwrap();
    let calls = runner.recorded_requests();
    assert!(calls.iter().any(|request| {
        runs_task(request, "vlieProjectModel")
            && request
                .args
                .iter()
                .any(|arg| arg == "-PvlieSubstituteDeadJcenterPlugins=true")
            && request
                .args
                .iter()
                .any(|arg| arg == "-PvlieSkipNativeCodegen=true")
    }));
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
        let runner = scripted_model(raw_model, |request| {
            runs_task(request, "vlieGenerate").then(|| output(false, "", "Could not determine the dependencies of task ':vlieGenerate'.\n> configuration broke\n"))
        });
        let synced = sync_scripted(&root, &SyncOptions::new(root.clone()), &runner).unwrap();
        assert!(!synced.is_complete());
        assert!(synced.modules[0].compilations[0].generated_sources_incomplete);
        assert!(synced.modules[0].compilations[1].generated_sources_incomplete);
        assert!(!root.join(".vlie/sync-output.json").exists());
        assert!(!root.join(".vlie/sync-generation.json").exists());
    }

    // Case 2: interrupted sync left raw `sync-output.json` + `sync-generation.json`.
    {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let runner = MockProcessRunner::new();
        let vlie_dir = root.join(".vlie");
        std::fs::create_dir_all(&vlie_dir).unwrap();
        std::fs::write(vlie_dir.join("sync-output.json"), raw_model).unwrap();
        std::fs::write(
            vlie_dir.join("sync-generation.json"),
            r#"{"all_failed":false,"failed_modules":[],"failed_compilations":[[":app","test"]],"reasons":["source generator task :app:generateTestSources failed"]}"#,
        )
        .unwrap();

        let synced = sync_scripted(&root, &SyncOptions::new(root.clone()), &runner).unwrap();
        assert!(runner.recorded_requests().is_empty());
        assert!(!synced.is_complete());
        assert!(!synced.modules[0].compilations[0].generated_sources_incomplete);
        assert!(synced.modules[0].compilations[1].generated_sources_incomplete);
        assert!(!vlie_dir.join("sync-output.json").exists());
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
    let run_case = |label: &str, raw_model: &str, generation_stderr: &str| {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let generation_stderr = generation_stderr.to_owned();
        let runner = scripted_model(raw_model, move |request| {
            runs_task(request, "vlieGenerate").then(|| output(false, "", &generation_stderr))
        });
        sync_scripted(&root, &SyncOptions::new(root.clone()), &runner)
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
        "FAILURE: Build failed with an exception.\n\
         \n\
         * What went wrong:\n\
         Execution failed for task ':app:compileJava'.\n\
         > Compilation failed; see the compiler output below.\n\
           /p/app/src/main/java/example/App.java:6: error: incompatible types: String cannot be converted to int\n\
               int broken = \"wrong\";\n\
                            ^\n\
           1 error\n",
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
        "e: file:///p/app/src/main/kotlin/App.kt:3:14 Initializer type mismatch: expected 'Int', actual 'String'.\n\
         \n\
         FAILURE: Build failed with an exception.\n\
         \n\
         * What went wrong:\n\
         Execution failed for task ':app:compileKotlin'.\n\
         > A failure occurred while executing org.jetbrains.kotlin.compilerRunner.GradleCompilerRunnerWithWorkers$GradleKotlinCompilerWorkAction\n\
            > Compilation error. See log for more details\n",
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
        "FAILURE: Build failed with an exception.\n\
         \n\
         * What went wrong:\n\
         Execution failed for task ':compileJava'.\n\
         > Compilation failed; see the compiler output below.\n\
           /p/src/main/java/example/App.java:10: error: incompatible types: String cannot be converted to int\n\
               int broken = \"wrong\";\n\
                            ^\n\
           1 error\n",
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
        "vlie-generator-owner: :gen:generateSources :gen main\n\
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
         ==============================================================================\n",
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
    let runner = scripted_model(raw_model, |request| {
        runs_task(request, "vlieGenerate").then(|| {
            let skipped = request
                .args
                .iter()
                .any(|arg| arg == "-PvlieSkipNativeCodegen=true");
            if skipped {
                output(
                    false,
                    "",
                    "vlie-generator-skipped: :proto:generateProto main\n\
                    FAILURE: Build failed with an exception.\n\
                    \n\
                    * What went wrong:\n\
                    Execution failed for task ':app:compileJava'.\n\
                    > Compilation failed; see the compiler output below.\n\
                      /p/app/src/main/java/App.java:3: error: incompatible types\n",
                )
            } else {
                output(
                    false,
                    "",
                    "vlie-generator-owner: :proto:generateProto :proto main\n\
                    vlie-native-codegen: :proto:generateProto grpc\n",
                )
            }
        })
    });
    let synced = sync_scripted(&root, &SyncOptions::new(root.clone()), &runner).unwrap();
    assert!(!synced.is_complete());
    let incomplete = synced.incomplete_compilations();
    assert!(incomplete.contains(&(":proto".into(), "main".into())));
    assert!(
        !incomplete.contains(&(":app".into(), "main".into())),
        "user Java compile error during native-codegen retry must not mark :app incomplete: {incomplete:?}"
    );
    let calls = runner.recorded_requests();
    let model_call = calls
        .iter()
        .find(|request| runs_task(request, "vlieProjectModel"))
        .expect("vlieProjectModel call");
    assert!(
        model_call
            .args
            .iter()
            .any(|arg| arg == "-PvlieSkipNativeCodegen=true"),
        "skip flag must remain in model_args after compile-only retry failure: {model_call:?}"
    );
}
