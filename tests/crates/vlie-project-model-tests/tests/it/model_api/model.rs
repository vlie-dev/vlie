// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_project_model::model::{
    ClasspathItem, CompilationConfig, CompilationReference, CompilerConfig, CompilerOutput,
    DependencyConfig, DependencyRef, FailedBuild, JavaModulePlacement, MODEL_FEATURES,
    ModuleConfig, ModuleCoordinates, ModuleDepConfig, PROJECT_CONFIG_VERSION, ProjectConfig,
    SourceFilter, SourceRootConfig,
};
use vlie_project_model::model_file::{
    ProjectConfigError, load_project_config, write_project_config_raw as write_project_config,
};

/// The names of the entries of `dir`, in order.
fn files_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// REQ-1127: the baseline inventory for feature level 1. Exhaustive
/// patterns require each added model field to be considered here.
#[test]
fn model_feature_inventory() {
    use vlie_project_model::download::DownloadFailure;

    macro_rules! fields {
        ($model:ident { $($field:ident),+ $(,)? }) => {
            let _: fn($model) = |$model { $($field),+ }| {
                let _ = ($($field),+);
            };
        };
    }
    assert_eq!(MODEL_FEATURES, 1);
    fields!(ProjectConfig {
        version,
        model_features,
        synced_at,
        build_system,
        modules,
        jar_pool,
        working_set,
        module_edges_complete,
        included_builds,
        failed_builds,
        build_files,
    });
    fields!(FailedBuild {
        path,
        error,
        unresolved_only,
        downloads,
    });
    fields!(ModuleConfig {
        id,
        display_name,
        path,
        source_roots,
        dependencies,
        dependency_refs,
        module_deps,
        compiler,
        compilations,
        java_module,
        declared_java_module,
        coordinates,
        exported_classpath,
        exported_classpath_incomplete,
        unresolved_dependencies,
    });
    fields!(ModuleCoordinates { group, artifact });
    fields!(CompilationConfig {
        name,
        source_roots,
        scopes,
        depends_on,
        target_platform,
        friend_compilations,
        friend_module_compilations,
        kmp_depends_on,
        kmp_variants,
        kmp_metadata_visibility,
        kmp_default_source_set,
        kotlin_compiler_args,
        java_release,
        java_source,
        java_compiler_args,
        java_compiler_command_line,
        java_home,
        java_output,
        other_outputs,
        classpath,
        source_filter,
        classpath_incomplete,
        generated_sources_incomplete,
    });
    fields!(CompilationReference {
        module,
        compilation
    });
    fields!(SourceFilter { includes, excludes });
    fields!(CompilerOutput { compiler, path });
    fields!(SourceRootConfig {
        path,
        kind,
        language,
        generated,
        package_prefix,
        excludes,
    });
    fields!(DependencyConfig {
        id,
        group,
        artifact,
        version,
        classifier,
        path,
        source_path,
        scope,
        direct,
    });
    fields!(ModuleDepConfig {
        id,
        scope,
        exported,
        compilation,
    });
    fields!(DependencyRef { index, scope });
    fields!(CompilerConfig {
        java_release,
        java_source,
        java_target,
        kotlin_version,
        kotlin_api_version,
        kotlin_language_version,
        kotlin_plugin_ids,
        annotation_processors,
        java_compiler_args,
        java_compiler_command_line,
        kotlin_compiler_args,
    });
    fields!(DownloadFailure {
        kind,
        host,
        settings,
        detail,
        offline
    });
    let _: fn(JavaModulePlacement) = |placement| match placement {
        JavaModulePlacement::SourcePath { name } | JavaModulePlacement::Patch { name } => {
            let _ = name;
        }
    };
    let _: fn(ClasspathItem) = |item| match item {
        ClasspathItem::Archive { index } => {
            let _ = index;
        }
        ClasspathItem::Compilation {
            module,
            compilation,
        } => {
            let _ = (module, compilation);
        }
    };
}

#[test]
fn descriptors_drop_leading_dot_components() {
    let root = tempfile::tempdir().unwrap();
    let config: ProjectConfig = serde_json::from_str(
        r#"{"version":1,"build_system":"maven",
        "modules":[{"id":"root","path":".","source_roots":[]},
                   {"id":"child","path":"././child","source_roots":[]}]}"#,
    )
    .unwrap();
    std::fs::create_dir(root.path().join("child")).unwrap();
    for (module, path) in config.modules.iter().zip(["pom.xml", "child/pom.xml"]) {
        let expected = root.path().join(path);
        std::fs::write(&expected, "").unwrap();
        assert_eq!(
            config.descriptor_of(root.path(), module).as_os_str(),
            expected.as_os_str()
        );
    }
}

