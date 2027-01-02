// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for Gradle `vlieGenerate` task classification and outcome
//! application.

use super::*;

#[test]
fn generation_sidecar_replaces_complete_records_and_removes_empty_outcomes() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join(".vlie/sync-output.json");
    let mut outcome = GenerationOutcome::default();
    outcome.record_compilation(":app".into(), "main".into());
    outcome.record_reason("generator failed".into());
    save_outcome(&output, &outcome).unwrap();
    assert_eq!(load_outcome(&output).unwrap(), outcome);
    let old_record = dir.path().join("old-generation.json");
    std::fs::hard_link(state_path_for(&output), &old_record).unwrap();

    let replacement = GenerationOutcome {
        all_failed: true,
        ..Default::default()
    };
    save_outcome(&output, &replacement).unwrap();
    assert_eq!(load_outcome(&output).unwrap(), replacement);
    let old: GenerationOutcome =
        serde_json::from_slice(&std::fs::read(old_record).unwrap()).unwrap();
    assert_eq!(old, outcome);
    assert_eq!(
        std::fs::read_dir(output.parent().unwrap()).unwrap().count(),
        1
    );

    save_outcome(&output, &GenerationOutcome::default()).unwrap();
    assert!(!state_path_for(&output).exists());
    assert!(load_outcome(&output).unwrap().is_empty());
}

#[test]
fn apply_generation_outcome_preserves_one_line_per_module_root_report() {
    let mut model: ProjectConfig = serde_json::from_str(
        r#"{
            "version": 2,
            "failed_builds": [{
                "path": ".",
                "error": "module :processor: 1 unresolved or skipped dependency: org.missing:p:1 (annotationProcessor)",
                "unresolved_only": true
            }],
            "modules": [
                {
                    "id": ":processor",
                    "path": "processor",
                    "source_roots": [{"path": "processor/src/main/java", "kind": "source", "language": "java"}],
                    "compilations": [{"name": "main", "source_roots": ["processor/src/main/java"], "scopes": ["compile"]}]
                },
                {
                    "id": ":gen",
                    "path": "gen",
                    "source_roots": [
                        {"path": "gen/src/main/java", "kind": "source", "language": "java"},
                        {"path": "gen/src/test/java", "kind": "test", "language": "java"}
                    ],
                    "compilations": [
                        {"name": "main", "source_roots": ["gen/src/main/java"], "scopes": ["compile"]},
                        {"name": "test", "source_roots": ["gen/src/test/java"], "scopes": ["test"]}
                    ]
                }
            ]
        }"#,
    )
    .unwrap();

    let mut outcome = GenerationOutcome::default();
    outcome.record_compilation(":processor".into(), "main".into());
    outcome.record_reason("source generator task :processor:compileJava failed".into());
    apply_generation_outcome(&mut model, &outcome);

    // Already-reported module must not add duplicate lines to the root entry.
    assert_eq!(model.failed_builds.len(), 1);
    assert_eq!(model.failed_builds[0].error.lines().count(), 1);
    assert!(model.modules[0].compilations[0].generated_sources_incomplete);

    // A module not already listed gets one concise module-prefixed line.
    let mut extra = GenerationOutcome::default();
    extra.record_compilation(":gen".into(), "test".into());
    apply_generation_outcome(&mut model, &extra);

    let lines: Vec<&str> = model.failed_builds[0].error.lines().collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[1], "module :gen: source generation failed (test)");
    assert!(!model.modules[1].compilations[0].generated_sources_incomplete);
    assert!(model.modules[1].compilations[1].generated_sources_incomplete);
}

