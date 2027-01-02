// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::path::{Path, PathBuf};
    use vlie_sync_maven::compiler::JavaLevel;
    use vlie_sync_maven::extras::*;

    #[test]
    fn parses_java21_extra_execution_and_custom_generated_dir() {
        let xml = r#"<project><build><plugins><plugin>
          <artifactId>maven-compiler-plugin</artifactId>
          <configuration>
            <generatedSourcesDirectory>target/custom-gen</generatedSourcesDirectory>
          </configuration>
          <executions>
            <execution><id>Java21</id><goals><goal>compile</goal></goals>
              <configuration>
                <release>21</release>
                <compileSourceRoots><compileSourceRoot>src/main/java21</compileSourceRoot>
                  </compileSourceRoots>
              </configuration>
            </execution>
          </executions>
        </plugin></plugins></build></project>"#;
        let doc = roxmltree::Document::parse(xml).unwrap();
        let project = doc.root_element();
        let build = project
            .children()
            .find(|n| n.has_tag_name("build"))
            .unwrap();
        let executions = parse_compiler_extras(
            project,
            build,
            Path::new("/m"),
            Path::new("/m/target"),
            &JavaLevel::default(),
        );
        assert_eq!(
            executions.custom_generated_dirs,
            [(PathBuf::from("/m/target/custom-gen"), "source")]
        );
        assert_eq!(
            executions.processor_outputs[0],
            Path::new("/m/target/custom-gen")
        );
        assert_eq!(
            executions.processor_outputs[1],
            Path::new("/m/target/generated-test-sources/test-annotations")
        );
        assert_eq!(executions.extras.len(), 1);
        assert_eq!(executions.extras[0].name, "Java21");
        assert_eq!(executions.extras[0].level.release, Some(21));
        assert_eq!(
            executions.extras[0].processor_output,
            Path::new("/m/target/custom-gen")
        );
    }
}

#[test]
fn maven_unit_only_active_extra_executions_take_source_roots() {
    use std::path::Path;
    use vlie_sync_maven::compiler::JavaLevel;
    use vlie_sync_maven::extras::parse_compiler_extras;

    let xml = r#"<project><build><plugins><plugin>
      <artifactId>maven-compiler-plugin</artifactId>
      <configuration><generatedSourcesDirectory>target/common</generatedSourcesDirectory></configuration>
      <executions>
        <execution><id>disabled</id><phase>none</phase><goals><goal>compile</goal></goals>
          <configuration><compileSourceRoots><root>disabled</root></compileSourceRoots></configuration>
        </execution>
        <execution><id>helper</id><goals><goal>help</goal></goals>
          <configuration><compileSourceRoots><root>ignored</root></compileSourceRoots></configuration>
        </execution>
        <execution><id>main</id><goals><goal>compile</goal></goals>
          <configuration><release>21</release><compileSourceRoots><root>main</root></compileSourceRoots>
            <includes><include>**/Special.java</include></includes><outputDirectory>target/extra</outputDirectory>
          </configuration>
        </execution>
        <execution><goals><goal>testCompile</goal></goals>
          <configuration><release/><source>17</source><compileSourceRoots><root>test</root></compileSourceRoots>
            <testExcludes><exclude>**/Skipped.java</exclude></testExcludes>
            <generatedTestSourcesDirectory>target/test-extra</generatedTestSourcesDirectory>
          </configuration>
        </execution>
      </executions>
    </plugin></plugins></build></project>"#;
    let doc = roxmltree::Document::parse(xml).unwrap();
    let project = doc.root_element();
    let build = project.first_element_child().unwrap();
    let level = JavaLevel {
        release: Some(11),
        ..JavaLevel::default()
    };
    let parsed = parse_compiler_extras(
        project,
        build,
        Path::new("module"),
        Path::new("module/target"),
        &level,
    );
    assert_eq!(parsed.extras.len(), 2);
    let main = &parsed.extras[0];
    assert_eq!(main.name, "extra-0");
    assert!(!main.is_test);
    assert_eq!(main.level.release, Some(21));
    assert_eq!(
        main.source_roots.iter().map(Path::new).collect::<Vec<_>>(),
        [Path::new("module/main")]
    );
    assert_eq!(
        main.output.as_deref(),
        Some(Path::new("module/target/extra"))
    );
    assert_eq!(main.processor_output, Path::new("module/target/common"));
    let filter = main.filter.as_ref().unwrap();
    assert!(filter.admits(Path::new("p/Special.java")));
    assert!(!filter.admits(Path::new("p/Other.java")));
    let test = &parsed.extras[1];
    assert_eq!(test.name, "extra-1");
    assert!(test.is_test);
    assert_eq!(test.level.release, None);
    assert_eq!(test.level.source, Some(17));
    assert_eq!(
        test.source_roots.iter().map(Path::new).collect::<Vec<_>>(),
        [Path::new("module/test")]
    );
    assert_eq!(test.processor_output, Path::new("module/target/test-extra"));
    assert!(
        test.filter
            .as_ref()
            .unwrap()
            .admits(Path::new("p/Test.java"))
    );
    assert!(
        !test
            .filter
            .as_ref()
            .unwrap()
            .admits(Path::new("p/Skipped.java"))
    );
}