/// A version-1 model's level is a source level, unless the module's
/// javac arguments pass `--release` with it.
#[test]
fn a_version_1_level_is_a_release_only_where_the_arguments_say_so() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(dir.path().join(".vlie")).unwrap();
    std::fs::write(
        dir.path().join(".vlie/project.json"),
        r#"{"version": 1, "modules": [
          {"id": ":a", "source_roots": [], "compiler": {"java_release": 17}},
          {"id": ":b", "source_roots": [], "compiler": {"java_release": 21,
            "java_compiler_args": ["-Xlint:all", "--release", "21"]}},
          {"id": ":c", "source_roots": [], "compiler": {"java_release": 11,
            "java_compiler_args": ["--release=11"]}}]}"#,
    )
    .unwrap();
    let config = load_project_config(dir.path()).unwrap().unwrap();
    let levels: Vec<(Option<u8>, Option<u8>)> = config
        .modules
        .iter()
        .map(|m| {
            let c = m.compiler.as_ref().unwrap();
            (c.java_release, c.java_source)
        })
        .collect();
    assert_eq!(
        levels,
        [(None, Some(17)), (Some(21), None), (Some(11), None)]
    );
    assert_eq!(config.version, PROJECT_CONFIG_VERSION);
}

/// REQ-9903: a source filter admits a file that one of its includes
/// matches and none of its excludes does, and every file when empty.
#[test]
fn a_source_filter_admits_what_its_includes_select_less_its_excludes() {
    let filter = |includes: &[&str], excludes: &[&str]| SourceFilter {
        includes: includes.iter().map(|s| s.to_string()).collect(),
        excludes: excludes.iter().map(|s| s.to_string()).collect(),
    };
    let path = Path::new;
    assert!(filter(&[], &[]).admits(path("a/B.java")));
    let both = filter(&["**/*.java"], &["**/gwt/**"]);
    assert!(both.admits(path("a/B.java")));
    assert!(!both.admits(path("a/gwt/B.java")));
    assert!(!both.admits(path("a/B.kt")));
    let only_includes = filter(&["module-info.java"], &[]);
    assert!(only_includes.admits(path("module-info.java")));
    assert!(!only_includes.admits(path("a/B.java")));
    assert!(filter(&[], &["module-info.java"]).admits(path("a/B.java")));
}

/// REQ-9903: a root's excludes match as Maven's and Gradle's Ant-style
/// source filters do.
#[test]
fn a_root_excludes_what_its_patterns_match() {
    let root = |excludes: &[&str]| SourceRootConfig {
        path: "src".into(),
        kind: "source".into(),
        language: Some("java".into()),
        generated: false,
        package_prefix: None,
        excludes: excludes.iter().map(|s| s.to_string()).collect(),
    };
    let path = Path::new;
    let top = root(&["module-info.java"]);
    assert!(top.excludes_path(path("module-info.java")));
    assert!(
        !top.excludes_path(path("a/module-info.java")),
        "a pattern without a directory names a file at the top of the root"
    );
    let deep = root(&["**/module-info.java"]);
    assert!(deep.excludes_path(path("module-info.java")));
    assert!(deep.excludes_path(path("a/b/module-info.java")));
    let dir = root(&["com/google/common/gwt/"]);
    assert!(dir.excludes_path(path("com/google/common/gwt/A.java")));
    assert!(!dir.excludes_path(path("com/google/common/A.java")));
    let glob = root(&["**/*Test?.java"]);
    assert!(glob.excludes_path(path("p/FooTest1.java")));
    assert!(!glob.excludes_path(path("p/FooTest.java")));
    assert!(!root(&[]).excludes_path(path("A.java")));
}

#[test]
fn project_config_serialization_roundtrip() {
    let config = ProjectConfig {
        model_features: 0,
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
        jar_pool: Vec::new(),
        working_set: Vec::new(),
        version: 1,
        synced_at: Some("2026-06-07T12:00:00Z".to_string()),
        build_system: Some("gradle".to_string()),
        modules: vec![ModuleConfig {
            dependency_refs: Vec::new(),
            id: ":app".to_string(),
            display_name: Some("app".to_string()),
            path: Some("app".to_string()),
            source_roots: vec![SourceRootConfig {
                path: "app/src/main/java".to_string(),
                kind: "source".to_string(),
                language: Some("java".to_string()),
                generated: false,
                package_prefix: None,
                excludes: vec![],
            }],
            dependencies: vec![DependencyConfig {
                id: "com.google.guava:guava:33.0.0".to_string(),
                group: "com.google.guava".to_string(),
                artifact: "guava".to_string(),
                version: "33.0.0".to_string(),
                classifier: None,
                path: "/Users/test/.gradle/guava.jar".to_string(),
                source_path: None,
                scope: "compile".to_string(),
                direct: true,
            }],
            module_deps: vec![ModuleDepConfig {
                id: ":core".to_string(),
                scope: "compile".to_string(),
                exported: true,
                compilation: None,
            }],
            compiler: Some(CompilerConfig {
                java_release: Some(17),
                java_source: None,
                java_target: None,
                kotlin_version: None,
                kotlin_api_version: None,
                kotlin_language_version: None,
                kotlin_plugin_ids: Vec::new(),
                annotation_processors: vec![],
                java_compiler_args: vec!["-Xlint:all".to_string()],
                java_compiler_command_line: false,
                kotlin_compiler_args: vec![],
            }),
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        }],
    };

    let json = serde_json::to_string_pretty(&config).unwrap();
    let deserialized: ProjectConfig = serde_json::from_str(&json).unwrap();

    assert_eq!(deserialized.version, 1);
    assert_eq!(deserialized.modules.len(), 1);
    assert_eq!(deserialized.modules[0].id, ":app");
    assert_eq!(deserialized.modules[0].source_roots.len(), 1);
    assert_eq!(deserialized.modules[0].dependencies.len(), 1);
    assert_eq!(deserialized.modules[0].module_deps.len(), 1);
    let compiler = deserialized.modules[0].compiler.as_ref().unwrap();
    assert_eq!(compiler.java_release, Some(17));
    assert_eq!(compiler.java_compiler_args, vec!["-Xlint:all"]);
}

