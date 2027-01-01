// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_sync_maven::generated::*;
    use std::path::{Path, PathBuf};

    #[test]
    fn lifecycle_outputs_keep_compilation_ownership_when_unavailable() {
        let tmp = tempfile::TempDir::new().unwrap();
        let module = tmp.path();
        let target = module.join("target");
        std::fs::create_dir_all(module.join("src/main/proto")).unwrap();
        std::fs::write(module.join("src/main/proto/message.proto"), "").unwrap();
        std::fs::create_dir_all(module.join("src/test/groovy")).unwrap();
        std::fs::write(module.join("src/test/groovy/Spec.groovy"), "class Spec {}").unwrap();
        let xml = r#"<build><plugins>
            <plugin><artifactId>protobuf-maven-plugin</artifactId>
              <executions>
                <execution><goals><goal>compile</goal></goals></execution>
                <execution><goals><goal>compile-custom</goal></goals>
                  <configuration><pluginId>grpc-java</pluginId>
                    <outputBaseDirectory>target/custom</outputBaseDirectory>
                  </configuration></execution>
                <execution><goals><goal>test-compile</goal></goals></execution>
              </executions></plugin>
            <plugin><artifactId>kotlin-maven-plugin</artifactId>
              <executions><execution><goals><goal>test-kapt</goal></goals></execution>
              </executions></plugin>
            <plugin><artifactId>gmavenplus-plugin</artifactId>
              <executions>
                <execution><goals><goal>generateTestStubs</goal></goals></execution>
                <execution><phase>none</phase><goals><goal>generateStubs</goal></goals></execution>
              </executions></plugin>
          </plugins></build>"#;
        let doc = roxmltree::Document::parse(xml).unwrap();
        let outputs = lifecycle_generated_dirs(doc.root_element(), module, &target);
        assert!(missing_generated_sources(&outputs, &[], "source"));
        assert!(missing_generated_sources(&outputs, &[], "test"));

        for path in ["generated-sources/protobuf/java", "custom/grpc-java"] {
            std::fs::create_dir_all(target.join(path)).unwrap();
        }
        assert!(!missing_generated_sources(&outputs, &[], "source"));
        assert!(missing_generated_sources(&outputs, &[], "test"));
        for path in [
            "generated-sources/kapt/test",
            "generated-sources/kaptKotlin/test",
        ] {
            std::fs::create_dir_all(target.join(path)).unwrap();
            assert!(
                outputs
                    .iter()
                    .any(|output| { output.path == target.join(path) && output.kind == "test" })
            );
        }
        // Missing Groovy test stubs still make the test compilation incomplete.
        assert!(missing_generated_sources(&outputs, &[], "test"));
        std::fs::create_dir_all(target.join("generated-sources/groovy-stubs/test")).unwrap();
        // Neither the disabled main stub generator nor the protobuf test goal
        // without input schemas requires an output directory.
        assert!(!missing_generated_sources(&outputs, &[], "source"));
        assert!(!missing_generated_sources(&outputs, &[], "test"));
    }

    #[test]
    fn groovy_generation_requires_selected_inputs_and_enabled_test_stubs() {
        let tmp = tempfile::TempDir::new().unwrap();
        let module = tmp.path();
        let target = module.join("target");
        let xml = r#"<build><plugins><plugin><artifactId>gmavenplus-plugin</artifactId>
            <configuration><sources><fileset><directory>custom/main</directory>
              <includes><include>**/*.groovy</include></includes>
              <excludes><exclude>**/Ignored.groovy</exclude></excludes>
            </fileset></sources></configuration><executions>
            <execution><goals><goal>generateStubs</goal></goals></execution>
            <execution><goals><goal>generateTestStubs</goal></goals>
              <configuration><skipTests>true</skipTests></configuration></execution>
            </executions></plugin></plugins></build>"#;
        let doc = roxmltree::Document::parse(xml).unwrap();
        let outputs = || lifecycle_generated_dirs(doc.root_element(), module, &target);
        assert!(!missing_generated_sources(&outputs(), &[], "source"));
        assert!(!missing_generated_sources(&outputs(), &[], "test"));
        std::fs::create_dir_all(module.join("custom/main")).unwrap();
        std::fs::write(module.join("custom/main/Ignored.groovy"), "").unwrap();
        assert!(!missing_generated_sources(&outputs(), &[], "source"));
        std::fs::write(module.join("custom/main/Included.groovy"), "").unwrap();
        assert!(missing_generated_sources(&outputs(), &[], "source"));
        std::fs::create_dir_all(module.join("src/test/groovy")).unwrap();
        std::fs::write(module.join("src/test/groovy/Spec.groovy"), "").unwrap();
        assert!(!missing_generated_sources(&outputs(), &[], "test"));
        let enabled = xml.replace(
            "<skipTests>true</skipTests>",
            "<skipTests>false</skipTests>",
        );
        let enabled = roxmltree::Document::parse(&enabled).unwrap();
        let outputs = lifecycle_generated_dirs(enabled.root_element(), module, &target);
        assert!(missing_generated_sources(&outputs, &[], "test"));
    }

    #[test]
    fn generated_directories_are_roots() {
        let tmp = tempfile::TempDir::new().unwrap();
        let target = tmp.path().canonicalize().unwrap().join("target");
        let parser = target.join("generated-sources/javacc/p");
        std::fs::create_dir_all(&parser).unwrap();
        std::fs::write(parser.join("P.java"), "").unwrap();
        std::fs::create_dir_all(target.join("generated-sources/empty")).unwrap();
        let roots = generated_roots(&target, &[]);
        assert_eq!(roots.len(), 1);
        assert!(roots[0].generated);
    }

    #[test]
    fn fallback_respects_nested_declared_generated_roots() {
        let tmp = tempfile::TempDir::new().unwrap();
        let target = tmp.path().canonicalize().unwrap().join("target");
        let main = target.join("generated-sources/shared/main");
        let test = target.join("generated-sources/shared/test");
        for dir in [&main, &test] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("Generated.java"), "").unwrap();
        }
        let known = [test.as_path()];
        let roots = generated_roots(&target, &known);
        assert_eq!(roots.len(), 1);
        assert_eq!(Path::new(&roots[0].path), main);
        assert_eq!(roots[0].kind, "source");

        let shared = main.parent().unwrap();
        std::fs::write(shared.join("Direct.java"), "").unwrap();
        let roots = generated_roots(&target, &known);
        assert_eq!(roots.len(), 2);
        let direct = roots.iter().find(|r| Path::new(&r.path) == shared).unwrap();
        assert!(!direct.excludes_path(Path::new("Direct.java")));
        assert!(direct.excludes_path(Path::new("test/Generated.java")));
    }

    #[cfg(unix)]
    #[test]
    fn fallback_respects_declared_roots_through_build_directory_aliases() {
        let tmp = tempfile::TempDir::new().unwrap();
        let target = tmp.path().canonicalize().unwrap().join("output");
        let alias = tmp.path().join("target");
        let main = target.join("generated-sources/shared/main");
        let test = target.join("generated-sources/shared/test");
        for dir in [&main, &test] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("Generated.java"), "").unwrap();
        }
        std::os::unix::fs::symlink(&target, &alias).unwrap();
        let declared = alias.join("generated-sources/shared/test");
        let known = [declared.as_path()];
        for build_dir in [&target, &alias] {
            let roots = generated_roots(build_dir, &known);
            assert_eq!(roots.len(), 1);
            assert_eq!(Path::new(&roots[0].path), main);
            assert_eq!(roots[0].kind, "source");
        }
    }

    #[test]
    fn groovy_registration_goals_use_nonblank_output_configuration() {
        let xml = r#"<build><plugins><plugin>
          <artifactId>gmavenplus-plugin</artifactId>
          <configuration>
            <stubsOutputDirectory>target/configured/main</stubsOutputDirectory>
            <testStubsOutputDirectory>   </testStubsOutputDirectory>
          </configuration>
          <executions>
            <execution><goals><goal>addStubSources</goal></goals>
              <configuration><stubsOutputDirectory>  </stubsOutputDirectory></configuration>
            </execution>
            <execution><goals><goal>addTestStubSources</goal></goals></execution>
          </executions>
        </plugin></plugins></build>"#;
        let doc = roxmltree::Document::parse(xml).unwrap();
        let roots: Vec<_> =
            lifecycle_generated_dirs(doc.root_element(), Path::new("/m"), Path::new("/m/target"))
                .into_iter()
                .map(|output| (output.path, output.kind))
                .collect();
        assert_eq!(
            roots,
            [
                (PathBuf::from("/m/target/configured/main"), "source"),
                (
                    PathBuf::from("/m/target/generated-sources/groovy-stubs/test"),
                    "test"
                ),
            ]
        );
    }

    #[test]
    fn groovy_generation_uses_execution_and_plugin_output_directories() {
        let xml = r#"<build><plugins><plugin>
          <artifactId>gmavenplus-plugin</artifactId>
          <configuration>
            <stubsOutputDirectory>target/custom/main</stubsOutputDirectory>
          </configuration>
          <executions>
            <execution><goals><goal>generateStubs</goal></goals></execution>
            <execution><goals><goal>generateTestStubs</goal></goals>
              <configuration>
                <testStubsOutputDirectory>target/custom/test</testStubsOutputDirectory>
              </configuration>
            </execution>
            <execution><goals><goal>compileTests</goal></goals></execution>
          </executions>
        </plugin></plugins></build>"#;
        let doc = roxmltree::Document::parse(xml).unwrap();
        let roots: Vec<_> =
            lifecycle_generated_dirs(doc.root_element(), Path::new("/m"), Path::new("/m/target"))
                .into_iter()
                .map(|output| (output.path, output.kind))
                .collect();
        assert_eq!(
            roots,
            [
                (PathBuf::from("/m/target/custom/main"), "source"),
                (PathBuf::from("/m/target/custom/test"), "test")
            ]
        );
    }
}