#[test]
fn is_compile_task_distinguishes_java_and_kotlin_from_generators_and_other_compilers() {
    for task in [
        ":compileJava",
        ":app:compileJava",
        ":app:compileTestJava",
        ":app:compileDebugJavaWithJavac",
        ":compileKotlin",
        ":app:compileTestKotlin",
        ":app:compileKotlinJvm",
        ":app:compileCommonMainKotlinMetadata",
    ] {
        assert!(
            is_compile_task(task),
            "expected Java/Kotlin compile task: {task}"
        );
    }
    for task in [
        ":vlieGenerate",
        ":app:vlieGenerate",
        ":app:kspKotlin",
        ":app:kaptKotlin",
        ":app:kaptGenerateStubsKotlin",
        ":app:generateSources",
        ":app:generateProto",
        ":app:generateTestFixtures",
        ":app:compilerPlugin",
        ":app:compileGroovy",
        ":app:compileScala",
    ] {
        assert!(
            !is_compile_task(task),
            "expected non-ignored generator or non-analyzed compiler task: {task}"
        );
    }
}

fn fake_output(stdout: &str, stderr: &str) -> vlie_core::ProcessOutput {
    vlie_core::ProcessOutput {
        success: false,
        code: Some(1),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.as_bytes().to_vec(),
    }
}