#[test]
fn project_config_minimal() {
    let json = r#"{
        "version": 1,
        "modules": []
    }"#;
    let config: ProjectConfig = serde_json::from_str(json).unwrap();
    assert_eq!(config.version, 1);
    assert!(config.modules.is_empty());
    assert!(config.synced_at.is_none());
    assert!(config.build_system.is_none());
}

/// A module's coordinates read back as the Gradle init script writes
/// them, an empty group as no known group, and a model that records
/// none as `None`.
#[test]
fn module_coordinates_read_back_from_the_model() {
    let json = r#"{"version": 2, "modules": [
        {"id": ":core", "source_roots": [],
         "coordinates": {"group": "org.example", "artifact": "core-lib"}},
        {"id": ":app", "source_roots": [],
         "coordinates": {"group": "", "artifact": "app"}},
        {"id": ":old", "source_roots": []}
    ]}"#;
    let config: ProjectConfig = serde_json::from_str(json).unwrap();
    let coordinates: Vec<_> = config
        .modules
        .iter()
        .map(|m| {
            m.coordinates
                .as_ref()
                .map(|c| (c.known_group(), c.artifact.as_str()))
        })
        .collect();
    assert_eq!(
        coordinates,
        [
            Some((Some("org.example"), "core-lib")),
            Some((None, "app")),
            None
        ]
    );
}

#[test]
fn write_and_load_project_config() {
    let dir = tempfile::TempDir::new().unwrap();
    let config = ProjectConfig {
        model_features: 0,
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
        jar_pool: Vec::new(),
        working_set: Vec::new(),
        version: 1,
        synced_at: Some("2026-06-07T12:00:00Z".to_string()),
        build_system: Some("gradle".to_string()),
        modules: vec![ModuleConfig {
            dependency_refs: Vec::new(),
            id: ":app".to_string(),
            display_name: Some("app".to_string()),
            path: Some("app".to_string()),
            source_roots: vec![SourceRootConfig {
                path: "app/src/main/java".to_string(),
                kind: "source".to_string(),
                language: Some("java".to_string()),
                generated: false,
                package_prefix: None,
                excludes: vec![],
            }],
            dependencies: vec![],
            module_deps: vec![],
            compiler: Some(CompilerConfig {
                java_release: Some(17),
                java_source: None,
                java_target: None,
                kotlin_version: None,
                kotlin_api_version: None,
                kotlin_language_version: None,
                kotlin_plugin_ids: Vec::new(),
                annotation_processors: vec![],
                java_compiler_args: vec![],
                java_compiler_command_line: false,
                kotlin_compiler_args: vec![],
            }),
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        }],
    };

    write_project_config(dir.path(), &config).unwrap();

    // A version-1 `java_release` may have been a `-source` level, so it
    // loads as one.
    let loaded = load_project_config(dir.path()).unwrap().unwrap();
    assert_eq!(loaded.version, PROJECT_CONFIG_VERSION);
    assert_eq!(loaded.modules.len(), 1);
    assert_eq!(loaded.modules[0].id, ":app");
    let compiler = loaded.modules[0].compiler.as_ref().unwrap();
    assert_eq!(compiler.java_release, None);
    assert_eq!(compiler.java_source, Some(17));

    // A current file keeps its release.
    let current = ProjectConfig {
        version: PROJECT_CONFIG_VERSION,
        ..config
    };
    write_project_config(dir.path(), &current).unwrap();
    let loaded = load_project_config(dir.path()).unwrap().unwrap();
    let compiler = loaded.modules[0].compiler.as_ref().unwrap();
    assert_eq!(compiler.java_release, Some(17));
    assert_eq!(compiler.java_source, None);
}

#[test]
fn load_project_config_missing() {
    let dir = tempfile::TempDir::new().unwrap();
    let loaded = load_project_config(dir.path()).unwrap();
    assert!(loaded.is_none());
}

