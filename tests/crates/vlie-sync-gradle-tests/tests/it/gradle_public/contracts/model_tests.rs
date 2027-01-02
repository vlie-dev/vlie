// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gradle model tests.

use super::test_support::{empty_project_config, jar, module};
use super::*;
use vlie_sync_core::config::DependencyRef;
use vlie_sync_core::config::ModuleDepConfig;
use vlie_sync_core::config::SourceRootConfig;

/// Regression: `buildSrc` is never a member of `rootProject.allprojects`,
/// so its own model is synced separately (with `buildSrc` itself as the
/// invocation root) and merged in here. The merge must remap every id
/// and path so the result reads as if `buildSrc` were an ordinary
/// subproject — a raw splice would collide `buildSrc`'s own root module
/// id (`:`) with the outer build's root, and would leave its
/// `dependency_refs` pointing at the *outer* jar_pool's indices instead
/// of its own (now-shifted) ones.
#[test]
fn merge_buildsrc_model_remaps_ids_paths_and_jar_indices() {
    let mut raw = empty_project_config();
    raw.jar_pool.push(jar("/outer.jar"));
    raw.modules.push(module(":", "."));

    let mut buildsrc_raw = empty_project_config();
    buildsrc_raw.jar_pool.push(jar("/gradle-api.jar"));
    let mut root_module = module(":", "");
    root_module.dependency_refs.push(DependencyRef {
        index: 0,
        scope: "compile".to_string(),
    });
    root_module.module_deps.push(ModuleDepConfig {
        id: ":".to_string(),
        scope: "compile".to_string(),
        exported: false,
        compilation: None,
    });
    buildsrc_raw.modules.push(root_module);

    merge_buildsrc_model(Path::new("/w"), &mut raw, buildsrc_raw);

    assert_eq!(raw.jar_pool.len(), 2, "both jar pools must be present");
    assert_eq!(raw.modules.len(), 2, "the outer module plus buildSrc's");
    let merged = raw.modules.iter().find(|m| m.id == ":buildSrc").expect(
        "buildSrc's own root module (id \":\") must be remapped to \":buildSrc\", not \
         collide with the outer build's own root",
    );
    assert_eq!(merged.path.as_deref(), Some("buildSrc"));
    assert_eq!(
        merged.dependency_refs[0].index, 1,
        "buildSrc's own dependency_refs must be shifted by the outer jar_pool's length"
    );
    assert_eq!(
        merged.module_deps[0].id, ":buildSrc",
        "a buildSrc-internal module_dep must be remapped the same way as the module id \
         it targets, or it would point at the outer build's root instead"
    );
}

/// Regression: the `kotlin-dsl` plugin's generated `kotlin-dsl-accessors`
/// source set — Gradle-authored DSL plumbing calling internal runtime
/// helpers no classpath here resolves — reported thousands of unrelated
/// false positives once `buildSrc` started being modeled at all. It must
/// never reach the merged model as a source root, while `buildSrc`'s own
/// hand-written source root is kept and still gets the `buildSrc/`
/// prefix.
#[test]
fn merge_buildsrc_model_drops_kotlin_dsl_generated_source_roots_but_keeps_real_ones() {
    let mut raw = empty_project_config();
    raw.modules.push(module(":", "."));

    let mut buildsrc_raw = empty_project_config();
    let mut root_module = module(":", "");
    root_module.source_roots = vec![
        SourceRootConfig {
            path: "src/main/kotlin".to_string(),
            kind: "source".to_string(),
            language: Some("kotlin".to_string()),
            generated: false,
            package_prefix: None,
            excludes: vec![],
        },
        SourceRootConfig {
            path: "build/generated-sources/kotlin-dsl-accessors/kotlin".to_string(),
            kind: "source".to_string(),
            language: Some("kotlin".to_string()),
            generated: false,
            package_prefix: None,
            excludes: vec![],
        },
    ];
    buildsrc_raw.modules.push(root_module);

    merge_buildsrc_model(Path::new("/w"), &mut raw, buildsrc_raw);
    drop_kotlin_dsl_roots(&mut raw);

    let merged = raw.modules.iter().find(|m| m.id == ":buildSrc").unwrap();
    assert_eq!(
        merged.source_roots.len(),
        1,
        "the generated kotlin-dsl-accessors root must be dropped, got {:?}",
        merged.source_roots
    );
    assert_eq!(merged.source_roots[0].path, "buildSrc/src/main/kotlin");
}