#[test]
fn collect_failed_generator_tasks_classifies_compile_vs_processor_failures() {
    let mut owners: FxHashMap<String, Vec<(String, String)>> = FxHashMap::default();
    owners.insert(
        ":ap:compileJava".into(),
        vec![(":ap".into(), "main".into())],
    );
    owners.insert(
        ":user:compileJava".into(),
        vec![(":user".into(), "main".into())],
    );
    owners.insert(
        ":groovy:compileGroovy".into(),
        vec![(":groovy".into(), "main".into())],
    );
    owners.insert(
        ":scala:compileScala".into(),
        vec![(":scala".into(), "main".into())],
    );
    let no_deps: FxHashMap<String, Vec<String>> = FxHashMap::default();

    // 1. User Java compile error is ignored even when registered as processor owner.
    let mut outcome = GenerationOutcome::default();
    let out = fake_output(
        "> Task :user:compileJava FAILED\n",
        "* What went wrong:\n\
         Execution failed for task ':user:compileJava'.\n\
         > Compilation failed; see the compiler output below.\n\
           /p/user/src/main/java/App.java:2: error: incompatible types\n\
         ==============================================================================\n",
    );
    let summary = collect_failed_generator_tasks(&out, &owners, &no_deps, &mut outcome);
    assert_eq!(summary.generator_failures, 0);
    assert_eq!(summary.ignored_compile_failures, 1);
    assert!(outcome.is_empty());

    // 2. Annotation processor uncaught exception marks :ap main incomplete.
    let mut outcome = GenerationOutcome::default();
    let out = fake_output(
        "",
        "* What went wrong:\n\
         Execution failed for task ':ap:compileJava'.\n\
         > Compilation failed; see the compiler output below.\n\
           An annotation processor threw an uncaught exception.\n\
           java.lang.RuntimeException: processor boom\n",
    );
    let summary = collect_failed_generator_tasks(&out, &owners, &no_deps, &mut outcome);
    assert_eq!(summary.generator_failures, 1);
    assert_eq!(summary.ignored_compile_failures, 0);
    assert_eq!(
        outcome.failed_compilations,
        vec![(":ap".into(), "main".into())]
    );

    // 3. Annotation processor located Messager error (raw diagnostics) marks :ap main incomplete.
    let mut outcome = GenerationOutcome::default();
    let out = fake_output(
        "",
        "* What went wrong:\n\
         Execution failed for task ':ap:compileJava'.\n\
         > Compilation failed; see the compiler output below.\n\
           Bad.java:1:8: compiler.err.proc.messager: [Dagger/MissingBinding] missing Foo\n",
    );
    let summary = collect_failed_generator_tasks(&out, &owners, &no_deps, &mut outcome);
    assert_eq!(summary.generator_failures, 1);
    assert_eq!(summary.ignored_compile_failures, 0);
    assert_eq!(
        outcome.failed_compilations,
        vec![(":ap".into(), "main".into())]
    );

    // 4. Annotation processor unlocated Messager error marks :ap main incomplete.
    let mut outcome = GenerationOutcome::default();
    let out = fake_output(
        "",
        "* What went wrong:\n\
         Execution failed for task ':ap:compileJava'.\n\
         > Compilation failed; see the compiler output below.\n\
           error: missing required processor configuration\n",
    );
    let summary = collect_failed_generator_tasks(&out, &owners, &no_deps, &mut outcome);
    assert_eq!(summary.generator_failures, 1);
    assert_eq!(summary.ignored_compile_failures, 0);
    assert_eq!(
        outcome.failed_compilations,
        vec![(":ap".into(), "main".into())]
    );

    // 5. -Werror failure with a working processor is ignored (both raw and non-raw javac output).
    for err_block in [
        "Warn.java:2:21: compiler.warn.raw.class.use: java.util.List, java.util.List<E>\n\
         - compiler.err.warnings.and.werror\n",
        "Warn.java:2: warning: [rawtypes] found raw type: List\n\
         error: warnings found and -Werror specified\n",
    ] {
        let mut outcome = GenerationOutcome::default();
        let out = fake_output(
            "",
            &format!(
                "* What went wrong:\n\
                 Execution failed for task ':user:compileJava'.\n\
                 > Compilation failed; see the compiler output below.\n\
                   {err_block}"
            ),
        );
        let summary = collect_failed_generator_tasks(&out, &owners, &no_deps, &mut outcome);
        assert_eq!(summary.generator_failures, 0, "{err_block}");
        assert_eq!(summary.ignored_compile_failures, 1, "{err_block}");
        assert!(outcome.is_empty(), "{err_block}");
    }

    // 6. Non-compilation failure on compileJava (e.g. unresolved classpath) is attributed.
    let mut outcome = GenerationOutcome::default();
    let out = fake_output(
        "",
        "* What went wrong:\n\
         Execution failed for task ':ap:compileJava'.\n\
         > Could not resolve all files for configuration ':ap:annotationProcessor'.\n",
    );
    let summary = collect_failed_generator_tasks(&out, &owners, &no_deps, &mut outcome);
    assert_eq!(summary.generator_failures, 1);
    assert_eq!(summary.ignored_compile_failures, 0);
    assert_eq!(
        outcome.failed_compilations,
        vec![(":ap".into(), "main".into())]
    );

    // 7. Older Gradle format without embedded compiler lines falls back to pre-FAILURE stderr
    // when only one Java compile task failed.
    let mut outcome = GenerationOutcome::default();
    let out = fake_output(
        "",
        "An annotation processor threw an uncaught exception.\n\
         * What went wrong:\n\
         Execution failed for task ':ap:compileJava'.\n\
         > Compilation failed; see the compiler error output for details.\n",
    );
    let summary = collect_failed_generator_tasks(&out, &owners, &no_deps, &mut outcome);
    assert_eq!(summary.generator_failures, 1);
    assert_eq!(summary.ignored_compile_failures, 0);
    assert_eq!(
        outcome.failed_compilations,
        vec![(":ap".into(), "main".into())]
    );

    // 8. Kotlin user compile error beside an annotation processor crash in another module:
    // only :ap is attributed; :kt is ignored.
    let mut outcome = GenerationOutcome::default();
    let out = fake_output(
        "> Task :ap:compileJava FAILED\n> Task :kt:compileKotlin FAILED\n",
        "1: Task failed with an exception.\n\
         -----------\n\
         * What went wrong:\n\
         Execution failed for task ':ap:compileJava'.\n\
         > Compilation failed; see the compiler output below.\n\
           An annotation processor threw an uncaught exception.\n\
           java.lang.RuntimeException: processor boom\n\
         ==============================================================================\n\
         2: Task failed with an exception.\n\
         -----------\n\
         * What went wrong:\n\
         Execution failed for task ':kt:compileKotlin'.\n\
         > A failure occurred while executing org.jetbrains.kotlin.compilerRunner.GradleCompilerRunnerWithWorkers$GradleKotlinCompilerWorkAction\n\
            > Compilation error. See log for more details\n\
         ==============================================================================\n",
    );
    let summary = collect_failed_generator_tasks(&out, &owners, &no_deps, &mut outcome);
    assert_eq!(summary.generator_failures, 1);
    assert_eq!(summary.ignored_compile_failures, 1);
    assert_eq!(
        outcome.failed_compilations,
        vec![(":ap".into(), "main".into())]
    );
    assert!(outcome.failed_modules.is_empty());

    // 9. Groovy and Scala compile failures are NOT ignored because Vlie reads their bytecode.
    for (task, module) in [
        (":groovy:compileGroovy", ":groovy"),
        (":scala:compileScala", ":scala"),
    ] {
        let mut outcome = GenerationOutcome::default();
        let out = fake_output(
            "",
            &format!(
                "* What went wrong:\n\
                 Execution failed for task '{task}'.\n\
                 > Compilation failed; see the compiler error output for details.\n"
            ),
        );
        let summary = collect_failed_generator_tasks(&out, &owners, &no_deps, &mut outcome);
        assert_eq!(summary.generator_failures, 1, "{task}");
        assert_eq!(summary.ignored_compile_failures, 0, "{task}");
        assert_eq!(
            outcome.failed_compilations,
            vec![(module.into(), "main".into())]
        );
    }
}