/// REQ-1127: a model a newer sync wrote loads with every field this
/// reader knows, ignores the ones it doesn't, keeps its version and says
/// it came from a newer schema.
#[test]
fn a_newer_schema_loads_forward_compatibly() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(dir.path().join(".vlie")).unwrap();
    std::fs::write(
        dir.path().join(".vlie/project.json"),
        r#"{"version": 0, "future_field": {"a": [1, 2]}, "modules": [
          {"id": ":app", "source_roots": [], "future_module_field": true,
           "compiler": {"java_release": 21, "future_compiler_field": "x"}}]}"#
            .replace(
                "\"version\": 0",
                &format!("\"version\": {}", PROJECT_CONFIG_VERSION + 1),
            ),
    )
    .unwrap();
    let config = load_project_config(dir.path()).unwrap().unwrap();
    assert_eq!(config.version, PROJECT_CONFIG_VERSION + 1);
    assert!(config.from_newer_schema());
    assert_eq!(config.modules[0].id, ":app");
    let compiler = config.modules[0].compiler.as_ref().unwrap();
    assert_eq!(
        compiler.java_release,
        Some(21),
        "a newer level stays a release"
    );
    assert!(config.is_complete());
}

/// REQ-1127: a model that doesn't parse, as one a killed write truncated,
/// is an error the caller reports, not a missing model.
#[test]
fn a_malformed_model_is_an_error_not_a_missing_one() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(dir.path().join(".vlie")).unwrap();
    std::fs::write(
        dir.path().join(".vlie/project.json"),
        r#"{"version": 2, "modules": [{"id": ":app", "sou"#,
    )
    .unwrap();
    let loaded = load_project_config(dir.path());
    assert!(
        matches!(loaded, Err(ProjectConfigError::Malformed { .. })),
        "{loaded:?}"
    );
    let message = loaded.unwrap_err().to_string();
    assert!(message.contains("isn't a valid project model"), "{message}");
}

/// REQ-1127: an unreadable `.vlie/project.json` (such as a directory at
/// that path) surfaces [`ProjectConfigError::Unreadable`] instead of
/// reading as absent.
#[test]
fn an_unreadable_model_is_an_error_not_a_missing_one() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(dir.path().join(".vlie/project.json")).unwrap();
    let loaded = load_project_config(dir.path());
    assert!(
        matches!(loaded, Err(ProjectConfigError::Unreadable { .. })),
        "{loaded:?}"
    );
    let message = loaded.unwrap_err().to_string();
    assert!(message.contains("can't read"), "{message}");
}

/// A write replaces the model whole and leaves no staging file behind.
#[test]
fn a_write_replaces_the_model_whole() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut config: ProjectConfig =
        serde_json::from_str(r#"{"version": 2, "modules": []}"#).unwrap();
    write_project_config(dir.path(), &config).unwrap();
    config.synced_at = Some("now".into());
    write_project_config(dir.path(), &config).unwrap();
    let loaded = load_project_config(dir.path()).unwrap().unwrap();
    assert_eq!(loaded.synced_at.as_deref(), Some("now"));
    assert_eq!(files_in(&dir.path().join(".vlie")), ["project.json"]);
}

fn root(path: &str, kind: &str) -> SourceRootConfig {
    SourceRootConfig {
        path: path.into(),
        kind: kind.into(),
        language: Some("java".into()),
        generated: false,
        package_prefix: None,
        excludes: vec![],
    }
}

fn dependency(path: &str, scope: &str) -> DependencyConfig {
    DependencyConfig {
        id: path.into(),
        group: "g".into(),
        artifact: path.into(),
        version: "1".into(),
        classifier: None,
        path: path.into(),
        source_path: None,
        scope: scope.into(),
        direct: true,
    }
}

/// ADR-0437: a module the sync gives no compilations compiles `main`
/// without the test-scoped dependencies and `test` with every one, on
/// top of `main`.
#[test]
fn a_module_without_compilations_derives_main_and_test() {
    let config = ProjectConfig {
        model_features: 0,
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
        version: PROJECT_CONFIG_VERSION,
        synced_at: None,
        build_system: Some("gradle".into()),
        jar_pool: vec![dependency("/pool/junit.jar", "compile")],
        working_set: Vec::new(),
        modules: vec![ModuleConfig {
            id: ":app".into(),
            display_name: None,
            path: None,
            source_roots: vec![
                root("src/main/java", "source"),
                root("src/test/java", "test"),
                SourceRootConfig {
                    language: None,
                    ..root("src/test/resources", "test-resource")
                },
            ],
            dependencies: vec![dependency("/libs/guava.jar", "compile")],
            dependency_refs: vec![DependencyRef {
                index: 0,
                scope: "test".into(),
            }],
            module_deps: Vec::new(),
            compiler: None,
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        }],
    };
    let module = &config.modules[0];
    let compilations = module.effective_compilations();
    let names: Vec<&str> = compilations.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["main", "test"]);
    assert_eq!(compilations[0].source_roots, ["src/main/java"]);
    assert_eq!(compilations[1].source_roots, ["src/test/java"]);
    assert_eq!(compilations[1].depends_on, ["main"]);

    let main = module.compilation_archives(&config, &compilations[0]);
    assert_eq!(main, [PathBuf::from("/libs/guava.jar")]);
    let test = module.compilation_archives(&config, &compilations[1]);
    assert_eq!(
        test,
        [
            PathBuf::from("/libs/guava.jar"),
            PathBuf::from("/pool/junit.jar")
        ]
    );
}

