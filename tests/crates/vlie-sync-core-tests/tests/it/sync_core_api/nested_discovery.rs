// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use std::path::{Path, PathBuf};
    use vlie_sync_core::config::{CompilationConfig, ModuleConfig, SourceRootConfig};
    use vlie_sync_core::nested::{nested_builds_from, record_nested_failure};
    use vlie_sync_core::{ProjectConfig, SyncError, SyncOptions};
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

    fn nested_build_roots(
        source: &MemoryWorkspaceSource,
        root: &Path,
        outer: &ProjectConfig,
    ) -> Vec<PathBuf> {
        nested_builds_from(source, root, outer)
            .into_iter()
            .map(|build| build.dir)
            .collect()
    }

    #[test]
    fn nested_builds_are_the_ones_the_requirements_name() {
        let r = Path::new("/virtual/build");
        let mut source = MemoryWorkspaceSource::new(r);
        let mut touch = |p: &str| source.file(r.join(p), "");
        touch("pom.xml");
        touch("core/pom.xml");
        touch("plugin/pom.xml");
        touch("plugin/settings.gradle");
        touch("dataflow/settings.gradle");
        touch("standalone/pom.xml");
        touch("docker/files/jdk/pom.xml");
        touch("tools/deep/settings.gradle");
        let mut outer = config("maven");
        outer
            .modules
            .push(module(":core", "core", "core/src/main/java"));
        outer
            .modules
            .push(module(":plugin", "plugin", "plugin/src/main/java"));
        let found: Vec<String> = nested_build_roots(&source, r, &outer)
            .iter()
            .map(|p| {
                p.strip_prefix(r)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(found, ["plugin", "dataflow"]);

        let mut gradle = config("gradle");
        gradle.included_builds = vec!["tools/deep".into()];
        let found: Vec<String> = nested_build_roots(&source, r, &gradle)
            .iter()
            .map(|p| {
                p.strip_prefix(r)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(found, ["tools/deep", "core", "standalone"]);
    }

    /// REQ-9762: a project both tools can build has a `pom.xml` in every
    /// module, which makes no nested Maven build of the ones Gradle builds. A
    /// Gradle project that only groups others doesn't build the Maven one in
    /// its directory.
    #[test]
    fn a_module_gradle_builds_is_no_nested_maven_build() {
        let root = Path::new("/virtual/build");
        let mut source = MemoryWorkspaceSource::new(root);
        for file in [
            "core/pom.xml",
            "lib/pom.xml",
            "lib/build.gradle",
            "docs/pom.xml",
        ] {
            source.file(root.join(file), "<project/>");
        }
        let mut outer = config("gradle");
        outer.modules = vec![
            module(":core", "core", "core/src/main/java"),
            module(":lib", "lib", "lib/src"),
            module(":docs", "docs", "docs/src"),
        ];
        outer.modules[1].source_roots.clear();
        outer.modules[2].source_roots.clear();
        assert_eq!(
            nested_build_roots(&source, root, &outer),
            [root.join("docs")]
        );
    }

    /// REQ-9762: an included build is one build however its path is spelled,
    /// and a path that leads back to the root names no nested one.
    #[test]
    fn an_included_build_is_found_once_by_any_path() {
        let root = Path::new("/virtual/build");
        let mut source = MemoryWorkspaceSource::new(root);
        source.directory(root.join("a"));
        source.file(root.join("logic/pom.xml"), "<project/>");
        let name = root.file_name().unwrap().to_str().unwrap();
        let mut outer = config("gradle");
        outer.included_builds = vec![
            "a/../logic".into(),
            r".\logic".into(),
            root.join("logic").to_str().unwrap().into(),
            "a/..".into(),
            format!("../{name}"),
        ];
        assert_eq!(
            nested_build_roots(&source, root, &outer),
            [root.join("logic")]
        );
    }

    #[test]
    fn sibling_included_build_paths_and_aliases_share_canonical_identity() {
        let project = Path::new("/virtual/project");
        let root = project.join("a");
        let sibling = project.join("b");
        let mut source = MemoryWorkspaceSource::new(project);
        source.file(root.join("settings.gradle"), "");
        source.file(sibling.join("settings.gradle"), "");
        source.directory(sibling.join("child"));
        source.link(root.join("alias"), &sibling);
        source.link(root.join("child-alias"), sibling.join("child"));
        let mut outer = config("gradle");
        outer.included_builds = vec!["child-alias/..".into()];
        assert_eq!(
            nested_build_roots(&source, &root, &outer),
            std::slice::from_ref(&sibling)
        );
        outer.included_builds.extend([
            "alias".into(),
            "../b".into(),
            sibling.to_string_lossy().into_owned(),
        ]);
        let found = nested_builds_from(&source, &root, &outer);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].dir, sibling);
        assert_eq!(found[0].tool, vlie_project_model::BuildSystem::Gradle);
    }

    /// The canonical directory is the identity of a nested build. Two
    /// spellings of the same build must not mount it twice, and a link back
    /// to the outer root is not a nested build at all.
    #[cfg(unix)]
    #[test]
    fn symlink_aliases_do_not_duplicate_nested_builds() {
        let temp = tempfile::tempdir().unwrap();
        let root = vlie_sync_inputs::build_inputs::resolved(temp.path());
        let nested = root.join("logic");
        std::fs::create_dir(&nested).unwrap();
        std::fs::write(nested.join("pom.xml"), "<project/>").unwrap();
        std::os::unix::fs::symlink(&nested, root.join("alias")).unwrap();
        std::os::unix::fs::symlink(&root, root.join("self")).unwrap();
        let mut outer = config("gradle");
        outer.included_builds = vec!["alias".into(), "logic".into(), "self".into()];
        assert_eq!(
            vlie_sync_core::nested::nested_build_roots(&root, &outer),
            std::slice::from_ref(&nested)
        );
        outer.included_builds.clear();
        assert_eq!(
            vlie_sync_core::nested::nested_build_roots(&root, &outer),
            [nested]
        );
    }

    #[test]
    fn a_sibling_maven_reactor_is_a_nested_build() {
        let r = Path::new("/virtual/build");
        let mut source = MemoryWorkspaceSource::new(r);
        let mut write = |p: &str, text: &str| source.file(r.join(p), text);
        let reactor = r#"<project xmlns="http://maven.apache.org/POM/4.0.0">
          <modelVersion>4.0.0</modelVersion>
            <modules><module>lib</module></modules></project>"#;
        let child = r#"<project><parent><groupId>g</groupId><artifactId>p</artifactId></parent>
            <modules><module>lib</module></modules></project>"#;
        write("pom.xml", reactor);
        write("android/pom.xml", reactor);
        write(
            "maven4/pom.xml",
            "<project><subprojects><subproject>a</subproject></subprojects></project>",
        );
        write("aggregator/pom.xml", child);
        write("listed/pom.xml", reactor);
        let mut outer = config("maven");
        outer.modules.push(module(
            ":listed:lib",
            "listed/lib",
            "listed/lib/src/main/java",
        ));
        let found: Vec<String> = nested_build_roots(&source, r, &outer)
            .iter()
            .map(|p| {
                p.strip_prefix(r)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(found, ["android", "maven4"]);
    }

    #[test]
    fn failed_nested_build_marks_outer_compilations_under_its_path_incomplete() {
        let compilation = |name: &str, roots: &[&str]| CompilationConfig {
            name: name.into(),
            source_roots: roots.iter().map(|r| (*r).into()).collect(),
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
        };
        let mut outer = config("gradle");
        let mut plugin = module(":plugin", "nested/plugin", "nested/plugin/src/main/java");
        plugin.compilations = vec![compilation("main", &["nested/plugin/src/main/java"])];
        let mut shared = module(":shared", "shared", "shared/src/main/java");
        shared.compilations = vec![
            compilation("main", &["nested/plugin/extra", "shared/src/main/java"]),
            compilation("test", &["shared/src/test/java"]),
        ];
        let mut core = module(":core", "core", "core/src/main/java");
        core.compilations = vec![compilation("main", &["core/src/main/java"])];
        outer.modules = vec![plugin, shared, core];

        // A Maven model spells its source roots absolute, and one outside the
        // project is no part of the failed build, whatever its path says.
        let mut maven = module(":maven", "maven", "/r/maven/src/main/java");
        maven.compilations = vec![
            compilation("main", &["/r/nested/plugin/shared"]),
            compilation("test", &["/nested/plugin/shared"]),
        ];
        outer.modules.push(maven);

        record_nested_failure(
            &mut outer,
            Path::new("/r"),
            "nested/plugin",
            &SyncError::NoBuild,
            &SyncOptions::new(PathBuf::from("/r")),
        );

        assert!(outer.modules[0].compilations[0].classpath_incomplete);
        assert!(outer.modules[1].compilations[0].classpath_incomplete);
        assert!(!outer.modules[1].compilations[1].classpath_incomplete);
        assert!(!outer.modules[2].compilations[0].classpath_incomplete);
        assert!(outer.modules[3].compilations[0].classpath_incomplete);
        assert!(!outer.modules[3].compilations[1].classpath_incomplete);
    }

    #[test]
    fn nested_discovery_ignores_nonproject_reactors_and_canonical_self_aliases() {
        let root = Path::new("/virtual/build");
        let mut source = MemoryWorkspaceSource::new(root);
        let logic = root.join("logic");
        source.file(
            logic.join("pom.xml"),
            "<project><modules><module>a</module></modules></project>",
        );
        source.file(
            root.join("settings/pom.xml"),
            "<settings><modules><module>a</module></modules></settings>",
        );
        source.special(root.join("special/pom.xml"));
        source.file(
            root.join(".hidden/pom.xml"),
            "<project><modules><module>a</module></modules></project>",
        );
        source.link(root.join("alias"), &logic);
        source.link(root.join("self"), root);
        let model = config("maven");
        assert_eq!(nested_build_roots(&source, root, &model), [logic]);
        assert!(nested_build_roots(&source, root, &config("bazel")).is_empty());
    }
}