#[test]
fn ignored_compile_failure_attributes_blocked_downstream_generators() {
    let mut owners: FxHashMap<String, Vec<(String, String)>> = FxHashMap::default();
    owners.insert(
        ":app:compileJava".into(),
        vec![(":app".into(), "main".into())],
    );
    owners.insert(
        ":mix:compileJava".into(),
        vec![(":mix".into(), "main".into())],
    );

    // (a) :proc:compileJava user error blocks :app:compileJava (annotationProcessor project(':proc')).
    let mut deps: FxHashMap<String, Vec<String>> = FxHashMap::default();
    collect_generator_deps(
        "vlie-generator-dep: :app:compileJava :proc:compileJava\n",
        &mut deps,
    );
    let mut outcome = GenerationOutcome::default();
    let out = fake_output(
        "",
        "* What went wrong:\n\
         Execution failed for task ':proc:compileJava'.\n\
         > Compilation failed; see the compiler output below.\n\
           /p/proc/src/main/java/Proc.java:2: error: incompatible types\n",
    );
    let summary = collect_failed_generator_tasks(&out, &owners, &deps, &mut outcome);
    assert_eq!(summary.ignored_compile_failures, 1);
    assert_eq!(summary.generator_failures, 1);
    assert_eq!(
        outcome.failed_compilations,
        vec![(":app".into(), "main".into())]
    );
    assert!(outcome.failed_modules.is_empty());

    // (b) :mix:compileKotlin user error blocks :mix:compileJava (which has an annotation processor).
    let mut deps: FxHashMap<String, Vec<String>> = FxHashMap::default();
    collect_generator_deps(
        "vlie-generator-dep: :mix:compileJava :mix:compileKotlin\n",
        &mut deps,
    );
    let mut outcome = GenerationOutcome::default();
    let out = fake_output(
        "",
        "* What went wrong:\n\
         Execution failed for task ':mix:compileKotlin'.\n\
         > A failure occurred while executing org.jetbrains.kotlin.compilerRunner.GradleCompilerRunnerWithWorkers$GradleKotlinCompilerWorkAction\n\
            > Compilation error. See log for more details\n",
    );
    let summary = collect_failed_generator_tasks(&out, &owners, &deps, &mut outcome);
    assert_eq!(summary.ignored_compile_failures, 1);
    assert_eq!(summary.generator_failures, 1);
    assert_eq!(
        outcome.failed_compilations,
        vec![(":mix".into(), "main".into())]
    );
}