/// A compilation compiles tests by its name or by taking the `test`
/// scope, and `main` or a platform target's main never does.
#[test]
fn a_compilation_compiles_tests_by_its_name_or_its_test_scope() {
    let compilation = |name: &str, scopes: &[&str]| CompilationConfig {
        name: name.into(),
        source_roots: Vec::new(),
        scopes: scopes.iter().map(|s| (*s).to_string()).collect(),
        depends_on: Vec::new(),
        target_platform: Default::default(),
        friend_module_compilations: Vec::new(),
        friend_compilations: Vec::new(),
        kmp_depends_on: Vec::new(),
        kmp_variants: None,
        kmp_metadata_visibility: None,
        kmp_default_source_set: false,
        kotlin_compiler_args: None,
        java_release: None,
        java_source: None,
        java_compiler_args: None,
        java_compiler_command_line: false,
        java_home: None,
        java_output: None,
        other_outputs: Vec::new(),
        classpath: Vec::new(),
        source_filter: None,
        classpath_incomplete: false,
        generated_sources_incomplete: false,
    };
    assert!(compilation("test", &[]).compiles_tests());
    assert!(compilation("jvmTest", &["jvmTest"]).compiles_tests());
    assert!(compilation("integration", &["compile", "test"]).compiles_tests());
    assert!(!compilation("main", &["compile", "provided"]).compiles_tests());
    assert!(!compilation("jvmMain", &["jvmMain"]).compiles_tests());
    assert!(!compilation("compile-java11", &["compile"]).compiles_tests());
}

/// A sync that names its compilations keeps them as written.
#[test]
fn a_module_with_compilations_keeps_them() {
    let named = CompilationConfig {
        name: "jvmMain".into(),
        source_roots: vec!["src/commonMain/kotlin".into(), "src/jvmMain/kotlin".into()],
        scopes: vec!["jvmMain".into()],
        depends_on: Vec::new(),
        target_platform: Default::default(),
        friend_module_compilations: Vec::new(),
        friend_compilations: Vec::new(),
        kmp_depends_on: Vec::new(),
        kmp_variants: None,
        kmp_metadata_visibility: None,
        kmp_default_source_set: false,
        kotlin_compiler_args: None,
        java_release: None,
        java_source: None,
        java_compiler_args: None,
        java_compiler_command_line: false,
        java_home: None,
        java_output: None,
        other_outputs: Vec::new(),
        classpath: Vec::new(),
        source_filter: None,
        classpath_incomplete: false,
        generated_sources_incomplete: false,
    };
    let module = ModuleConfig {
        id: ":kmp".into(),
        display_name: None,
        path: None,
        source_roots: vec![root("src/jvmMain/kotlin", "source")],
        dependencies: Vec::new(),
        dependency_refs: Vec::new(),
        module_deps: Vec::new(),
        compiler: None,
        compilations: vec![named.clone()],
        java_module: None,
        declared_java_module: None,
        coordinates: None,
        exported_classpath: Vec::new(),
        exported_classpath_incomplete: false,
        unresolved_dependencies: Vec::new(),
    };
    assert_eq!(module.effective_compilations(), [named]);
}

/// REQ-9993: a compilation reads the class directories of compilers
/// whose sources Vlie doesn't analyze, its own and those of each
/// compilation it reads, through its ordered classpath or its edges;
/// kotlinc's it reads from source. REQ-9995: an ordered compilation's
/// archives are its classpath's, in that order.
#[test]
fn a_compilation_reads_the_classes_of_compilers_vlie_does_not_analyze() {
    let config: ProjectConfig = serde_json::from_str(
        r#"{"version": 2,
          "jar_pool": [
            {"id": "b", "group": "g", "artifact": "b", "version": "1", "path": "/r/b.jar"},
            {"id": "a", "group": "g", "artifact": "a", "version": "1", "path": "/r/a.jar"}],
          "modules": [
            {"id": ":aspects", "source_roots": [], "compilations": [
              {"name": "main", "source_roots": [], "scopes": ["compile"],
               "other_outputs": [{"compiler": "ajc", "path": "/o/aspectj/main"},
                                 {"compiler": "kotlinc", "path": "/o/kotlin/main"}]},
              {"name": "test", "source_roots": [], "scopes": ["test"],
               "depends_on": ["main"]}]},
            {"id": ":app", "source_roots": [], "compilations": [
              {"name": "main", "source_roots": [], "scopes": ["compile"],
               "classpath": [{"ref": 0}, {"module": ":aspects", "compilation": "main"}, {"ref": 1}]}]}]}"#,
    )
    .unwrap();
    let compilation = |module: usize, name: &str| {
        config.modules[module]
            .effective_compilations()
            .into_iter()
            .find(|c| c.name == name)
            .unwrap()
    };
    let aspects = &config.modules[0];
    assert_eq!(
        aspects.unanalyzed_outputs(&config, &compilation(0, "main")),
        [PathBuf::from("/o/aspectj/main")]
    );
    assert_eq!(
        aspects.unanalyzed_outputs(&config, &compilation(0, "test")),
        [PathBuf::from("/o/aspectj/main")]
    );
    let app = &config.modules[1];
    assert_eq!(
        app.unanalyzed_outputs(&config, &compilation(1, "main")),
        [PathBuf::from("/o/aspectj/main")]
    );
    assert_eq!(
        app.compilation_archives(&config, &compilation(1, "main")),
        [PathBuf::from("/r/b.jar"), PathBuf::from("/r/a.jar")]
    );
}

