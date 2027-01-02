// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::path::Path;
    use vlie_sync_maven::pom::*;

    #[test]
    fn a_sibling_on_the_classpath_is_a_module_edge() {
        let reactor = parse_reactor(
            r#"<projects>
              <project><groupId>com.g</groupId><artifactId>lib</artifactId><version>2</version>
                <build><directory>/r/lib/target</directory></build></project>
            </projects>"#,
        );
        let index = ReactorIndex::new(&reactor);
        let jar = Path::new("/m2/repository/com/g/lib/2/lib-2.jar");
        let tests = Path::new("/m2/repository/com/g/lib/2/lib-2-tests.jar");
        let other = Path::new("/m2/repository/com/g/lib/1/lib-1.jar");
        assert_eq!(index.lookup(&reactor, jar, None), Some((0, None)));
        assert_eq!(
            index.lookup(&reactor, tests, None),
            Some((0, Some("test".into())))
        );
        assert_eq!(
            index.lookup(&reactor, Path::new("/r/lib/target/classes"), None),
            Some((0, None))
        );
        assert_eq!(index.lookup(&reactor, other, None), None);

        let repository = Path::new("/data/m2cache");
        let tests = repository.join("com/g/lib/2/lib-2-tests.jar");
        assert_eq!(
            index.lookup(&reactor, &tests, Some(repository)),
            Some((0, Some("test".into())))
        );
        assert_eq!(index.lookup(&reactor, jar, Some(repository)), None);
    }

    #[test]
    fn build_plugins_and_companion_compilers_are_read_from_the_plugins() {
        let doc = roxmltree::Document::parse(
            r#"<build><plugins>
              <plugin><groupId>org.codehaus.gmavenplus</groupId>
                <artifactId>gmavenplus-plugin</artifactId></plugin>
              <plugin><artifactId>scala-maven-plugin</artifactId></plugin>
              <plugin><artifactId>maven-compiler-plugin</artifactId></plugin>
            </plugins></build>"#,
        )
        .unwrap();
        let build = doc.root_element();
        assert_eq!(parse_companion_compilers(build), ["groovyc", "scalac"]);
        assert_eq!(parse_build_plugins(build).len(), 3);
    }
}

#[test]
fn maven_unit_effective_document_requires_a_project_root() {
    use vlie_sync_maven::pom::parse_reactor;

    let body = "<groupId>example</groupId><artifactId>app</artifactId><version>1</version><build><directory>/r/app/target</directory></build>";
    for element in ["configuration", "plugin", "dependency"] {
        let xml = format!("<{element}>{body}</{element}>");
        assert!(parse_reactor(&xml).is_empty(), "{element}");
    }
    let xml = format!("<projects><plugin>{body}</plugin><project>{body}</project></projects>");
    let projects = parse_reactor(&xml);
    assert_eq!(projects.len(), 1);
    assert_eq!(
        projects[0].coordinates,
        ("example".into(), "app".into(), "1".into())
    );
}