#[test]
fn compile_java_proto_is_not_ignored_and_non_task_failure_fails_only_user_compile_check() {
    let owners = FxHashMap::default();
    let no_deps = FxHashMap::default();
    let mut outcome = GenerationOutcome::default();
    let proto_out = fake_output(
        "> Task :app:compileJavaProto FAILED\n",
        "* What went wrong:\n\
         Execution failed for task ':app:compileJavaProto'.\n\
         > Compilation failed; see the compiler error output for details.\n",
    );
    let summary = collect_failed_generator_tasks(&proto_out, &owners, &no_deps, &mut outcome);
    assert_eq!(summary.ignored_compile_failures, 0);
    assert_eq!(summary.generator_failures, 1);
    assert!(!super::is_only_user_compile_failure(&proto_out));

    // User compile failure alongside a non-task Gradle failure must NOT return true.
    let mixed = fake_output(
        "> Task :app:compileJava FAILED\n",
        "1: Task failed with an exception.\n\
         * What went wrong:\n\
         Execution failed for task ':app:compileJava'.\n\
         > Compilation failed; see the compiler error output for details.\n\
         ==============================================================================\n\
         2: Build failed with an exception.\n\
         * What went wrong:\n\
         Gradle build finished with deprecation errors.\n",
    );
    assert!(!super::is_only_user_compile_failure(&mixed));
}

#[test]
fn generation_outcome_deduplicates_compilations_and_nonempty_reasons() {
    let mut outcome = GenerationOutcome::default();
    assert!(outcome.is_empty());
    outcome.record_reason(String::new());
    assert!(outcome.is_empty());
    for (module, source_set) in [
        (":a", "main"),
        (":b", "test"),
        (":a", "main"),
        (":a", "test"),
    ] {
        outcome.record_compilation(module.into(), source_set.into());
    }
    for reason in ["first", "second", "first", ""] {
        outcome.record_reason(reason.into());
    }
    assert!(!outcome.is_empty());
    assert_eq!(
        outcome.failed_compilations,
        vec![
            (":a".into(), "main".into()),
            (":b".into(), "test".into()),
            (":a".into(), "test".into())
        ]
    );
    assert_eq!(outcome.reasons, ["first", "second"]);
}

#[test]
fn generator_dependency_records_merge_in_order_and_ignore_incomplete_lines() {
    let mut deps = FxHashMap::default();
    collect_generator_deps(
        "vlie-generator-dep: :a:generate :a:compileJava\n\
         vlie-generator-dep: :a:generate :a:compileJava\n\
         vlie-generator-dep: :b:generate :a:compileJava\n\
         vlie-generator-dep: :a:generate\n\
         vlie-generator-dep: :x:generate :a:compileJava trailing\n\
         vlie-generator-dep: relative :a:compileJava\n\
         unrelated vlie-generator-dep: :x:generate :a:compileJava\n",
        &mut deps,
    );
    collect_generator_deps(
        "vlie-generator-dep: :a:generate :a:compileJava\n\
         vlie-generator-dep: :c:generate :a:compileJava\n\
         vlie-generator-dep: :a:generate :b:compileKotlin\n",
        &mut deps,
    );
    assert_eq!(deps.len(), 2);
    assert_eq!(
        deps[":a:compileJava"],
        [":a:generate", ":b:generate", ":c:generate"]
    );
    assert_eq!(deps[":b:compileKotlin"], [":a:generate"]);
}

#[test]
fn generation_outcome_marks_unknown_source_set_conservatively() {
    use super::test_support::{empty_project_config, module};
    use vlie_sync_core::CompilationConfig;

    let compilation = |name: &str| CompilationConfig {
        name: name.to_owned(),
        ..Default::default()
    };
    let mut config = empty_project_config();
    let mut app = module(":app", "app");
    app.compilations = vec![compilation("main"), compilation("test")];
    let mut other = module(":other", "other");
    other.compilations = vec![compilation("main")];
    config.modules = vec![app, other];
    let mut outcome = GenerationOutcome::default();
    outcome.record_compilation(":app".into(), "unmappedVariant".into());
    apply_generation_outcome(&mut config, &outcome);
    assert!(
        config.modules[0]
            .compilations
            .iter()
            .all(|c| c.generated_sources_incomplete)
    );
    assert!(!config.modules[1].compilations[0].generated_sources_incomplete);
    assert_eq!(
        config.failed_builds[0].error,
        "source generation was incomplete"
    );
    let all = GenerationOutcome {
        all_failed: true,
        reasons: vec!["global failure".into()],
        ..Default::default()
    };
    apply_generation_outcome(&mut config, &all);
    apply_generation_outcome(&mut config, &all);
    assert!(
        config
            .modules
            .iter()
            .flat_map(|m| &m.compilations)
            .all(|c| c.generated_sources_incomplete)
    );
    assert_eq!(
        config.failed_builds[0].error,
        "source generation was incomplete\nglobal failure"
    );
}