/// REQ-9993: a module without named compilations reads the classes of the
/// modules its edges name, for the scopes a compilation takes.
#[test]
fn a_derived_compilation_reads_unanalyzed_classes_through_its_module_edges() {
    let config: ProjectConfig = serde_json::from_str(
        r#"{"version": 4, "modules": [
            {"id": ":groovy", "source_roots": [], "compilations": [
              {"name": "main", "source_roots": [], "scopes": [],
               "other_outputs": [{"compiler": "groovyc", "path": "/o/groovy/main"}]},
              {"name": "testFixtures", "source_roots": [], "scopes": [],
               "other_outputs": [{"compiler": "groovyc", "path": "/o/groovy/fixtures"}]}]},
            {"id": ":app",
             "source_roots": [{"path": "app/src", "kind": "source", "language": "java"},
                              {"path": "app/test", "kind": "test", "language": "java"}],
             "module_deps": [{"id": ":groovy"},
               {"id": ":groovy", "scope": "test", "compilation": "testFixtures"}]}]}"#,
    )
    .unwrap();
    let app = &config.modules[1];
    let read: Vec<_> = app
        .effective_compilations()
        .iter()
        .map(|c| (c.name.clone(), app.unanalyzed_outputs(&config, c)))
        .collect();
    let main = PathBuf::from("/o/groovy/main");
    let fixtures = PathBuf::from("/o/groovy/fixtures");
    assert_eq!(
        read,
        [
            ("main".to_owned(), vec![main.clone()]),
            ("test".to_owned(), vec![main, fixtures]),
        ]
    );
}

#[cfg(unix)]
#[test]
fn relativize_sources_resolves_missing_roots_under_aliased_workspace() {
    use std::os::unix::fs::symlink;

    let real = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(real.path().join("src/main/java")).unwrap();
    std::fs::create_dir_all(real.path().join("src/main/kotlin")).unwrap();
    let alias_parent = tempfile::tempdir().unwrap();
    let alias = alias_parent.path().join("alias");
    symlink(real.path(), &alias).unwrap();

    let mut config: ProjectConfig = serde_json::from_value(serde_json::json!({
        "version": PROJECT_CONFIG_VERSION,
        "modules": [{
            "id": ":root",
            "path": ".",
            "source_roots": [
                {"path": alias.join("src/main/java").to_string_lossy(), "kind": "source", "language": "java"},
                {"path": alias.join("src/main/kotlin").to_string_lossy(), "kind": "source", "language": "kotlin"},
                {"path": alias.join("src/test/java").to_string_lossy(), "kind": "test", "language": "java"},
                {"path": alias.join("src/test/kotlin").to_string_lossy(), "kind": "test", "language": "kotlin"}
            ],
            "compilations": [{
                "name": "test",
                "source_roots": [
                    alias.join("src/test/java").to_string_lossy(),
                    alias.join("src/test/kotlin").to_string_lossy()
                ],
                "scopes": ["compile", "test"]
            }]
        }]
    }))
    .unwrap();

    config.relativize_sources(real.path());
    assert_eq!(config.modules[0].source_roots[0].path, "src/main/java");
    assert_eq!(config.modules[0].source_roots[1].path, "src/main/kotlin");
    assert_eq!(config.modules[0].source_roots[2].path, "src/test/java");
    assert_eq!(config.modules[0].source_roots[3].path, "src/test/kotlin");
    assert_eq!(
        config.modules[0].compilations[0].source_roots,
        ["src/test/java", "src/test/kotlin"]
    );
}

