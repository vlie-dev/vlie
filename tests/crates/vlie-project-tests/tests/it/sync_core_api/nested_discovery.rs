// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use std::path::{Path, PathBuf};
    use vlie_sync_core::config::{CompilationConfig, ModuleConfig, SourceRootConfig};
    use vlie_sync_core::nested::{nested_build_roots, record_nested_failure};
    use vlie_sync_core::{ProjectConfig, SyncError, SyncOptions};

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

    #[test]
    fn nested_builds_are_the_ones_the_requirements_name() {
        let tmp = tempfile::TempDir::new().unwrap();
        let canonical = vlie_sync_inputs::build_inputs::resolved(tmp.path());
        let r = canonical.as_path();
        let touch = |p: &str| {
            let path = r.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        };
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
        let found: Vec<String> = nested_build_roots(r, &outer)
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
        let found: Vec<String> = nested_build_roots(r, &gradle)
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
        let tmp = tempfile::TempDir::new().unwrap();
        let root = vlie_sync_inputs::build_inputs::resolved(tmp.path());
        for file in [
            "core/pom.xml",
            "lib/pom.xml",
            "lib/build.gradle",
            "docs/pom.xml",
        ] {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "<project/>").unwrap();
        }
        let mut outer = config("gradle");
        outer.modules = vec![
            module(":core", "core", "core/src/main/java"),
            module(":lib", "lib", "lib/src"),
            module(":docs", "docs", "docs/src"),
        ];
        outer.modules[1].source_roots.clear();
        outer.modules[2].source_roots.clear();
        assert_eq!(nested_build_roots(&root, &outer), [root.join("docs")]);
    }

    /// REQ-9762: an included build is one build however its path is spelled,
    /// and a path that leads back to the root names no nested one.
    #[test]
    fn an_included_build_is_found_once_by_any_path() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = vlie_sync_inputs::build_inputs::resolved(tmp.path());
        std::fs::create_dir_all(root.join("a")).unwrap();
        std::fs::create_dir_all(root.join("logic")).unwrap();
        std::fs::write(root.join("logic/pom.xml"), "<project/>").unwrap();
        let name = root.file_name().unwrap().to_str().unwrap();
        let mut outer = config("gradle");
        outer.included_builds = vec![
            "a/../logic".into(),
            r".\logic".into(),
            root.join("logic").to_str().unwrap().into(),
            "a/..".into(),
            format!("../{name}"),
        ];
        assert_eq!(nested_build_roots(&root, &outer), [root.join("logic")]);
    }

    #[test]
    fn a_sibling_maven_reactor_is_a_nested_build() {
        let tmp = tempfile::TempDir::new().unwrap();
        let canonical = vlie_sync_inputs::build_inputs::resolved(tmp.path());
        let r = canonical.as_path();
        let write = |p: &str, text: &str| {
            let path = r.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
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
        let found: Vec<String> = nested_build_roots(r, &outer)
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
}