#[test]
fn generation_non_task_failures_survive_user_compile_errors() {
    use vlie_test_mocks::MockProcessRunner;

    let root = Path::new("workspace");
    let gradle = Path::new("gradle");
    let options = SyncOptions::new(root.to_path_buf());
    let runner = MockProcessRunner::new();
    const USER_COMPILE: &str = "* What went wrong:\nExecution failed for task ':app:compileJava'.\n> Compilation failed; see compiler output for details.\n";
    for (report, incomplete) in [
        (USER_COMPILE.to_owned(), false),
        (
            format!(
                "{USER_COMPILE}=======\n* What went wrong:\nGradle build finished with deprecation errors.\n"
            ),
            true,
        ),
    ] {
        runner.script_ok(
            gradle,
            fake_output("> Task :app:compileJava FAILED\n", &report),
        );
        let mut args = vec!["vlieProjectModel".into()];
        let mut state = GenerationState::default();
        run_generation(gradle, &mut args, root, "", &options, &mut state, &runner).unwrap();
        assert_eq!(state.outcome.all_failed, incomplete, "{report}");
        assert_eq!(state.outcome.is_empty(), !incomplete, "{report}");
    }
}

#[test]
fn generation_repeated_planning_failure_remains_attributed_to_its_task() {
    use vlie_test_mocks::MockProcessRunner;

    let root = Path::new("workspace");
    let gradle = Path::new("gradle");
    let options = SyncOptions::new(root.to_path_buf());
    let runner = MockProcessRunner::new();
    runner.script_ok(gradle, fake_output("", "vlie-generator-owner: :app:generateSources :app main\n* What went wrong:\nCould not determine the dependencies of task ':app:generateSources'.\n> unavailable\n"));
    let mut args = vec!["vlieProjectModel".into()];
    let mut state = GenerationState::default();
    run_generation(gradle, &mut args, root, "", &options, &mut state, &runner).unwrap();
    assert!(!state.outcome.all_failed);
    assert_eq!(
        state.outcome.failed_compilations,
        vec![(String::from(":app"), String::from("main"))]
    );
    assert_eq!(runner.recorded_requests().len(), 2);
}

#[test]
fn generation_native_retry_preserves_global_failures_beside_user_errors() {
    use vlie_test_mocks::MockProcessRunner;

    let root = Path::new("workspace");
    let gradle = Path::new("gradle");
    let options = SyncOptions::new(root.to_path_buf());
    let runner = MockProcessRunner::new();
    runner.script_with(gradle, |request| {
        let retry = request.args.iter().any(|arg| arg == "-PvlieSkipNativeCodegen=true");
        if retry {
            Ok(fake_output("> Task :app:compileKotlin FAILED\n", "* What went wrong:\nExecution failed for task ':app:compileKotlin'.\n> Compilation error.\n=======\n* What went wrong:\nGradle build finished with deprecation errors.\n"))
        } else {
            Ok(fake_output("", "vlie-native-codegen: :generateProto grpc\n"))
        }
    });
    let mut args = vec!["vlieProjectModel".into()];
    let mut state = GenerationState::default();
    run_generation(gradle, &mut args, root, "", &options, &mut state, &runner).unwrap();
    assert!(state.outcome.all_failed);
    assert!(
        state
            .outcome
            .failed_compilations
            .contains(&(String::from(":"), String::from("main")))
    );
    assert_eq!(runner.recorded_requests().len(), 2);
}