#[test]
fn relativize_sources_resolves_existing_and_missing_java_and_kotlin_roots_across_verbatim_and_ordinary_paths()
 {
    let tmp = tempfile::tempdir().unwrap();
    let canonical = tmp.path().canonicalize().unwrap();
    let ordinary = vlie_project_model::trust::strip_verbatim_prefix(&canonical);
    std::fs::create_dir_all(ordinary.join("src/main/java")).unwrap();
    std::fs::create_dir_all(ordinary.join("src/main/kotlin")).unwrap();

    for (root, candidate_base) in [(&canonical, &ordinary), (&ordinary, &canonical)] {
        let mut config: ProjectConfig = serde_json::from_value(serde_json::json!({
            "version": PROJECT_CONFIG_VERSION,
            "modules": [{
                "id": ":root",
                "path": ".",
                "source_roots": [
                    {"path": candidate_base.join("src/main/java").to_string_lossy(), "kind": "source", "language": "java"},
                    {"path": candidate_base.join("src/main/kotlin").to_string_lossy(), "kind": "source", "language": "kotlin"},
                    {"path": candidate_base.join("src/test/java").to_string_lossy(), "kind": "test", "language": "java"},
                    {"path": candidate_base.join("src/test/kotlin").to_string_lossy(), "kind": "test", "language": "kotlin"}
                ],
                "compilations": [{
                    "name": "test",
                    "source_roots": [
                        candidate_base.join("src/test/java").to_string_lossy(),
                        candidate_base.join("src/test/kotlin").to_string_lossy()
                    ],
                    "scopes": ["compile", "test"]
                }]
            }]
        }))
        .unwrap();
        config.relativize_sources(root);
        assert_eq!(
            config.modules[0]
                .source_roots
                .iter()
                .map(|r| r.path.as_str())
                .collect::<Vec<_>>(),
            [
                "src/main/java",
                "src/main/kotlin",
                "src/test/java",
                "src/test/kotlin"
            ],
            "root: {root:?}, candidate_base: {candidate_base:?}"
        );
        assert_eq!(
            config.modules[0].compilations[0].source_roots,
            ["src/test/java", "src/test/kotlin"],
            "root: {root:?}, candidate_base: {candidate_base:?}"
        );
    }
}

#[test]
fn older_models_read_missing_java_output_as_none_and_empty_java_output_is_rejected() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(dir.path().join(".vlie")).unwrap();

    // A version-3 model without `java_output` loads with `None` (unknown).
    std::fs::write(
        dir.path().join(".vlie/project.json"),
        r#"{"version": 3, "modules": [{"id": ":app", "source_roots": [],
            "compilations": [{"name": "main", "source_roots": [], "scopes": []}]}]}"#,
    )
    .unwrap();
    let loaded = load_project_config(dir.path()).unwrap().unwrap();
    assert!(!loaded.from_newer_schema());
    assert_eq!(loaded.modules[0].compilations[0].java_output, None);

    // A current-version model preserves `java_output`.
    std::fs::write(
        dir.path().join(".vlie/project.json"),
        format!(
            r#"{{"version": {PROJECT_CONFIG_VERSION}, "modules": [{{"id": ":app", "source_roots": [],
            "compilations": [{{"name": "main", "source_roots": [], "scopes": [],
              "java_output": "/tmp/app/target/classes"}}]}}]}}"#
        ),
    )
    .unwrap();
    let loaded = load_project_config(dir.path()).unwrap().unwrap();
    assert_eq!(
        loaded.modules[0].compilations[0].java_output.as_deref(),
        Some("/tmp/app/target/classes")
    );

    // An empty `java_output` is rejected by model validation.
    std::fs::write(
        dir.path().join(".vlie/project.json"),
        format!(
            r#"{{"version": {PROJECT_CONFIG_VERSION}, "modules": [{{"id": ":app", "source_roots": [],
            "compilations": [{{"name": "main", "source_roots": [], "scopes": [],
              "java_output": ""}}]}}]}}"#
        ),
    )
    .unwrap();
    let err = load_project_config(dir.path()).unwrap_err();
    assert!(
        err.to_string()
            .contains("invalid compilation path or archive reference"),
        "{err}"
    );
}

fn in_working_set(pattern: &str, id: &str) -> bool {
    let model: ProjectConfig = serde_json::from_value(
        serde_json::json!({"version": 4, "modules": [], "working_set": [pattern]}),
    )
    .unwrap();
    model.in_working_set(id)
}

#[test]
fn a_glob_matches_module_ids() {
    assert!(in_working_set(":core:*", ":core:api"));
    assert!(in_working_set("*api", ":core:api"));
    assert!(in_working_set(":core", ":core"));
    assert!(!in_working_set(":core", ":core:api"));
    assert!(!in_working_set(":web:*", ":core:api"));
    assert!(in_working_set("*", ""));
}

