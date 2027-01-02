// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::path::{Path, PathBuf};
    use vlie_sync_core::SyncOptions;
    use vlie_sync_core::config::SourceRootConfig;
    use vlie_sync_maven::compiler::*;
    use vlie_sync_maven::toolchain::{JarArtifact, LocalRepository};

    fn parse_effective_pom_model(
        xml: &str,
        module_root: &Path,
    ) -> Option<(Vec<SourceRootConfig>, Vec<SourceRootConfig>, JavaLevel)> {
        let doc = roxmltree::Document::parse(xml).ok()?;
        parse_project_model(doc.root_element(), module_root)
    }

    #[test]
    fn parses_build_helper_and_compiler_excludes() {
        let xml = r#"<project><build>
            <sourceDirectory>/r/src</sourceDirectory>
            <testSourceDirectory>/r/test</testSourceDirectory>
            <plugins>
              <plugin><artifactId>maven-compiler-plugin</artifactId>
                <configuration><testExcludes><testExclude>**/gwt/**</testExclude>
                  </testExcludes></configuration>
                <executions>
                  <execution><id>default-compile</id><goals><goal>compile</goal></goals>
                    <configuration><excludes><exclude>module-info.java</exclude></excludes>
                      </configuration></execution>
                  <execution><id>default-testCompile</id><goals><goal>testCompile</goal>
                    </goals></execution>
                </executions>
              </plugin>
              <plugin><artifactId>build-helper-maven-plugin</artifactId><executions>
                <execution><goals><goal>add-test-source</goal></goals>
                  <configuration><sources><source>benchmark</source>
                    <source>target/gen</source></sources></configuration>
                    </execution>
              </executions></plugin>
            </plugins>
          </build></project>"#;
        let (main, test, _) = parse_effective_pom_model(xml, Path::new("/r")).unwrap();
        assert_eq!(main[0].excludes, ["module-info.java"]);
        assert_eq!(test[0].excludes, ["**/gwt/**"]);
        assert!(
            test.iter()
                .any(|r| r.path == "/r/benchmark" && !r.generated)
        );
        assert!(
            test.iter()
                .any(|r| r.path == "/r/target/gen" && r.generated)
        );
    }

    #[test]
    fn a_kotlin_module_records_its_kotlin_roots() {
        let tmp = tempfile::TempDir::new().unwrap();
        let module = tmp.path();
        std::fs::create_dir_all(module.join("src/main/kotlin")).unwrap();
        std::fs::create_dir_all(module.join("src/test/kotlin")).unwrap();
        let xml = format!(
            r#"<project><build>
                <sourceDirectory>{0}/src/main/java</sourceDirectory>
                <plugins><plugin><artifactId>kotlin-maven-plugin</artifactId>
                  <executions>
                    <execution><goals><goal>compile</goal></goals></execution>
                    <execution><goals><goal>test-compile</goal></goals></execution>
                  </executions>
                </plugin></plugins>
              </build></project>"#,
            module.display()
        );
        let (main, test, _) = parse_effective_pom_model(&xml, module).unwrap();
        assert_eq!(
            main.iter()
                .filter(|r| r.language.as_deref() == Some("kotlin"))
                .count(),
            1
        );
        assert_eq!(test.len(), 1);
        assert_eq!(test[0].language.as_deref(), Some("kotlin"));
    }

    #[test]
    fn kotlin_test_kapt_roots_belong_to_test_compilation() {
        let tmp = tempfile::TempDir::new().unwrap();
        let module = tmp.path();
        for dir in [
            "src/main/java",
            "src/main/kotlin",
            "src/test/java",
            "src/test/kotlin",
            "src/test/extra-kotlin",
            "target/generated-test-sources/kapt/test",
        ] {
            std::fs::create_dir_all(module.join(dir)).unwrap();
        }
        let xml = format!(
            r#"<project><build>
                <directory>{0}/target</directory>
                <sourceDirectory>{0}/src/main/java</sourceDirectory>
                <testSourceDirectory>{0}/src/test/java</testSourceDirectory>
                <plugins>
                  <plugin><artifactId>maven-compiler-plugin</artifactId><executions>
                    <execution><id>default-compile</id><goals><goal>compile</goal></goals></execution>
                    <execution><id>default-testCompile</id><goals><goal>testCompile</goal></goals></execution>
                  </executions></plugin>
                  <plugin><artifactId>kotlin-maven-plugin</artifactId><executions>
                    <execution><id>kapt</id><goals><goal>kapt</goal></goals>
                      <configuration><sourceDirs>
                        <sourceDir>{0}/src/main/kotlin</sourceDir>
                        <sourceDir>{0}/src/main/java</sourceDir>
                      </sourceDirs></configuration>
                    </execution>
                    <execution><id>compile</id><goals><goal>compile</goal></goals>
                      <configuration><sourceDirs>
                        <sourceDir>{0}/src/main/kotlin</sourceDir>
                        <sourceDir>{0}/src/main/java</sourceDir>
                      </sourceDirs></configuration>
                    </execution>
                    <execution><id>test-kapt</id><goals><goal>test-kapt</goal></goals>
                      <configuration><sourceDirs>
                        <sourceDir>{0}/src/test/kotlin</sourceDir>
                        <sourceDir>{0}/src/test/java</sourceDir>
                        <sourceDir>{0}/src/test/extra-kotlin</sourceDir>
                        <sourceDir>{0}/target/generated-test-sources/kapt/test</sourceDir>
                      </sourceDirs></configuration>
                    </execution>
                    <execution><id>test-compile</id><goals><goal>test-compile</goal></goals>
                      <configuration><sourceDirs>
                        <sourceDir>{0}/src/test/kotlin</sourceDir>
                        <sourceDir>{0}/src/test/java</sourceDir>
                      </sourceDirs></configuration>
                    </execution>
                  </executions></plugin>
                </plugins>
              </build></project>"#,
            module.display()
        );
        let (main, test, _) = parse_effective_pom_model(&xml, module).unwrap();
        let path_of = |rel: &str| {
            normalize_pom_path(&module.join(rel).to_string_lossy())
                .to_string_lossy()
                .into_owned()
        };
        for forbidden in [
            "src/test/java",
            "src/test/kotlin",
            "src/test/extra-kotlin",
            "target/generated-test-sources/kapt/test",
        ] {
            let expected = path_of(forbidden);
            assert!(
                !main.iter().any(|r| r.path == expected),
                "test-kapt root {forbidden} leaked into main_roots: {main:?}"
            );
        }
        assert!(
            main.iter().any(
                |r| r.path == path_of("src/main/java") && r.language.as_deref() == Some("java")
            )
        );
        assert!(main.iter().any(|r| {
            r.path == path_of("src/main/kotlin") && r.language.as_deref() == Some("kotlin")
        }));
        for expected_test in [
            "src/test/java",
            "src/test/kotlin",
            "src/test/extra-kotlin",
            "target/generated-test-sources/kapt/test",
        ] {
            let expected = path_of(expected_test);
            assert!(
                test.iter().any(|r| r.path == expected && r.kind == "test"),
                "expected test root {expected_test} in test_roots: {test:?}"
            );
        }
    }

    #[test]
    fn kotlin_execution_roles_classify_siblings_generated_and_explicit_main_roots() {
        let tmp = tempfile::TempDir::new().unwrap();
        let module = tmp.path();
        for dir in [
            "src/main/java",
            "src/main/kotlin",
            "src/shared/kotlin",
            "src/both/kotlin",
            "src/test/java",
            "src/test/kotlin",
            "src/test/js-kotlin",
            "src/script-only",
            "src/no-goals",
            "target/generated-sources/kapt/main",
            "target/generated-test-sources/kapt/test",
        ] {
            std::fs::create_dir_all(module.join(dir)).unwrap();
        }
        let xml = format!(
            r#"<project><build>
                <directory>{0}/target</directory>
                <sourceDirectory>{0}/src/main/java</sourceDirectory>
                <testSourceDirectory>{0}/src/test/java</testSourceDirectory>
                <plugins>
                  <plugin><artifactId>maven-compiler-plugin</artifactId><executions>
                    <execution><id>default-compile</id><goals><goal>compile</goal></goals></execution>
                    <execution><id>default-testCompile</id><goals><goal>testCompile</goal></goals></execution>
                  </executions></plugin>
                  <plugin><artifactId>kotlin-maven-plugin</artifactId><executions>
                    <execution><id>compile</id><goals><goal>compile</goal></goals>
                      <configuration><sourceDirs>
                        <sourceDir>{0}/src/main/kotlin</sourceDir>
                        <sourceDir>{0}/src/shared/kotlin</sourceDir>
                        <sourceDir>{0}/src/test/kotlin</sourceDir>
                        <sourceDir>{0}/target/generated-sources/kapt/main</sourceDir>
                      </sourceDirs></configuration>
                    </execution>
                    <execution><id>both</id><goals><goal>compile</goal><goal>test-compile</goal></goals>
                      <configuration><sourceDirs>
                        <sourceDir>{0}/src/both/kotlin</sourceDir>
                      </sourceDirs></configuration>
                    </execution>
                    <execution><id>test-js</id><goals><goal>test-js</goal></goals>
                      <configuration><sourceDirs>
                        <sourceDir>{0}/src/test/js-kotlin</sourceDir>
                        <sourceDir>{0}/target/generated-test-sources/kapt/test</sourceDir>
                      </sourceDirs></configuration>
                    </execution>
                    <execution><id>script</id><goals><goal>script</goal></goals>
                      <configuration><sourceDirs>
                        <sourceDir>{0}/src/script-only</sourceDir>
                      </sourceDirs></configuration>
                    </execution>
                    <execution><id>test-compile</id><phase>compile</phase>
                      <configuration><sourceDirs>
                        <sourceDir>{0}/src/no-goals</sourceDir>
                      </sourceDirs></configuration>
                    </execution>
                    <execution><id>test-compile</id><goals><goal>test-compile</goal></goals>
                      <configuration><sourceDirs>
                        <sourceDir>{0}/src/test/kotlin</sourceDir>
                      </sourceDirs></configuration>
                    </execution>
                  </executions></plugin>
                </plugins>
              </build></project>"#,
            module.display()
        );
        let (main, test, _) = parse_effective_pom_model(&xml, module).unwrap();
        let path_of = |rel: &str| {
            normalize_pom_path(&module.join(rel).to_string_lossy())
                .to_string_lossy()
                .into_owned()
        };

        // Utility `script`, goal-less executions, and sibling `test-js` never leak into main.
        for forbidden in [
            "src/test/js-kotlin",
            "src/script-only",
            "src/no-goals",
            "target/generated-test-sources/kapt/test",
        ] {
            let expected = path_of(forbidden);
            assert!(
                !main.iter().any(|r| r.path == expected),
                "{forbidden} must not enter main_roots: {main:?}"
            );
        }
        for forbidden_test in ["src/script-only", "src/no-goals"] {
            let expected = path_of(forbidden_test);
            assert!(
                !test.iter().any(|r| r.path == expected),
                "{forbidden_test} must not enter test_roots: {test:?}"
            );
        }

        // Explicit main custom, generated, and explicitly-compiled test roots stay in main.
        assert!(main.iter().any(|r| {
            r.path == path_of("src/shared/kotlin")
                && r.language.as_deref() == Some("kotlin")
                && !r.generated
        }));
        assert!(main.iter().any(|r| {
            r.path == path_of("src/test/kotlin")
                && r.kind == "source"
                && r.language.as_deref() == Some("kotlin")
                && !r.generated
        }));
        assert!(main.iter().any(|r| {
            r.path == path_of("target/generated-sources/kapt/main")
                && r.language.as_deref() == Some("kotlin")
                && r.generated
        }));

        // Dual-goal execution (`compile` + `test-compile`) contributes to both main and test.
        assert!(main.iter().any(|r| {
            r.path == path_of("src/both/kotlin")
                && r.kind == "source"
                && r.language.as_deref() == Some("kotlin")
        }));
        assert!(test.iter().any(|r| {
            r.path == path_of("src/both/kotlin")
                && r.kind == "test"
                && r.language.as_deref() == Some("kotlin")
        }));

        // Sibling `test-js` and generated test roots land in test with accurate `generated` flags.
        assert!(test.iter().any(|r| {
            r.path == path_of("src/test/kotlin")
                && r.kind == "test"
                && r.language.as_deref() == Some("kotlin")
                && !r.generated
        }));
        assert!(test.iter().any(|r| {
            r.path == path_of("src/test/js-kotlin")
                && r.kind == "test"
                && r.language.as_deref() == Some("kotlin")
                && !r.generated
        }));
        assert!(test.iter().any(|r| {
            r.path == path_of("target/generated-test-sources/kapt/test")
                && r.kind == "test"
                && r.language.as_deref() == Some("kotlin")
                && r.generated
        }));
    }

    #[test]
    fn kotlin_kapt_source_dirs_preserve_default_roots_when_compile_omits_them() {
        let tmp = tempfile::TempDir::new().unwrap();
        let module = tmp.path();
        for dir in [
            "src/main/java",
            "src/main/kotlin",
            "src/test/java",
            "src/test/kotlin",
        ] {
            std::fs::create_dir_all(module.join(dir)).unwrap();
        }
        let xml = format!(
            r#"<project><build>
                <directory>{0}/target</directory>
                <sourceDirectory>{0}/src/main/java</sourceDirectory>
                <testSourceDirectory>{0}/src/test/java</testSourceDirectory>
                <plugins>
                  <plugin><artifactId>maven-compiler-plugin</artifactId><executions>
                    <execution><id>default-compile</id><goals><goal>compile</goal></goals></execution>
                    <execution><id>default-testCompile</id><goals><goal>testCompile</goal></goals></execution>
                  </executions></plugin>
                  <plugin><artifactId>kotlin-maven-plugin</artifactId><executions>
                    <execution><id>kapt</id><goals><goal>kapt</goal></goals>
                      <configuration><sourceDirs>
                        <sourceDir>{0}/src/main/java</sourceDir>
                      </sourceDirs></configuration>
                    </execution>
                    <execution><id>compile</id><goals><goal>compile</goal></goals></execution>
                    <execution><id>test-kapt</id><goals><goal>test-kapt</goal></goals>
                      <configuration><sourceDirs>
                        <sourceDir>{0}/src/test/java</sourceDir>
                      </sourceDirs></configuration>
                    </execution>
                    <execution><id>test-compile</id><goals><goal>test-compile</goal></goals></execution>
                  </executions></plugin>
                </plugins>
              </build></project>"#,
            module.display()
        );
        let (main, test, _) = parse_effective_pom_model(&xml, module).unwrap();
        let path_of = |rel: &str| {
            normalize_pom_path(&module.join(rel).to_string_lossy())
                .to_string_lossy()
                .into_owned()
        };
        assert!(
            main.iter().any(|r| {
                r.path == path_of("src/main/kotlin")
                    && r.kind == "source"
                    && r.language.as_deref() == Some("kotlin")
            }),
            "compile without sourceDirs must keep default src/main/kotlin: {main:?}"
        );
        assert!(
            !main.iter().any(|r| r.path == path_of("src/test/kotlin") || r.path == path_of("src/test/java")),
            "test-kapt roots must not leak into main_roots: {main:?}"
        );
        assert!(
            test.iter().any(|r| {
                r.path == path_of("src/test/kotlin")
                    && r.kind == "test"
                    && r.language.as_deref() == Some("kotlin")
            }),
            "test-compile without sourceDirs must keep default src/test/kotlin: {test:?}"
        );
    }

    #[test]
    fn annotation_processor_paths_resolve_in_the_synced_local_repository() {
        let repository_dir = PathBuf::from("/custom/maven-repo");
        let found = std::cell::OnceCell::new();
        found
            .set(vlie_sync_maven::toolchain::RepositoryLocation::Evaluated(
                repository_dir.clone(),
            ))
            .unwrap();
        let options = SyncOptions::new(PathBuf::from("/project"));
        let process = vlie_test_mocks::MockProcessRunner::new();
        let runner = vlie_sync_maven::runner::MavenRunner::new(
            Path::new("mvn"),
            Path::new("/project"),
            &options,
            &process,
            None,
        );
        let repository = LocalRepository {
            runner,
            path: &found,
        };
        let level = JavaLevel {
            args: vec!["-processorpath".into(), "/own/classes".into()],
            options: vec!["-proc:full".into()],
            processor_path: vec![JarArtifact {
                group: "org.example".into(),
                artifact: "proc".into(),
                version: "1.0".into(),
                classifier: None,
            }],
            ..JavaLevel::default()
        };
        let expected = repository_dir
            .join("org/example/proc/1.0/proc-1.0.jar")
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            level.javac_args(&repository),
            [
                "-proc:full".to_string(),
                "-processorpath".to_string(),
                expected,
                "-processorpath".to_string(),
                "/own/classes".to_string(),
            ]
        );
    }

    #[test]
    fn normalize_pom_path_strips_windows_verbatim_prefixes() {
        assert_eq!(
            normalize_pom_path(r"\\?\C:\Users\dev\workspace\src\main\java"),
            PathBuf::from("C:/Users/dev/workspace/src/main/java")
        );
        let unc = normalize_pom_path(r"\\?\UNC\server\share\workspace\src\main\java");
        assert!(!unc.to_string_lossy().contains('?'), "{unc:?}");
        assert!(
            unc.to_string_lossy()
                .replace('\\', "/")
                .ends_with("/server/share/workspace/src/main/java"),
            "{unc:?}"
        );
        // Leading `..` pairs must stay intact and root `..` must collapse cleanly.
        assert_eq!(normalize_pom_path("../../a/b"), PathBuf::from("../../a/b"));
        assert_eq!(normalize_pom_path("/../a/b"), PathBuf::from("/a/b"));
    }

    #[test]
    fn bound_goals_ignores_phase_none_and_configuration_goal_tags() {
        let xml = r#"<project><build><plugins><plugin>
          <artifactId>maven-compiler-plugin</artifactId>
          <executions>
            <execution>
              <id>default-compile</id>
              <phase>none</phase>
              <goals><goal>compile</goal></goals>
            </execution>
            <execution>
              <id>active</id>
              <goals><goal>testCompile</goal></goals>
              <configuration><goal>compile</goal></configuration>
            </execution>
          </executions>
        </plugin></plugins></build></project>"#;
        let doc = roxmltree::Document::parse(xml).unwrap();
        let build = doc
            .root_element()
            .children()
            .find(|n| n.has_tag_name("build"))
            .unwrap();
        assert_eq!(bound_goals(build), vec!["testCompile"]);
    }
}

#[test]
fn maven_unit_build_helper_ignores_disabled_and_non_source_executions() {
    use std::path::Path;
    use vlie_sync_maven::compiler::parse_project_model;

    let document = roxmltree::Document::parse(r#"<project><build>
      <sourceDirectory>src/main/java</sourceDirectory><testSourceDirectory>src/test/java</testSourceDirectory>
      <plugins><plugin><artifactId>maven-compiler-plugin</artifactId><executions>
        <execution><goals><goal>compile</goal><goal>testCompile</goal></goals></execution>
      </executions></plugin>
      <plugin><artifactId>build-helper-maven-plugin</artifactId><executions>
        <execution><phase>none</phase><goals><goal>add-source</goal></goals>
          <configuration><sources><source>disabled</source></sources></configuration></execution>
        <execution><goals><goal>reserve-network-port</goal></goals>
          <configuration><sources><source>unrelated</source></sources></configuration></execution>
        <execution><goals><goal>add-source</goal><goal>add-test-source</goal></goals>
          <configuration><sources><source>shared</source></sources></configuration></execution>
      </executions></plugin></plugins></build></project>"#).unwrap();
    let (main, test, _) =
        parse_project_model(document.root_element(), Path::new("module")).unwrap();
    let main_paths: Vec<_> = main.iter().map(|root| Path::new(&root.path)).collect();
    let test_paths: Vec<_> = test.iter().map(|root| Path::new(&root.path)).collect();
    assert_eq!(
        main_paths,
        [Path::new("src/main/java"), Path::new("module/shared")]
    );
    assert_eq!(
        test_paths,
        [Path::new("src/test/java"), Path::new("module/shared")]
    );
}