#[test]
fn generation_exclusion_limit_retains_last_failure_and_bounds_retries() {
    use vlie_test_mocks::MockProcessRunner;

    let root = Path::new("workspace");
    let gradle = Path::new("gradle");
    let options = SyncOptions::new(root.to_path_buf());
    // Sixteen producer exclusions are allowed. The next failed plan still
    // carries evidence of the task that could not be planned.
    for (failure_count, root_failure, native_retry) in [
        (16, false, false),
        (17, false, false),
        (17, true, false),
        (17, false, true),
    ] {
        let runner = MockProcessRunner::new();
        runner.script_with(gradle, move |request| {
            let excluded = request
                .args
                .iter()
                .filter(|arg| *arg == "--exclude-task")
                .count();
            if request
                .args
                .iter()
                .any(|arg| arg == "-PvlieSkipNativeCodegen=true")
            {
                // The fallback still has the exclusions from the first
                // plan and must not spend that budget a second time.
                if excluded > 16 {
                    return Ok(vlie_core::ProcessOutput {
                        success: true,
                        code: Some(0),
                        stdout: Vec::new(),
                        stderr: Vec::new(),
                    });
                }
                return Ok(fake_output(
                    "",
                    "vlie-generator-owner: :app:generateNativeFallback :app nativeFallback\n\
                    * What went wrong:\n\
                    Could not determine the dependencies of task ':app:generateNativeFallback'.\n\
                    > failed dependency\n",
                ));
            }
            if excluded == failure_count {
                return Ok(vlie_core::ProcessOutput {
                    success: true,
                    code: Some(0),
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                });
            }
            let owner = format!("sourceSet{excluded}");
            let task = if root_failure && excluded == 16 {
                ":vlieGenerate".to_owned()
            } else {
                format!(":app:generate{excluded}")
            };
            let native = if native_retry && excluded == 16 {
                "vlie-native-codegen: :proto:generateProto grpc\n"
            } else {
                ""
            };
            Ok(fake_output(
                "",
                &format!(
                    "{native}vlie-generator-owner: {task} :app {owner}\n\
                 * What went wrong:\n\
                 Could not determine the dependencies of task '{task}'.\n\
                 > failed dependency\n"
                ),
            ))
        });
        let mut args = vec!["vlieProjectModel".into()];
        let mut state = GenerationState::default();
        let result = run_generation(gradle, &mut args, root, "", &options, &mut state, &runner)
            .unwrap()
            .unwrap();
        let requests = runner.recorded_requests();
        assert_eq!(requests.len(), 17 + usize::from(native_retry));
        assert_eq!(
            requests
                .last()
                .unwrap()
                .args
                .iter()
                .filter(|arg| *arg == "--exclude-task")
                .count(),
            16
        );
        assert_eq!(state.outcome.all_failed, root_failure);
        assert_eq!(result.success, failure_count == 16);
        let attributed = if root_failure { 16 } else { failure_count };
        let mut expected: Vec<_> = (0..attributed)
            .map(|index| (":app".to_owned(), format!("sourceSet{index}")))
            .collect();
        if native_retry {
            expected.push((":app".to_owned(), "nativeFallback".to_owned()));
            expected.push((":proto".to_owned(), "main".to_owned()));
        }
        assert_eq!(state.outcome.failed_compilations, expected);
        if failure_count == 17 {
            let final_task = if root_failure {
                ":vlieGenerate"
            } else {
                ":app:generate16"
            };
            assert!(
                state
                    .outcome
                    .reasons
                    .iter()
                    .any(|reason| reason.contains(final_task))
            );
        }
    }
}