/// Recovery must preserve a complete model for promotion and must
/// never treat a read failure as a malformed model to delete.
#[test]
fn interrupted_sync_preserves_complete_and_unreadable_output() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("sync-output.json");
    let options = SyncOptions::new(tmp.path().to_path_buf());
    assert!(
        recover_interrupted(&path, &options, ExtractionScope::Root)
            .unwrap()
            .is_none()
    );
    let mut model = empty_project_config();
    model.modules.push(module(":app", "app"));
    std::fs::write(&path, serde_json::to_vec(&model).unwrap()).unwrap();
    let (recovered, outcome) = recover_interrupted(&path, &options, ExtractionScope::Root)
        .unwrap()
        .unwrap();
    assert_eq!(recovered.modules[0].id, ":app");
    assert!(outcome.is_empty());
    assert!(path.is_file());

    assert!(matches!(
        recover_interrupted(tmp.path(), &options, ExtractionScope::Root),
        Err(SyncError::IoError(_))
    ));
    assert!(path.is_file());
}

/// ADR-0606: a compile forked to an executable runs javac's command
/// line, so the class name operands its arguments hold stay; one run
/// through the compiler API loses them.
#[test]
fn a_command_line_compile_keeps_its_class_name_operands() {
    let mut config: ProjectConfig = serde_json::from_str(
        r#"{"version": 2, "modules": [
          {"id": ":api", "source_roots": [],
           "compiler": {"java_compiler_args": ["-proc:full", "p.A"]},
           "compilations": [{"name": "main", "source_roots": [], "scopes": [],
             "java_compiler_args": ["-proc:full", "p.A"]}]},
          {"id": ":forked", "source_roots": [],
           "compiler": {"java_compiler_args": ["-proc:full", "p.A"],
             "java_compiler_command_line": true},
           "compilations": [{"name": "main", "source_roots": [], "scopes": [],
             "java_compiler_args": ["-proc:full", "p.A"],
             "java_compiler_command_line": true}]}]}"#,
    )
    .unwrap();
    drop_javac_operands(&mut config);
    let args = |module: &vlie_sync_core::config::ModuleConfig| {
        (
            module.compiler.as_ref().unwrap().java_compiler_args.clone(),
            module.compilations[0].java_compiler_args.clone().unwrap(),
        )
    };
    assert_eq!(
        args(&config.modules[0]),
        (
            vec!["-proc:full".to_string()],
            vec!["-proc:full".to_string()]
        )
    );
    let kept = vec!["-proc:full".to_string(), "p.A".to_string()];
    assert_eq!(args(&config.modules[1]), (kept.clone(), kept));
}

#[test]
fn gradle_model_process_result_distinguishes_valid_malformed_and_absent_output() {
    use vlie_core::ProcessOutput;
    use vlie_test_mocks::MockProcessRunner;

    let valid = serde_json::to_vec(&empty_project_config()).unwrap();
    for (model, success) in [
        (Some(valid.clone()), true),
        (Some(valid.clone()), false),
        (Some(b"{ malformed".to_vec()), true),
        (Some(b"{ malformed".to_vec()), false),
        (None, true),
        (None, false),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let gradle = Path::new("gradle");
        let options = SyncOptions::new(root.to_path_buf());
        let jvms = Jvms {
            default: String::new(),
            installed: Vec::new(),
        };
        let runner = MockProcessRunner::new();
        let output_model = model.clone();
        runner.script_with(gradle, move |request| {
            let is_model = request.args.iter().any(|arg| arg == "vlieProjectModel");
            if is_model && let Some(model) = &output_model {
                let path = request
                    .current_dir
                    .as_ref()
                    .expect("model working directory")
                    .join(".vlie/sync-output.json");
                std::fs::create_dir_all(path.parent().expect("model output directory"))?;
                std::fs::write(path, model)?;
            }
            let successful = !is_model || success;
            Ok(ProcessOutput {
                success: successful,
                code: Some(if successful { 0 } else { 1 }),
                stdout: Vec::new(),
                stderr: if successful {
                    Vec::new()
                } else {
                    b"* What went wrong:\nfixture failed\n".to_vec()
                },
            })
        });
        let result = vlie_sync_gradle::extract_with_runners(
            root,
            &options,
            &jvms,
            gradle,
            ExtractionScope::Root,
            &runner,
            &runner,
        );
        if model.as_ref() == Some(&valid) {
            let extracted = result.unwrap();
            assert_eq!(extracted.config.failed_builds.len(), usize::from(!success));
            if !success {
                assert!(
                    extracted.config.failed_builds[0]
                        .error
                        .contains("fixture failed")
                );
            }
        } else if success {
            assert!(matches!(result, Err(SyncError::ParseError(_))));
        } else {
            assert!(
                matches!(result, Err(SyncError::GradleFailed(message)) if message.contains("fixture failed"))
            );
        }
    }
}

