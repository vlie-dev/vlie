// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_sync_maven::extras::*;
    use std::path::{Path, PathBuf};
    use vlie_sync_maven::compiler::JavaLevel;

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