#[test]
fn maven_unit_unbound_compiler_executions_do_not_override_active_configuration() {
    use std::path::Path;
    use vlie_sync_maven::pom::parse_reactor;

    let reactor = parse_reactor(
        r#"<project>
      <groupId>g</groupId><artifactId>app</artifactId><version>1</version>
      <build><directory>/r/app/target</directory>
        <sourceDirectory>/r/app/src/main/java</sourceDirectory>
        <testSourceDirectory>/r/app/src/test/java</testSourceDirectory>
        <plugins><plugin><artifactId>maven-compiler-plugin</artifactId>
          <configuration><release>17</release>
            <jdkToolchain><version>17</version></jdkToolchain>
          </configuration>
          <executions>
            <execution><id>default-compile</id><phase>none</phase>
              <goals><goal>compile</goal></goals>
              <configuration><release>21</release>
                <outputDirectory>target/stale-main</outputDirectory>
                <generatedSourcesDirectory>target/stale-generated-main</generatedSourcesDirectory>
                <excludes><exclude>**/Main.java</exclude></excludes>
                <jdkToolchain><version>21</version></jdkToolchain>
              </configuration>
            </execution>
            <execution><id>default-testCompile</id><phase>none</phase>
              <goals><goal>testCompile</goal></goals>
              <configuration><release>21</release>
                <testExcludes><exclude>**/Test.java</exclude></testExcludes>
                <jdkToolchain><version>21</version></jdkToolchain>
              </configuration>
            </execution>
            <execution><phase>none</phase><goals><goal>testCompile</goal></goals>
              <configuration><release>21</release>
                <outputDirectory>target/stale-tests</outputDirectory>
                <generatedTestSourcesDirectory>target/stale-generated-tests</generatedTestSourcesDirectory>
              </configuration>
            </execution>
            <execution><goals><goal>compile</goal></goals>
              <configuration><outputDirectory>target/live-main</outputDirectory></configuration>
            </execution>
            <execution><goals><goal>testCompile</goal></goals>
              <configuration><outputDirectory>target/live-tests</outputDirectory>
                <generatedTestSourcesDirectory>target/live-generated-tests</generatedTestSourcesDirectory>
              </configuration>
            </execution>
          </executions>
        </plugin></plugins>
      </build>
    </project>"#,
    );
    assert_eq!(reactor.len(), 1);
    let module = &reactor[0];
    assert_eq!(module.level.release, Some(17));
    assert_eq!(module.test_level.release, Some(17));
    assert_eq!(module.outputs[0], Path::new("/r/app/target/live-main"));
    assert_eq!(module.outputs[1], Path::new("/r/app/target/live-tests"));
    assert_eq!(module.toolchains, [Some("17".into()), Some("17".into())]);
    assert_eq!(module.custom_generated_dirs.len(), 1);
    assert_eq!(
        module.custom_generated_dirs[0],
        (
            Path::new("/r/app/target/live-generated-tests").to_path_buf(),
            "test"
        )
    );
    assert_eq!(module.roots.len(), 2);
    assert!(module.roots.iter().all(|root| root.excludes.is_empty()));
}

#[test]
fn maven_unit_explicit_sibling_output_directory_outranks_build_directory_prefix() {
    use std::path::Path;
    use vlie_sync_maven::pom::{ReactorIndex, parse_reactor};
    let reactor = parse_reactor(
        r#"<projects>
      <project><groupId>g</groupId><artifactId>outer</artifactId><version>1</version>
        <build><directory>/r/outer/target</directory></build></project>
      <project><groupId>g</groupId><artifactId>lib</artifactId><version>1</version>
        <build><directory>/r/lib/target</directory>
          <outputDirectory>/r/outer/target/custom-main</outputDirectory>
          <testOutputDirectory>/r/outputs/custom-tests</testOutputDirectory>
        </build></project>
    </projects>"#,
    );
    let index = ReactorIndex::new(&reactor);
    assert_eq!(
        index.lookup(&reactor, Path::new("/r/outer/target/custom-main"), None),
        Some((1, None))
    );
    assert_eq!(
        index.lookup(&reactor, Path::new("/r/outputs/custom-tests"), None),
        Some((1, Some("test".into())))
    );
    assert_eq!(
        index.lookup(&reactor, Path::new("/r/lib/target/shaded.jar"), None),
        Some((1, None))
    );
}

#[cfg(unix)]
#[test]
fn maven_unit_custom_test_output_directory_alias_retains_compilation_identity() {
    use vlie_sync_maven::pom::{ReactorIndex, parse_reactor};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let output = root.join("output/testing");
    std::fs::create_dir_all(&output).unwrap();
    let alias = root.join("alias");
    std::os::unix::fs::symlink(&output, &alias).unwrap();
    let xml = format!(
        "<project><groupId>g</groupId><artifactId>lib</artifactId><version>1</version><build><directory>{}/lib/target</directory><testOutputDirectory>{}</testOutputDirectory></build></project>",
        root.display(),
        output.display()
    );
    let reactor = parse_reactor(&xml);
    let index = ReactorIndex::new(&reactor);
    assert_eq!(
        index.lookup(&reactor, &alias, None),
        Some((0, Some("test".into())))
    );
    assert_eq!(
        index.lookup(&reactor, &output, None),
        Some((0, Some("test".into())))
    );
}