#[test]
fn gradle_download_reports_distinguish_successful_noise_lenient_resolution_and_failed_run() {
    use vlie_core::ProcessOutput;
    use vlie_sync_core::config::FailedBuild;
    use vlie_test_mocks::MockProcessRunner;

    for (success, cause, expected_downloads) in
        [(true, false, 0), (true, true, 1), (false, false, 1)]
    {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let gradle = Path::new("gradle");
        let mut raw = empty_project_config();
        raw.failed_builds.push(FailedBuild {
            path: ".".into(),
            error: "module :app: unresolved dependency".into(),
            unresolved_only: true,
            downloads: Vec::new(),
        });
        let model = serde_json::to_vec(&raw).unwrap();
        let runner = MockProcessRunner::new();
        runner.script_with(gradle, move |request| {
            let is_model = request.args.iter().any(|arg| arg == "vlieProjectModel");
            if is_model {
                let output = request.current_dir.as_ref().unwrap().join(".vlie/sync-output.json");
                std::fs::create_dir_all(output.parent().unwrap())?;
                std::fs::write(output, &model)?;
            }
            let stderr = if is_model {
                let prefix = if cause { "vlie-cause: " } else { "" };
                format!("{prefix}Could not GET 'https://repo.example/a.jar'.\n{prefix}  > Received status code 401 from server: Unauthorized\n")
            } else { String::new() };
            let successful = !is_model || success;
            Ok(ProcessOutput { success: successful, code: Some(i32::from(!successful)), stdout: Vec::new(), stderr: stderr.into_bytes() })
        });
        let extracted = extract_with_runners(
            root,
            &SyncOptions::new(root.to_path_buf())
                .with_environment(std::iter::empty::<(&str, &str)>().collect()),
            &Jvms {
                default: String::new(),
                installed: Vec::new(),
            },
            gradle,
            ExtractionScope::Root,
            &runner,
            &runner,
        )
        .unwrap();
        assert_eq!(extracted.config.failed_builds.len(), 1);
        let build = &extracted.config.failed_builds[0];
        assert_eq!(build.path, ".");
        assert_eq!(build.unresolved_only, success);
        assert!(build.error.contains("module :app: unresolved dependency"));
        assert_eq!(build.downloads.len(), expected_downloads);
        if let Some(download) = build.downloads.first() {
            assert_eq!(download.host.as_deref(), Some("repo.example"));
        }
    }
}

