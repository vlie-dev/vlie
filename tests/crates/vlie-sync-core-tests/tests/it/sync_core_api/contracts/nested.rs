// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::path::Path;
    use vlie_project_model::wrapper::BuildSystem;
    use vlie_sync_core::config::{CompilationConfig, ModuleConfig, SourceRootConfig};
    use vlie_sync_core::nested::paths::normalize_rel_path;
    use vlie_sync_core::{
        ProjectConfig,
        nested::{nested_builds_from, referenced_unpackaged_modules_from},
    };
    use vlie_test_mocks::MemoryWorkspaceSource;

    fn config(build_system: &str) -> ProjectConfig {
        ProjectConfig {
            model_features: 0,
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            build_files: None,
            version: 2,
            synced_at: None,
            build_system: Some(build_system.to_string()),
            modules: Vec::new(),
            jar_pool: Vec::new(),
            working_set: Vec::new(),
        }
    }

    fn module(id: &str, path: &str, root: &str) -> ModuleConfig {
        ModuleConfig {
            id: id.to_string(),
            display_name: None,
            path: Some(path.to_string()),
            source_roots: vec![SourceRootConfig {
                path: root.to_string(),
                kind: "source".to_string(),
                language: Some("java".to_string()),
                generated: false,
                package_prefix: None,
                excludes: Vec::new(),
            }],
            dependencies: Vec::new(),
            dependency_refs: Vec::new(),
            module_deps: Vec::new(),
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
            compiler: None,
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
        }
    }

    /// REQ-9762: an included directory is a Gradle build whatever it holds,
    /// so one without a settings file isn't left out, and one that has only a
    /// `pom.xml` beside its build script isn't taken for a Maven build.
    #[test]
    fn an_included_directory_is_a_gradle_build_without_a_settings_file() {
        let root = Path::new("/virtual/build");
        let mut source = MemoryWorkspaceSource::new(root);
        source.file(root.join("logic/build.gradle"), "");
        source.file(root.join("logic/pom.xml"), "<project/>");
        let mut outer = config("gradle");
        outer.included_builds = vec!["logic".into(), "gone".into()];
        let found = nested_builds_from(&source, root, &outer);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].dir, root.join("logic"));
        assert_eq!(found[0].tool, BuildSystem::Gradle);
    }

    #[test]
    fn the_script_walk_skips_package_directories_and_finds_unpackaged_outer_jars() {
        let root = Path::new("/virtual/build");
        let mut source = MemoryWorkspaceSource::new(root);
        let nested_dir = root.join("tools/plugin");
        source.file(
            nested_dir.join("node_modules/pkg/build.gradle"),
            "../../../other/target/x.jar",
        );
        source.file(
            nested_dir.join("build.gradle.kts"),
            format!("files(\"{}/built/target/b.jar\")", root.display()),
        );
        let mut outer = config("maven");
        let mut built = module(":built", "built", "built/src/main/java");
        built.compilations = vec![CompilationConfig {
            name: "main".into(),
            source_roots: vec!["built/src/main/java".into()],
            scopes: Vec::new(),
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
        }];
        outer.modules.push(built);
        outer
            .modules
            .push(module(":other", "other", "other/src/main/java"));
        assert_eq!(
            referenced_unpackaged_modules_from(&source, root, &outer, &nested_dir),
            ["built"]
        );
    }

    #[test]
    fn normalize_rel_path_collapses_dots_but_keeps_leading_parents() {
        assert_eq!(normalize_rel_path("a/./b/../c"), "a/c");
        assert_eq!(normalize_rel_path("../../x/src"), "../../x/src");
        assert_eq!(normalize_rel_path("lint/../core/"), "core");
        assert_eq!(normalize_rel_path(""), "");
    }

    #[test]
    fn only_a_regular_binary_jar_satisfies_a_referenced_maven_output_directory() {
        let root = Path::new("/virtual/build");
        let nested = root.join("tools/plugin");
        let mut source = MemoryWorkspaceSource::new(root);
        let mut outer = config("maven");
        let mut built = module(":built", "built", "built/src/main/java");
        let mut compilation = built.effective_compilations().remove(0);
        compilation.java_output = Some("built/output/classes".into());
        built.compilations = vec![compilation];
        outer.modules.push(built);
        outer
            .modules
            .push(module(":ignored", "ignored", "ignored/src"));
        source.file(
            nested.join("build.gradle"),
            "files('../../built/output/library.jar')",
        );
        source.file(
            root.join("outside.gradle"),
            "files('../../ignored/target/library.jar')",
        );
        source.link(nested.join("linked.gradle"), root.join("outside.gradle"));
        source.directory(root.join("built/output/library.jar"));
        source.file(root.join("built/output/library-sources.jar"), "source");
        source.file(root.join("built/output/library-javadoc.jar"), "doc");
        source.special(root.join("built/output/special.jar"));
        source.link(
            root.join("built/output/broken.jar"),
            root.join("missing.jar"),
        );
        assert_eq!(
            referenced_unpackaged_modules_from(&source, root, &outer, &nested),
            ["built"]
        );
        source.file(root.join("built/output/actual.jar"), "jar");
        assert!(referenced_unpackaged_modules_from(&source, root, &outer, &nested).is_empty());
    }
}
