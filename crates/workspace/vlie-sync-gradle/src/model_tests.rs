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

