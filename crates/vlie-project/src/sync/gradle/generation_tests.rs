// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for Gradle `vlieGenerate` task classification and outcome
//! application.

use super::*;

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
fn is_compile_task_distinguishes_compilers_from_generators() {
    for task in [
        ":compileJava",
        ":app:compileJava",
        ":app:compileTestJava",
        ":app:compileDebugJavaWithJavac",
        ":compileKotlin",
        ":app:compileTestKotlin",
        ":app:compileKotlinJvm",
        ":app:compileCommonMainKotlinMetadata",
        ":app:compileGroovy",
        ":app:compileScala",
    ] {
        assert!(is_compile_task(task), "expected compile task: {task}");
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
    ] {
        assert!(!is_compile_task(task), "expected generator task: {task}");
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
        ":kt:compileKotlin".into(),
        vec![(":kt".into(), "main".into())],
    );

    // 1. User Java compile error is ignored even when registered as processor owner.
    let mut outcome = GenerationOutcome::default();
    let out = fake_output(
        "> Task :user:compileJava FAILED\n",
        "Execution failed for task ':user:compileJava'.\n\
         > Compilation failed; see the compiler output below.\n\
           /p/user/src/main/java/App.java:2: error: incompatible types\n\
         ==============================================================================\n",
    );
    let summary = collect_failed_generator_tasks(&out, &owners, &mut outcome);
    assert_eq!(summary.generator_failures, 0);
    assert_eq!(summary.ignored_compile_failures, 1);
    assert!(outcome.is_empty());

    // 2. Annotation processor uncaught exception marks :ap main incomplete.
    let mut outcome = GenerationOutcome::default();
    let out = fake_output(
        "",
        "Execution failed for task ':ap:compileJava'.\n\
         > Compilation failed; see the compiler output below.\n\
           An annotation processor threw an uncaught exception.\n\
           java.lang.RuntimeException: processor boom\n",
    );
    let summary = collect_failed_generator_tasks(&out, &owners, &mut outcome);
    assert_eq!(summary.generator_failures, 1);
    assert_eq!(summary.ignored_compile_failures, 0);
    assert_eq!(
        outcome.failed_compilations,
        vec![(":ap".into(), "main".into())]
    );

    // 3. Annotation processor unlocated Messager error marks :ap main incomplete.
    let mut outcome = GenerationOutcome::default();
    let out = fake_output(
        "",
        "Execution failed for task ':ap:compileJava'.\n\
         > Compilation failed; see the compiler output below.\n\
           error: missing required processor configuration\n",
    );
    let summary = collect_failed_generator_tasks(&out, &owners, &mut outcome);
    assert_eq!(summary.generator_failures, 1);
    assert_eq!(summary.ignored_compile_failures, 0);
    assert_eq!(
        outcome.failed_compilations,
        vec![(":ap".into(), "main".into())]
    );

    // 4. Non-compilation failure on compileJava (e.g. unresolved classpath) is attributed.
    let mut outcome = GenerationOutcome::default();
    let out = fake_output(
        "",
        "Execution failed for task ':ap:compileJava'.\n\
         > Could not resolve all files for configuration ':ap:annotationProcessor'.\n",
    );
    let summary = collect_failed_generator_tasks(&out, &owners, &mut outcome);
    assert_eq!(summary.generator_failures, 1);
    assert_eq!(summary.ignored_compile_failures, 0);
    assert_eq!(
        outcome.failed_compilations,
        vec![(":ap".into(), "main".into())]
    );

    // 5. Older Gradle format without embedded compiler lines falls back to full stderr.
    let mut outcome = GenerationOutcome::default();
    let out = fake_output(
        "",
        "An annotation processor threw an uncaught exception.\n\
         * What went wrong:\n\
         Execution failed for task ':ap:compileJava'.\n\
         > Compilation failed; see the compiler error output for details.\n",
    );
    let summary = collect_failed_generator_tasks(&out, &owners, &mut outcome);
    assert_eq!(summary.generator_failures, 1);
    assert_eq!(summary.ignored_compile_failures, 0);
    assert_eq!(
        outcome.failed_compilations,
        vec![(":ap".into(), "main".into())]
    );

    // 6. User Kotlin compile error is ignored.
    let mut outcome = GenerationOutcome::default();
    let out = fake_output(
        "> Task :kt:compileKotlin FAILED\n",
        "e: file:///p/kt/App.kt:3:14 Initializer type mismatch\n\
         Execution failed for task ':kt:compileKotlin'.\n\
         > Compilation error. See log for more details\n",
    );
    let summary = collect_failed_generator_tasks(&out, &owners, &mut outcome);
    assert_eq!(summary.generator_failures, 0);
    assert_eq!(summary.ignored_compile_failures, 1);
    assert!(outcome.is_empty());
}