#[test]
fn generation_warnings_ignore_malformed_owner_records_without_losing_attribution() {
    use vlie_test_mocks::MockProcessRunner;

    let root = Path::new("workspace");
    let gradle = Path::new("gradle");
    let runner = MockProcessRunner::new();
    let stderr = "vlie-generator-owner: :valid:generate :valid main\n\
                  vlie-generator-owner: :broken:generate\n\
                  vlie-generator-owner: :broken:generate :elsewhere\n\
                  vlie-generator-owner: :broken:generate :elsewhere wrong extra\n\
                  vlie-generator-owner: :broken:generate relative wrong\n\
                  vlie-generator-warning: source generator :valid:generate cannot be created: missing\n\
                  vlie-generator-warning: source generator :broken:generate cannot be created: missing\n\
                  vlie-generator-warning: source generator of the test source set in :another cannot be resolved: missing\n\
                  vlie-generator-warning: prerequisites of the integration source set's Java compile task in :another cannot be resolved: missing\n";
    runner.script_ok(
        gradle,
        vlie_core::ProcessOutput {
            success: true,
            code: Some(0),
            stdout: Vec::new(),
            stderr: stderr.as_bytes().to_vec(),
        },
    );
    let mut args = vec!["vlieProjectModel".into()];
    let mut state = GenerationState::default();
    run_generation(
        gradle,
        &mut args,
        root,
        "",
        &SyncOptions::new(root.to_path_buf()),
        &mut state,
        &runner,
    )
    .unwrap();
    assert!(!state.outcome.all_failed);
    assert_eq!(state.outcome.failed_modules, [":broken"]);
    assert_eq!(
        state.outcome.failed_compilations,
        [
            (":valid".to_owned(), "main".to_owned()),
            (":another".to_owned(), "test".to_owned()),
            (":another".to_owned(), "integration".to_owned()),
        ]
    );
    assert_eq!(state.outcome.reasons.len(), 4);
}

#[test]
fn generation_large_task_graph_attributes_many_failed_source_sets() {
    use super::test_support::{empty_project_config, module};
    use std::fmt::Write as _;
    use vlie_sync_core::CompilationConfig;

    let mut owners = FxHashMap::default();
    let mut dependency_records = String::new();
    let mut failures = String::new();
    let mut config = empty_project_config();
    for module_index in 0..32 {
        let id = format!(":module{module_index}");
        let mut model_module = module(&id, &format!("module{module_index}"));
        for source_index in 0..8 {
            let name = format!("sourceSet{source_index}");
            let producer = format!("{id}:generate{source_index}");
            model_module.compilations.push(CompilationConfig {
                name: name.clone(),
                ..Default::default()
            });
            owners.insert(producer.clone(), vec![(id.clone(), name)]);
            if source_index % 2 == 0 {
                // A failed user compilation blocks the registered generator
                // without being a source-generation failure in its own right.
                let prerequisite = format!("{id}:compileSourceSet{source_index}Kotlin");
                writeln!(
                    dependency_records,
                    "vlie-generator-dep: {producer} {prerequisite}"
                )
                .unwrap();
                writeln!(failures, "* What went wrong:\nExecution failed for task '{prerequisite}'.\n> Compilation error.\n======").unwrap();
            }
        }
        config.modules.push(model_module);
    }
    let mut deps = FxHashMap::default();
    collect_generator_deps(&dependency_records, &mut deps);
    let mut outcome = GenerationOutcome::default();
    let summary =
        collect_failed_generator_tasks(&fake_output("", &failures), &owners, &deps, &mut outcome);
    assert_eq!(summary.ignored_compile_failures, 128);
    assert_eq!(summary.generator_failures, 128);
    assert_eq!(outcome.failed_compilations.len(), 128);
    assert!(outcome.failed_modules.is_empty());
    assert!(!outcome.all_failed);
    apply_generation_outcome(&mut config, &outcome);
    for module in &config.modules {
        for (index, compilation) in module.compilations.iter().enumerate() {
            assert_eq!(
                compilation.generated_sources_incomplete,
                index % 2 == 0,
                "{} {}",
                module.id,
                compilation.name
            );
        }
    }
    assert_eq!(config.failed_builds.len(), 1);
    assert_eq!(config.failed_builds[0].error.lines().count(), 128);
}