/// A pattern with many runs that almost matches ends at once: a build
/// file or a hand-edited model can hold any pattern.
#[test]
fn a_pattern_with_many_runs_ends_at_once() {
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    };
    use tracing::field::{Field, Visit};
    use tracing_subscriber::prelude::*;

    struct WildcardWork(Arc<AtomicU64>);
    impl Visit for WildcardWork {
        fn record_debug(&mut self, _: &Field, _: &dyn std::fmt::Debug) {}
        fn record_u64(&mut self, field: &Field, value: u64) {
            if field.name() == "steps" {
                self.0.fetch_add(value, Ordering::Relaxed);
            }
        }
    }
    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for WildcardWork {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            _: tracing_subscriber::layer::Context<'_, S>,
        ) {
            if event.metadata().target() == "vlie_project_model::wildcard" {
                event.record(&mut WildcardWork(Arc::clone(&self.0)));
            }
        }
    }
    let steps = Arc::new(AtomicU64::new(0));
    let subscriber = tracing_subscriber::registry().with(WildcardWork(Arc::clone(&steps)));
    tracing::subscriber::with_default(subscriber, || {
        let stars = "*a".repeat(40) + "b";
        let text = "a".repeat(200);
        assert!(!in_working_set(&stars, &text));
        assert!(!vlie_project_model::model::excluded_by(
            std::slice::from_ref(&stars),
            Path::new(&text)
        ));
        let deep = "**/a/".repeat(40) + "b";
        let path: PathBuf = std::iter::repeat_n("a", 200).collect();
        assert!(!vlie_project_model::model::excluded_by(
            std::slice::from_ref(&deep),
            &path
        ));
        assert!(vlie_project_model::model::excluded_by(
            &[deep],
            &path.join("b")
        ));
    });
    let steps = steps.load(Ordering::Relaxed);
    assert!(
        steps > 0 && steps < 10_000,
        "wildcard work must stay bounded"
    );
}

/// REQ-9903: a run gives back what it took too much of, within one
/// segment and across directories.
#[test]
fn a_run_takes_as_much_as_the_rest_of_the_pattern_leaves() {
    let matches = |pattern: &str, path: &str| {
        vlie_project_model::model::excluded_by(&[pattern.to_owned()], Path::new(path))
    };
    assert!(matches("**/gen/**/A?.java", "gen/x/gen/y/z/AB.java"));
    assert!(matches("**/gen/A.java", "gen/gen/A.java"));
    assert!(matches("a/**", "a"));
    assert!(matches("*Test*.java", "MyTestTests.java"));
    assert!(!matches("**/gen/A.java", "gen/x/A.java"));
    assert!(!matches("A?.java", "A.java"));
    assert!(!matches("a/*/b", "a/b"));
    assert!(!matches("a/b", "a/b/c"));
}

#[test]
fn default_scope_and_true() {
    let dependency: DependencyConfig = serde_json::from_str(
        r#"{"id":"g:a:1","group":"g","artifact":"a","version":"1","path":"a.jar"}"#,
    )
    .unwrap();
    assert_eq!(dependency.scope, "compile");
    assert!(dependency.direct);
}

#[test]
fn incomplete_report_names_an_incomplete_exported_classpath() {
    let mut model: ProjectConfig = serde_json::from_value(serde_json::json!({
        "version": PROJECT_CONFIG_VERSION,
        "modules": [{"id": ":library", "source_roots": []}]
    }))
    .unwrap();
    assert!(model.is_complete());
    assert_eq!(model.incomplete_report(), None);

    model.modules[0].exported_classpath_incomplete = true;
    assert!(!model.is_complete());
    assert_eq!(
        model.incomplete_report().as_deref(),
        Some("  module :library has an incomplete exported classpath")
    );
}

#[test]
fn incomplete_report_preserves_failure_lines_and_download_remedies() {
    let model: ProjectConfig = serde_json::from_value(serde_json::json!({
        "version": PROJECT_CONFIG_VERSION,
        "modules": [],
        "failed_builds": [
            {"path": "nested", "error": "first\nsecond"},
            {"path": ".", "error": "missing", "unresolved_only": true,
             "downloads": [{"kind": "offline", "host": "repo.example",
                 "settings": null, "detail": "artifact missing", "offline": true}]}
        ]
    }))
    .unwrap();
    assert!(!model.is_complete());
    assert_eq!(
        model.incomplete_report().unwrap(),
        concat!(
            "  the build in nested failed:\n    first\n    second\n",
            "  the build in . left dependencies unresolved:\n    missing\n",
            "    download from repo.example not attempted: the build ran offline and the local caches ",
            "lack the artifact; build the project once online with its own build tool, or check ",
            "the build tool's settings: artifact missing"
        )
    );
}

#[test]
fn a_version_one_release_uses_the_last_parseable_release_argument() {
    use vlie_project_model::model_file::read_model_at;
    for (flags, release, source) in [
        (vec!["-release", "17"], Some(17), None),
        (vec!["--release", "11", "--release=17"], Some(17), None),
        (vec!["--release=17", "--release", "21"], None, Some(17)),
        (vec!["--release=17", "--release=bad"], Some(17), None),
        (vec!["--release"], None, Some(17)),
        (vec!["-source", "17"], None, Some(17)),
    ] {
        let json = serde_json::json!({"version": 1, "modules": [
            {"id": "library", "source_roots": [], "compiler": {
                "java_release": 17, "java_compiler_args": flags
            }}
        ]});
        let bytes = serde_json::to_vec(&json).unwrap();
        let config = read_model_at(bytes.as_slice(), None).unwrap();
        let compiler = config.modules[0].compiler.as_ref().unwrap();
        assert_eq!(
            (compiler.java_release, compiler.java_source),
            (release, source),
            "{flags:?}"
        );
    }
}
