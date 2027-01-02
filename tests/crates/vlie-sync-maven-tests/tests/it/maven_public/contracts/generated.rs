// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::path::{Path, PathBuf};
    use vlie_sync_maven::generated::*;
    use vlie_test_mocks::MemoryWorkspaceSource;

    #[test]
    fn lifecycle_outputs_keep_compilation_ownership_when_unavailable() {
        let module = Path::new("/m");
        let target = module.join("target");
        let mut source = MemoryWorkspaceSource::new(module);
        source.file(module.join("src/main/proto/message.proto"), "");
        source.file(module.join("src/test/groovy/Spec.groovy"), "class Spec {}");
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
        let outputs = lifecycle_generated_dirs(doc.root_element(), module, &target, &source);
        assert!(missing_generated_sources(&outputs, &[], "source", &source));
        assert!(missing_generated_sources(&outputs, &[], "test", &source));

        for path in ["generated-sources/protobuf/java", "custom/grpc-java"] {
            source.directory(target.join(path));
        }
        assert!(!missing_generated_sources(&outputs, &[], "source", &source));
        assert!(missing_generated_sources(&outputs, &[], "test", &source));
        for path in [
            "generated-sources/kapt/test",
            "generated-sources/kaptKotlin/test",
        ] {
            source.directory(target.join(path));
            assert!(
                outputs
                    .iter()
                    .any(|output| { output.path == target.join(path) && output.kind == "test" })
            );
        }
        // Missing Groovy test stubs still make the test compilation incomplete.
        assert!(missing_generated_sources(&outputs, &[], "test", &source));
        source.directory(target.join("generated-sources/groovy-stubs/test"));
        // Neither the disabled main stub generator nor the protobuf test goal
        // without input schemas requires an output directory.
        assert!(!missing_generated_sources(&outputs, &[], "source", &source));
        assert!(!missing_generated_sources(&outputs, &[], "test", &source));
    }

    #[test]
    fn groovy_generation_requires_selected_inputs_and_enabled_test_stubs() {
        let module = Path::new("/m");
        let target = module.join("target");
        let mut source = MemoryWorkspaceSource::new(module);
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
        let outputs = |source: &MemoryWorkspaceSource| {
            lifecycle_generated_dirs(doc.root_element(), module, &target, source)
        };
        assert!(!missing_generated_sources(
            &outputs(&source),
            &[],
            "source",
            &source
        ));
        assert!(!missing_generated_sources(
            &outputs(&source),
            &[],
            "test",
            &source
        ));
        source.file(module.join("custom/main/Ignored.groovy"), "");
        assert!(!missing_generated_sources(
            &outputs(&source),
            &[],
            "source",
            &source
        ));
        source.file(module.join("custom/main/Included.groovy"), "");
        assert!(missing_generated_sources(
            &outputs(&source),
            &[],
            "source",
            &source
        ));
        source.file(module.join("src/test/groovy/Spec.groovy"), "");
        assert!(!missing_generated_sources(
            &outputs(&source),
            &[],
            "test",
            &source
        ));
        let enabled = xml.replace(
            "<skipTests>true</skipTests>",
            "<skipTests>false</skipTests>",
        );
        let enabled = roxmltree::Document::parse(&enabled).unwrap();
        let outputs = lifecycle_generated_dirs(enabled.root_element(), module, &target, &source);
        assert!(missing_generated_sources(&outputs, &[], "test", &source));
    }

    #[test]
    fn generated_directories_are_roots() {
        let target = PathBuf::from("/m/target");
        let mut source = MemoryWorkspaceSource::new(&target);
        let parser = target.join("generated-sources/javacc/p");
        source.file(parser.join("P.java"), "");
        source.directory(target.join("generated-sources/empty"));
        let roots = generated_roots(&target, &[], &source);
        assert_eq!(roots.len(), 1);
        assert!(roots[0].generated);
    }

    #[test]
    fn fallback_respects_nested_declared_generated_roots() {
        let target = PathBuf::from("/m/target");
        let mut source = MemoryWorkspaceSource::new(&target);
        let main = target.join("generated-sources/shared/main");
        let test = target.join("generated-sources/shared/test");
        for dir in [&main, &test] {
            source.file(dir.join("Generated.java"), "");
        }
        let known = [test.as_path()];
        let roots = generated_roots(&target, &known, &source);
        assert_eq!(roots.len(), 1);
        assert_eq!(Path::new(&roots[0].path), main);
        assert_eq!(roots[0].kind, "source");

        let shared = main.parent().unwrap();
        source.file(shared.join("Direct.java"), "");
        let roots = generated_roots(&target, &known, &source);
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
            let roots = generated_roots(
                build_dir,
                &known,
                &vlie_sync_inputs::hashes::DiskBuildDiscoverySource,
            );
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
        let roots: Vec<_> = lifecycle_generated_dirs(
            doc.root_element(),
            Path::new("/m"),
            Path::new("/m/target"),
            &MemoryWorkspaceSource::new("/m"),
        )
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
        let roots: Vec<_> = lifecycle_generated_dirs(
            doc.root_element(),
            Path::new("/m"),
            Path::new("/m/target"),
            &MemoryWorkspaceSource::new("/m"),
        )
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

#[test]
fn maven_unit_disabled_generator_reserves_roots_without_requiring_them() {
    use std::path::Path;
    use vlie_sync_maven::generated::{lifecycle_generated_dirs, missing_generated_sources};
    let doc = roxmltree::Document::parse(r#"<build><plugins><plugin>
      <artifactId>kotlin-maven-plugin</artifactId>
      <executions>
        <execution><phase>none</phase><goals><goal>kapt</goal></goals></execution>
        <execution><goals><goal>test-kapt</goal></goals><configuration><skip>true</skip></configuration></execution>
        <execution><goals><goal>script</goal></goals></execution>
      </executions>
      <configuration><goals><goal>test-kapt</goal></goals></configuration>
    </plugin></plugins></build>"#).unwrap();
    let source = vlie_test_mocks::MemoryWorkspaceSource::new("/module");
    let outputs = lifecycle_generated_dirs(
        doc.root_element(),
        Path::new("module"),
        Path::new("module/target"),
        &source,
    );
    assert_eq!(outputs.len(), 4);
    assert!(outputs.iter().all(|directory| !directory.expected));
    let observed: Vec<_> = outputs
        .iter()
        .map(|directory| (directory.path.as_path(), directory.kind))
        .collect();
    assert_eq!(
        observed,
        [
            (
                Path::new("module/target/generated-sources/kapt/compile"),
                "source"
            ),
            (
                Path::new("module/target/generated-sources/kaptKotlin/compile"),
                "source"
            ),
            (
                Path::new("module/target/generated-sources/kapt/test"),
                "test"
            ),
            (
                Path::new("module/target/generated-sources/kaptKotlin/test"),
                "test"
            ),
        ]
    );
    assert!(!missing_generated_sources(&outputs, &[], "source", &source));
    assert!(!missing_generated_sources(&outputs, &[], "test", &source));
}

#[test]
fn maven_unit_generated_roots_require_source_files_not_directory_names() {
    use std::path::Path;
    use vlie_sync_maven::generated::generated_roots;
    let target = std::path::PathBuf::from("/module/target");
    let mut source = vlie_test_mocks::MemoryWorkspaceSource::new(&target);
    let fake = target.join("generated-sources/empty/LooksLikeSource.java");
    let real = target.join("generated-sources/real");
    source.directory(fake);
    source.file(real.join("Actual.kt"), "class Actual");
    let roots = generated_roots(&target, &[], &source);
    assert_eq!(roots.len(), 1);
    assert_eq!(Path::new(&roots[0].path), real);
    assert!(roots[0].generated);
}

#[test]
fn maven_unit_generated_aliases_reserve_declared_compilation_roots() {
    use std::path::Path;
    use vlie_sync_maven::generated::generated_roots;
    let build = Path::new("/m/target");
    let base = build.join("generated-sources");
    let owned = base.join("owned");
    let other = base.join("other");
    let mut source = vlie_test_mocks::MemoryWorkspaceSource::new(build);
    source.file(owned.join("Test.java"), "");
    source.file(other.join("Main.java"), "");
    source.link(base.join("alias"), &owned);
    source.link(base.join("other-alias"), &other);
    source.link(base.join("cycle"), &base);
    let known = [owned.as_path()];
    let roots = generated_roots(build, &known, &source);
    assert_eq!(roots.len(), 1);
    assert_eq!(Path::new(&roots[0].path), other);
    assert_eq!(roots[0].kind, "source");
}
