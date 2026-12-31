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

#[cfg(unix)]
fn fake_output(stdout: &str, stderr: &str) -> std::process::Output {
    use std::os::unix::process::ExitStatusExt;
    std::process::Output {
        status: std::process::ExitStatus::from_raw(256),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.as_bytes().to_vec(),
    }
}

#[cfg(unix)]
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

#[cfg(unix)]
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

#[cfg(unix)]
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