#[test]
fn interrupted_nested_model_recovers_parent_source_paths_but_rejects_invalid_models() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("sync-output.json");
    let options = SyncOptions::new(tmp.path().to_path_buf());
    let mut model = empty_project_config();
    let mut nested = module(":app", ".");
    nested.source_roots.push(SourceRootConfig {
        path: "../shared/src/main/java".into(),
        kind: "source".into(),
        language: Some("java".into()),
        generated: false,
        package_prefix: None,
        excludes: Vec::new(),
    });
    model.modules.push(nested);
    let mut outcome = GenerationOutcome::default();
    outcome.record_compilation(":app".into(), "main".into());
    let write = |model: &ProjectConfig| {
        std::fs::write(&path, serde_json::to_vec(model).unwrap()).unwrap();
        save_outcome(&path, &outcome).unwrap();
    };
    write(&model);
    let (recovered, recovered_outcome) =
        recover_interrupted(&path, &options, ExtractionScope::Nested)
            .unwrap()
            .unwrap();
    assert_eq!(
        recovered.modules[0].source_roots[0].path,
        "../shared/src/main/java"
    );
    assert_eq!(recovered_outcome, outcome);
    assert!(path.is_file());

    assert!(
        recover_interrupted(&path, &options, ExtractionScope::Root)
            .unwrap()
            .is_none()
    );
    assert!(!path.exists());
    assert!(!state_path_for(&path).exists());

    model.modules[0].source_roots[0].path = "/outside/src/main/java".into();
    write(&model);
    assert!(
        recover_interrupted(&path, &options, ExtractionScope::Nested)
            .unwrap()
            .is_none()
    );
    assert!(!path.exists());
    assert!(!state_path_for(&path).exists());

    std::fs::write(&path, b"{ malformed").unwrap();
    save_outcome(&path, &outcome).unwrap();
    assert!(
        recover_interrupted(&path, &options, ExtractionScope::Nested)
            .unwrap()
            .is_none()
    );
    assert!(!path.exists());
    assert!(!state_path_for(&path).exists());
}

#[test]
fn gradle_buildsrc_rejects_malformed_and_invalid_output_without_losing_outer_model() {
    use vlie_core::ProcessOutput;
    use vlie_test_mocks::MockProcessRunner;

    let mut root_model = empty_project_config();
    root_model.modules.push(module(":app", "app"));
    let outer = serde_json::to_vec(&root_model).unwrap();
    let mut invalid_model = empty_project_config();
    invalid_model.modules = vec![module(":", "."), module(":", ".")];
    let invalid = serde_json::to_vec(&invalid_model).unwrap();
    for (nested_result, success, reason) in [
        (b"{ malformed".to_vec(), true, "parse"),
        (b"{ malformed".to_vec(), false, "buildsrc failed"),
        (invalid.clone(), true, "empty or duplicate module id"),
        (invalid, false, "empty or duplicate module id"),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let buildsrc = root.join("buildSrc");
        std::fs::create_dir_all(&buildsrc).unwrap();
        std::fs::write(buildsrc.join("build.gradle"), "").unwrap();
        let gradle = Path::new("gradle");
        let runner = MockProcessRunner::new();
        let outer = outer.clone();
        let nested = buildsrc.clone();
        runner.script_with(gradle, move |request| {
            let is_model = request.args.iter().any(|arg| arg == "vlieProjectModel");
            let is_nested = request.current_dir.as_ref() == Some(&nested);
            if is_model {
                let output = request.current_dir.as_ref().unwrap().join(SYNC_OUTPUT);
                std::fs::create_dir_all(output.parent().unwrap())?;
                std::fs::write(output, if is_nested { &nested_result } else { &outer })?;
            }
            let successful = !is_model || !is_nested || success;
            Ok(ProcessOutput {
                success: successful,
                code: Some(i32::from(!successful)),
                stdout: Vec::new(),
                stderr: if successful {
                    Vec::new()
                } else {
                    b"* What went wrong:\nbuildSrc failed\n".to_vec()
                },
            })
        });
        let options = SyncOptions::new(root.clone())
            .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted)
            .with_environment(std::iter::empty::<(&str, &str)>().collect());
        let jvms = Jvms {
            default: String::new(),
            installed: Vec::new(),
        };
        let model = extract_with_runners(
            &root,
            &options,
            &jvms,
            gradle,
            ExtractionScope::Root,
            &runner,
            &runner,
        )
        .unwrap()
        .config;
        assert_eq!(model.modules.len(), 1);
        assert_eq!(model.modules[0].id, ":app");
        assert_eq!(model.failed_builds.len(), 1);
        let failure = &model.failed_builds[0];
        assert_eq!(failure.path, "buildSrc");
        assert!(!failure.unresolved_only);
        assert!(
            failure.error.to_lowercase().contains(reason),
            "{}",
            failure.error
        );
        assert!(!buildsrc.join(SYNC_OUTPUT).exists());
        assert!(!state_path_for(&buildsrc.join(SYNC_OUTPUT)).exists());
        assert!(root.join(SYNC_OUTPUT).exists());
    }
}
