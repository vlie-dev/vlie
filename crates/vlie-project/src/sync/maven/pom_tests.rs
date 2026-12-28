// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::pom::conventional_source_roots;
use super::toolchain::JarArtifact;
use crate::sync::config::SourceRootConfig;

use super::compiler::{compiler_plugin_args, java_level_number, parse_project_model};
use super::tree::tree_artifacts;
use super::*;

fn parse_effective_pom_model(
    xml: &str,
    module_root: &Path,
) -> Option<(Vec<SourceRootConfig>, Vec<SourceRootConfig>, JavaLevel)> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    parse_project_model(doc.root_element(), module_root)
}

#[test]
fn read_pom_modules_extracts_multi_module_list() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(
        tmp.path().join("pom.xml"),
        r#"<project><modules>
            <module>guava</module>
            <module>guava-bom</module>
        </modules></project>"#,
    )
    .unwrap();
    assert_eq!(
        read_pom_modules(tmp.path()),
        vec!["guava".to_string(), "guava-bom".to_string()]
    );
}

#[test]
fn read_pom_modules_reads_the_project_list_not_a_profiles() {
    // pmd's own root POM: a `<profile>` declaring two modules comes
    // *before* the project's own list of forty-one. Scanning for the
    // first `<modules>` in the text found the profile's, so thirty-nine
    // real modules — `pmd-core` and every language module among them —
    // were never part of the project model at all, and every file in them
    // was analyzed with no classpath.
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(
        tmp.path().join("pom.xml"),
        r#"<project>
            <profiles><profile><id>fastbuild</id><modules>
                <module>pmd-cli</module>
                <module>pmd-dist</module>
            </modules></profile></profiles>
            <modules>
                <module>pmd-core</module>
                <module>pmd-java</module>
            </modules>
        </project>"#,
    )
    .unwrap();
    let modules = read_pom_modules(tmp.path());
    assert!(
        modules.starts_with(&["pmd-core".to_string(), "pmd-java".to_string()]),
        "the project's own modules come first, got {modules:?}"
    );
    // A profile's modules are still worth indexing — they are real
    // directories with real sources, and which profile Maven would
    // activate is not knowable from the POM alone. Missing a module
    // costs a whole classpath; carrying an inactive one costs nothing.
    assert!(
        modules.contains(&"pmd-cli".to_string()),
        "a profile's modules are still indexed, got {modules:?}"
    );
}

#[test]
fn read_pom_modules_does_not_repeat_a_module_declared_twice() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(
        tmp.path().join("pom.xml"),
        r#"<project>
            <modules><module>core</module></modules>
            <profiles><profile><id>ci</id><modules>
                <module>core</module>
                <module>extras</module>
            </modules></profile></profiles>
        </project>"#,
    )
    .unwrap();
    assert_eq!(
        read_pom_modules(tmp.path()),
        vec!["core".to_string(), "extras".to_string()]
    );
}

#[test]
fn read_pom_modules_empty_for_single_module_pom() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("pom.xml"), "<project></project>").unwrap();
    assert!(read_pom_modules(tmp.path()).is_empty());
}

#[test]
fn read_pom_modules_empty_when_pom_missing() {
    let tmp = tempfile::TempDir::new().unwrap();
    assert!(read_pom_modules(tmp.path()).is_empty());
}

#[test]
fn conventional_source_roots_finds_maven_layout() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(tmp.path().join("src/main/java")).unwrap();
    std::fs::create_dir_all(tmp.path().join("src/test/java")).unwrap();

    let roots = conventional_source_roots(tmp.path(), crate::convention::SourceRootKind::Source);
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].language.as_deref(), Some("java"));
    assert_eq!(
        roots[0].path,
        tmp.path().join("src/main/java").to_string_lossy()
    );

    let test_roots = conventional_source_roots(tmp.path(), crate::convention::SourceRootKind::Test);
    assert_eq!(test_roots.len(), 1);
    assert_eq!(test_roots[0].kind, "test");
    assert_eq!(
        test_roots[0].path,
        tmp.path().join("src/test/java").to_string_lossy()
    );
}

#[test]
fn conventional_source_roots_empty_when_no_layout_present() {
    let tmp = tempfile::TempDir::new().unwrap();
    assert!(
        conventional_source_roots(tmp.path(), crate::convention::SourceRootKind::Source).is_empty()
    );
}

/// `find_maven` must return an absolute path: every Maven invocation runs
/// with `current_dir(module_root)`, so a relative wrapper path would
/// resolve against that new cwd instead of the process's original one —
/// silently pointing at a nonexistent nested path and failing with a
/// confusing ENOENT.
#[test]
fn find_maven_returns_absolute_path_for_wrapper() {
    let tmp = tempfile::TempDir::new().unwrap();
    let wrapper = tmp.path().join("mvnw");
    std::fs::write(&wrapper, "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    let found = find_maven(tmp.path()).unwrap();
    assert!(found.is_absolute());
}

/// Regression test: `parse_effective_pom_model` must read the
/// plain `<build><sourceDirectory>`/`<testSourceDirectory>` overrides an
/// effective POM already resolves and merges from any parent — this is
/// the same information the old `mvn help:evaluate` scalar-expression
/// calls provided, now sourced from the effective POM instead (see the
/// function's own doc comment for why: the JPMS/XStream limitation that
/// blocks the *list*-typed expressions doesn't apply here, since this is
/// Maven's own plain XML model writer, not that reflection path).
#[test]
fn parses_plain_source_and_test_directory_overrides() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
        <project xmlns="http://maven.apache.org/POM/4.0.0">
          <build>
            <sourceDirectory>/repo/guava/src</sourceDirectory>
            <testSourceDirectory>/repo/guava/test</testSourceDirectory>
            <plugins><plugin><artifactId>maven-compiler-plugin</artifactId><executions>
              <execution><id>default-compile</id><goals><goal>compile</goal></goals></execution>
              <execution><id>default-testCompile</id><goals><goal>testCompile</goal></goals>
                </execution>
            </executions></plugin></plugins>
          </build>
        </project>"#;
    let (main, test, _) = parse_effective_pom_model(xml, Path::new("/repo/guava")).unwrap();
    assert_eq!(main.len(), 1);
    assert_eq!(main[0].path, "/repo/guava/src");
    assert_eq!(main[0].kind, "source");
    assert_eq!(test.len(), 1);
    assert_eq!(test[0].path, "/repo/guava/test");
    assert_eq!(test[0].kind, "test");
}

/// Regression test: a `build-helper-maven-plugin` `add-test-source`
/// execution's extra directory (Guava's own `guava-tests` module adding
/// a `benchmark` test source root this way) must be picked up as an
/// *additional* test root, distinguished from an `add-source` execution
/// by the execution's own `<goal>`, not by the `<sources>` tag name
/// (which is identical for both goals).
#[test]
fn parses_build_helper_maven_plugin_extra_source_roots() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
        <project xmlns="http://maven.apache.org/POM/4.0.0">
          <build>
            <directory>/repo/guava-tests/target</directory>
            <sourceDirectory>/repo/guava-tests/src</sourceDirectory>
            <testSourceDirectory>/repo/guava-tests/test</testSourceDirectory>
            <plugins>
              <plugin><artifactId>maven-compiler-plugin</artifactId><executions>
                <execution><id>default-compile</id><goals><goal>compile</goal></goals></execution>
                <execution><id>default-testCompile</id><goals><goal>testCompile</goal></goals>
                  </execution>
              </executions></plugin>
              <plugin>
                <groupId>org.codehaus.mojo</groupId>
                <artifactId>build-helper-maven-plugin</artifactId>
                <executions>
                  <execution>
                    <id>add-benchmark-sources</id>
                    <goals>
                      <goal>add-test-source</goal>
                    </goals>
                    <configuration>
                      <sources>
                        <source>benchmark</source>
                        <source>/repo/guava-tests/target/stubs</source>
                      </sources>
                    </configuration>
                  </execution>
                </executions>
              </plugin>
            </plugins>
          </build>
        </project>"#;
    let (main, test, _) = parse_effective_pom_model(xml, Path::new("/repo/guava-tests")).unwrap();
    assert_eq!(main.len(), 1);
    // Only the directory below the build directory holds a generator's output
    // (REQ-1134). `benchmark` is as hand-written as `testSourceDirectory`.
    let roots: Vec<_> = test
        .iter()
        .map(|r| (r.path.as_str(), r.generated))
        .collect();
    assert_eq!(
        roots,
        [
            ("/repo/guava-tests/test", false),
            ("/repo/guava-tests/benchmark", false),
            ("/repo/guava-tests/target/stubs", true),
        ]
    );
}

/// An `add-source` execution (as opposed to `add-test-source`) must
/// contribute to the *main* roots, not test.
#[test]
fn parses_build_helper_maven_plugin_add_source_as_main_root() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
        <project xmlns="http://maven.apache.org/POM/4.0.0">
          <build>
            <sourceDirectory>/repo/mod/src</sourceDirectory>
            <plugins>
              <plugin><artifactId>maven-compiler-plugin</artifactId><executions>
                <execution><id>default-compile</id><goals><goal>compile</goal></goals></execution>
              </executions></plugin>
              <plugin>
                <artifactId>build-helper-maven-plugin</artifactId>
                <executions>
                  <execution>
                    <goals>
                      <goal>add-source</goal>
                    </goals>
                    <configuration>
                      <sources>
                        <source>generated</source>
                      </sources>
                    </configuration>
                  </execution>
                </executions>
              </plugin>
            </plugins>
          </build>
        </project>"#;
    let (main, test, _) = parse_effective_pom_model(xml, Path::new("/repo/mod")).unwrap();
    assert_eq!(main.len(), 2);
    assert!(main.iter().any(|r| r.path == "/repo/mod/generated"));
    assert!(test.is_empty());
}

/// A project that raises its language level inside a JDK-activated
/// profile (jackson-databind's `java21`) leaves `maven.compiler.source`
/// at the base value, so only the resolved `maven-compiler-plugin`
/// configuration in the effective POM names the real release.
#[test]
fn parses_compiler_release_from_the_effective_plugin_configuration() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
        <project xmlns="http://maven.apache.org/POM/4.0.0">
          <build>
            <sourceDirectory>/repo/mod/src</sourceDirectory>
            <plugins>
              <plugin>
                <artifactId>maven-compiler-plugin</artifactId>
                <configuration>
                  <source>21</source>
                  <release>21</release>
                </configuration>
              </plugin>
            </plugins>
          </build>
        </project>"#;
    let (_, _, level) = parse_effective_pom_model(xml, Path::new("/repo/mod")).unwrap();
    assert_eq!(
        level,
        JavaLevel {
            release: Some(21),
            source: Some(21),
            preview: false,
            args: Vec::new(),
            options: Vec::new(),
            processor_path: Vec::new(),
        }
    );
}

/// A build that names only `<source>` compiles with `-source`, which
/// reads the running JDK's whole API, so it records no release.
#[test]
fn a_source_level_is_no_release() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
        <project xmlns="http://maven.apache.org/POM/4.0.0">
          <properties>
            <maven.compiler.source>11</maven.compiler.source>
          </properties>
          <build>
            <sourceDirectory>/repo/mod/src</sourceDirectory>
            <plugins>
              <plugin>
                <artifactId>maven-compiler-plugin</artifactId>
                <configuration>
                  <source>17</source>
                </configuration>
              </plugin>
            </plugins>
          </build>
        </project>"#;
    let (_, _, level) = parse_effective_pom_model(xml, Path::new("/repo/mod")).unwrap();
    assert_eq!(
        level,
        JavaLevel {
            release: None,
            source: Some(17),
            preview: false,
            args: Vec::new(),
            options: Vec::new(),
            processor_path: Vec::new(),
        }
    );
}

/// `maven.compiler.release` is the default of the plugin's `release`
/// parameter, so a build that sets only the property compiles with
/// `--release`.
#[test]
fn the_release_property_is_a_release() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
        <project xmlns="http://maven.apache.org/POM/4.0.0">
          <properties>
            <maven.compiler.release>17</maven.compiler.release>
          </properties>
          <build>
            <sourceDirectory>/repo/mod/src</sourceDirectory>
          </build>
        </project>"#;
    let (_, _, level) = parse_effective_pom_model(xml, Path::new("/repo/mod")).unwrap();
    assert_eq!(level.release, Some(17));
}

#[test]
fn parse_effective_pom_model_none_for_invalid_xml() {
    assert!(parse_effective_pom_model("not xml", Path::new("/repo")).is_none());
}

/// REQ-9759: a reactor's effective POM gives every module, with its
/// base directory, coordinates, roots and compiler arguments; a
/// resource's `<directory>` isn't taken for the build directory.
#[test]
fn a_reactor_effective_pom_gives_every_module() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
        <projects>
          <project xmlns="http://maven.apache.org/POM/4.0.0">
            <groupId>g</groupId><artifactId>core</artifactId><version>1</version>
            <build>
              <sourceDirectory>/r/core/src/main/java</sourceDirectory>
              <testSourceDirectory>/r/core/src/test/java</testSourceDirectory>
              <directory>/r/core/target</directory>
              <resources><resource><directory>/r/core/src/main/resources</directory>
                </resource></resources>
              <plugins><plugin>
                <artifactId>maven-compiler-plugin</artifactId>
                <executions>
                  <execution><id>default-compile</id><goals><goal>compile</goal></goals></execution>
                  <execution><id>default-testCompile</id><goals><goal>testCompile</goal>
                    </goals></execution>
                </executions>
                <configuration>
                  <release>17</release>
                  <compilerArgs><arg>--add-exports=a/b=ALL-UNNAMED</arg></compilerArgs>
                </configuration>
              </plugin></plugins>
            </build>
          </project>
          <project xmlns="http://maven.apache.org/POM/4.0.0">
            <groupId>g</groupId><artifactId>app</artifactId><version>1</version>
            <build><directory>/r/nested/app/target</directory></build>
          </project>
        </projects>"#;
    let reactor = parse_reactor(xml);
    assert_eq!(reactor.len(), 2);
    assert_eq!(reactor[0].dir, Path::new("/r/core"));
    assert_eq!(
        reactor[0].coordinates,
        ("g".into(), "core".into(), "1".into())
    );
    assert_eq!(reactor[0].roots.len(), 2);
    assert_eq!(reactor[0].level.release, Some(17));
    assert_eq!(reactor[0].level.args, ["--add-exports=a/b=ALL-UNNAMED"]);
    assert_eq!(module_id(Path::new("/r"), &reactor[1].dir), ":nested:app");
    assert_eq!(module_id(Path::new("/r"), Path::new("/r")), ":root");
}

/// REQ-9903: the compiler's `excludes` of `default-compile` and its
/// plugin-level `testExcludes` reach the main and test roots, and
/// another execution's excludes don't.
#[test]
fn the_compilers_excludes_reach_its_roots() {
    let xml = r#"<project><build>
        <sourceDirectory>/r/src</sourceDirectory>
        <testSourceDirectory>/r/test</testSourceDirectory>
        <plugins><plugin><artifactId>maven-compiler-plugin</artifactId>
          <configuration><testExcludes><testExclude>**/gwt/**</testExclude></testExcludes>
            </configuration>
          <executions>
            <execution><id>default-compile</id><goals><goal>compile</goal></goals>
              <configuration><excludes><exclude>module-info.java</exclude></excludes>
                </configuration></execution>
            <execution><id>compile-java9</id><goals><goal>compile</goal></goals>
              <configuration><excludes><exclude>**/Other.java</exclude></excludes>
                </configuration></execution>
            <execution><id>default-testCompile</id><goals><goal>testCompile</goal></goals>
              </execution>
          </executions>
        </plugin></plugins>
      </build></project>"#;
    let (main, test, _) = parse_effective_pom_model(xml, Path::new("/r")).unwrap();
    assert_eq!(main[0].excludes, ["module-info.java"]);
    assert_eq!(test[0].excludes, ["**/gwt/**"]);
    assert!(main[0].excludes_path(Path::new("module-info.java")));
}

/// REQ-9760: a module whose lifecycle binds no compile goal, as `pom`
/// packaging binds none, compiles neither tree, whatever directories its
/// effective POM names; one binding only `compile` compiles no tests.
#[test]
fn a_module_binding_no_compile_goal_has_no_roots() {
    let reactor = parse_reactor(
        r#"<projects>
          <project><artifactId>apk</artifactId><packaging>pom</packaging><build>
            <sourceDirectory>/r/apk/src/main/java</sourceDirectory>
            <testSourceDirectory>/r/apk/src/test/java</testSourceDirectory>
            <directory>/r/apk/target</directory>
          </build></project>
          <project><artifactId>main-only</artifactId><build>
            <sourceDirectory>/r/m/src/main/java</sourceDirectory>
            <testSourceDirectory>/r/m/src/test/java</testSourceDirectory>
            <directory>/r/m/target</directory>
            <plugins><plugin><artifactId>maven-compiler-plugin</artifactId>
              <executions><execution><id>default-compile</id><goals><goal>compile</goal>
                </goals></execution></executions>
            </plugin></plugins>
          </build></project>
        </projects>"#,
    );
    assert!(reactor[0].roots.is_empty(), "{:?}", reactor[0].roots);
    let kinds: Vec<&str> = reactor[1].roots.iter().map(|r| r.kind.as_str()).collect();
    assert_eq!(kinds, ["source"]);
}

/// A level spelled `1.8` is Java 8, as javac reads `-source 1.8`.
#[test]
fn an_old_style_level_is_its_number() {
    assert_eq!(java_level_number("1.8"), Some(8));
    assert_eq!(java_level_number(" 17 "), Some(17));
    assert_eq!(java_level_number("${x}"), None);
}

/// REQ-9796: a plugin-level `maven-dependency-plugin` filter, which
/// `build-classpath` shares, marks the module's report as narrowed; one
/// inside an execution doesn't, because the command line's goal doesn't
/// take it.
#[test]
fn a_plugin_level_dependency_filter_narrows_the_classpath_report() {
    let reactor = parse_reactor(
        r#"<projects>
          <project><artifactId>osgi</artifactId><build><directory>/r/a/target</directory>
            <plugins><plugin><artifactId>maven-dependency-plugin</artifactId>
              <configuration><includeArtifactIds>webapp</includeArtifactIds></configuration>
            </plugin></plugins></build></project>
          <project><artifactId>copy</artifactId><build><directory>/r/b/target</directory>
            <plugins><plugin><artifactId>maven-dependency-plugin</artifactId>
              <executions><execution><id>copy</id>
                <configuration><includeArtifactIds>webapp</includeArtifactIds></configuration>
              </execution></executions>
              <configuration><artifactItems/></configuration>
            </plugin></plugins></build></project>
        </projects>"#,
    );
    let filtered: Vec<bool> = reactor
        .iter()
        .map(|p| p.classpath_report_filtered)
        .collect();
    assert_eq!(filtered, [true, false]);
}

/// REQ-9796: a dependency tree's artifacts, in its order, keep their kind,
/// classifier, version and scope, which fix their archives.
#[test]
fn a_dependency_tree_lists_its_artifacts() {
    let text = "org.e:osgi:jar:1-SNAPSHOT\n\
                +- junit:junit:jar:4.13.2:test\n\
                |  \\- org.hamcrest:hamcrest-core:jar:1.3:test\n\
                +- org.e:webapp:war:1-SNAPSHOT:test\n\
                +- org.e:core:test-jar:tests:1-SNAPSHOT:test (optional)\n\
                \\- org.osgi:framework:bundle:1.8.0:compile\n";
    let parsed = tree_artifacts(text);
    let artifacts: Vec<(&str, &str, Option<&str>, &str, &str)> = parsed
        .iter()
        .map(|a| {
            (
                a.artifact.as_str(),
                a.kind.as_str(),
                a.classifier.as_deref(),
                a.version.as_str(),
                a.scope.as_str(),
            )
        })
        .collect();
    assert_eq!(
        artifacts,
        [
            ("junit", "jar", None, "4.13.2", "test"),
            ("hamcrest-core", "jar", None, "1.3", "test"),
            ("webapp", "war", None, "1-SNAPSHOT", "test"),
            ("core", "test-jar", Some("tests"), "1-SNAPSHOT", "test"),
            ("framework", "bundle", None, "1.8.0", "compile"),
        ]
    );
}

/// The compiler plugin's processing settings reach the model as the
/// javac arguments `plexus-compiler-javac` builds from them, and a class
/// name operand stays only for a forked compile.
#[test]
fn the_compiler_plugins_processing_settings_are_javac_arguments() {
    let xml = "<configuration>\
        <compilerArgs><arg>-Xlint:all</arg><arg>com.example.Root</arg></compilerArgs>\
        <target>11</target>\
        <annotationProcessorPaths><path><groupId>org.example</groupId>\
          <artifactId>proc</artifactId><version>1.0</version></path></annotationProcessorPaths>\
        <annotationProcessors><annotationProcessor>a.P</annotationProcessor>\
          <annotationProcessor>b.Q</annotationProcessor></annotationProcessors>\
        <proc>only</proc>\
        </configuration>";
    let doc = roxmltree::Document::parse(xml).unwrap();
    let (args, options, processor_path) = compiler_plugin_args(
        vec!["-Xlint:all".into(), "com.example.Root".into()],
        Some(doc.root_element()),
        None,
        None,
        false,
        false,
    );
    assert_eq!(args, ["-Xlint:all"]);
    assert_eq!(
        options,
        ["-proc:only", "-processor", "a.P,b.Q", "-target", "11"]
    );
    assert_eq!(
        processor_path,
        [JarArtifact {
            group: "org.example".into(),
            artifact: "proc".into(),
            version: "1.0".into(),
            classifier: None,
        }]
    );

    let forked = roxmltree::Document::parse(
        "<configuration><fork>true</fork><release>17</release><target>8</target></configuration>",
    )
    .unwrap();
    let (args, options, processor_path) = compiler_plugin_args(
        vec!["-d".into(), "out".into(), "com.example.Root".into()],
        Some(forked.root_element()),
        None,
        None,
        true,
        false,
    );
    assert_eq!(args, ["-d", "out", "com.example.Root"]);
    assert!(options.is_empty());
    assert!(processor_path.is_empty());
}

/// An `<annotationProcessorPaths>` entry without a version takes the one
/// the module's dependency management gives it, with its property read,
/// and an entry with neither names no jar.
#[test]
fn an_unversioned_processor_path_takes_the_managed_version() {
    let pom = "<project>\
        <properties><lombok.version>1.18.30</lombok.version></properties>\
        <dependencyManagement><dependencies>\
          <dependency><groupId>org.projectlombok</groupId><artifactId>lombok</artifactId>\
            <version>${lombok.version}</version></dependency>\
        </dependencies></dependencyManagement>\
        <build><plugins><plugin><configuration>\
          <annotationProcessorPaths>\
            <path><groupId>org.projectlombok</groupId><artifactId>lombok</artifactId></path>\
            <path><groupId>org.example</groupId><artifactId>unmanaged</artifactId></path>\
          </annotationProcessorPaths>\
        </configuration></plugin></plugins></build>\
        </project>";
    let doc = roxmltree::Document::parse(pom).unwrap();
    let project = doc.root_element();
    let configuration = project
        .descendants()
        .find(|n| n.has_tag_name("configuration"));
    let (_, _, processor_path) =
        compiler_plugin_args(Vec::new(), configuration, None, Some(project), false, false);
    assert_eq!(
        processor_path,
        [JarArtifact {
            group: "org.projectlombok".into(),
            artifact: "lombok".into(),
            version: "1.18.30".into(),
            classifier: None,
        }]
    );
}

#[test]
fn parse_project_model_reads_compiler_arg_tag() {
    let xml = r#"<project>
        <build>
            <sourceDirectory>src/main/java</sourceDirectory>
            <plugins>
                <plugin>
                    <groupId>org.apache.maven.plugins</groupId>
                    <artifactId>maven-compiler-plugin</artifactId>
                    <configuration>
                        <compilerArgs>
                            <compilerArg>-proc:none</compilerArg>
                            <arg>--add-exports=java.base/sun.misc=ALL-UNNAMED</arg>
                        </compilerArgs>
                    </configuration>
                </plugin>
            </plugins>
        </build>
    </project>"#;
    let doc = roxmltree::Document::parse(xml).unwrap();
    let (_, _, level) = parse_project_model(doc.root_element(), Path::new("/tmp")).unwrap();
    assert!(level.args.contains(&"-proc:none".to_string()));
    assert!(
        level
            .args
            .contains(&"--add-exports=java.base/sun.misc=ALL-UNNAMED".to_string())
    );
}

#[test]
fn tree_artifacts_excludes_pom_from_classpath() {
    let report = "\
org.example:app:jar:1.0
+- org.example:bom:pom:1.0:compile
\\- org.example:lib:jar:2.0:compile
";
    let kept: Vec<String> = tree_artifacts(report)
        .into_iter()
        .filter(|a| a.kind != "pom")
        .map(|a| a.artifact)
        .collect();
    assert_eq!(kept, vec!["lib"]);
}

/// REQ-9502: `kotlin.compiler.languageVersion` and
/// `kotlin.compiler.apiVersion` are the defaults of the Kotlin plugin's
/// parameters, and a plugin `<configuration>` value wins over them.
#[test]
fn the_kotlin_properties_give_the_language_and_api_version() {
    let module = |properties: &str, configuration: &str| {
        let xml = format!(
            r#"<project xmlns="http://maven.apache.org/POM/4.0.0">
              <properties>{properties}</properties>
              <build>
                <directory>/r/m/target</directory>
                <plugins><plugin>
                  <artifactId>kotlin-maven-plugin</artifactId>
                  <version>2.1.20</version>
                  {configuration}
                </plugin></plugins>
              </build>
            </project>"#
        );
        parse_reactor(&xml).remove(0).kotlin_options
    };
    let properties = "<kotlin.compiler.languageVersion>1.9</kotlin.compiler.languageVersion>\
                      <kotlin.compiler.apiVersion>1.8</kotlin.compiler.apiVersion>";
    let from_properties = module(properties, "");
    assert_eq!(from_properties.language.as_deref(), Some("1.9"));
    assert_eq!(from_properties.api.as_deref(), Some("1.8"));
    assert_eq!(from_properties.version.as_deref(), Some("2.1.20"));

    let configured = module(
        properties,
        "<configuration><languageVersion>2.0</languageVersion></configuration>",
    );
    assert_eq!(configured.language.as_deref(), Some("2.0"));
    assert_eq!(configured.api.as_deref(), Some("1.8"));

    assert_eq!(module("", "").language, None);
}

#[test]
fn a_dependency_tree_appended_to_the_effective_pom_is_not_read() {
    let project = |name: &str| {
        format!(
            "<project><groupId>g</groupId><artifactId>{name}</artifactId><version>1</version>\
             <build><directory>/r/{name}/target</directory></build></project>"
        )
    };
    let tree = "g:a:jar:1\n+- org.slf4j:slf4j-api:jar:1.7.30:compile\n\\- x:y:jar:2:test\n";
    let names = |xml: &str| -> Vec<String> {
        parse_reactor(xml)
            .into_iter()
            .map(|p| p.coordinates.1)
            .collect()
    };
    assert_eq!(names(&format!("{}\n{tree}", project("a"))), ["a"]);
    let reactor = format!(
        "<projects>{}{}</projects>\n{tree}{tree}",
        project("a"),
        project("b")
    );
    assert_eq!(names(&reactor), ["a", "b"]);

    // Markup a valid document may hold after its root stays part of it.
    let comment = "\n<!-- ends </project> and </projects> -->\n";
    assert_eq!(names(&format!("{}{comment}", project("a"))), ["a"]);
    assert_eq!(names(&format!("{}{comment}{tree}", project("a"))), ["a"]);
    // The root's end is found whatever prefix the root has, and wherever its
    // line starts in bytes.
    let prefixed = format!(
        "<!-- \u{e9}\u{4e16} -->\n<m:projects xmlns:m=\"urn:m\">{}<!-- \u{e9} --></m:projects>",
        project("a")
    );
    assert_eq!(names(&prefixed), ["a"]);
    assert_eq!(names(&format!("{prefixed}{tree}")), ["a"]);
    assert!(names(&format!("<projects>{}{tree}", project("a"))).is_empty());
}

#[test]
fn parse_reactor_records_default_and_custom_class_output_directories() {
    let default_xml = r#"<project xmlns="http://maven.apache.org/POM/4.0.0">
        <groupId>com.example</groupId>
        <artifactId>app</artifactId>
        <version>1.0</version>
        <build>
          <directory>/r/app/target</directory>
        </build>
      </project>"#;
    let default_proj = parse_reactor(default_xml).remove(0);
    assert_eq!(
        default_proj.outputs,
        [
            PathBuf::from("/r/app/target/classes"),
            PathBuf::from("/r/app/target/test-classes"),
        ]
    );

    let custom_xml = r#"<project xmlns="http://maven.apache.org/POM/4.0.0">
        <groupId>com.example</groupId>
        <artifactId>app</artifactId>
        <version>1.0</version>
        <build>
          <directory>/r/app/target</directory>
          <outputDirectory>/r/app/out/main-classes</outputDirectory>
          <testOutputDirectory>/r/app/out/test-classes</testOutputDirectory>
        </build>
      </project>"#;
    let custom_proj = parse_reactor(custom_xml).remove(0);
    assert_eq!(
        custom_proj.outputs,
        [
            PathBuf::from("/r/app/out/main-classes"),
            PathBuf::from("/r/app/out/test-classes"),
        ]
    );

    let exec_override_xml = r#"<project xmlns="http://maven.apache.org/POM/4.0.0">
        <groupId>com.example</groupId>
        <artifactId>app</artifactId>
        <version>1.0</version>
        <build>
          <directory>/r/app/target</directory>
          <plugins><plugin>
            <artifactId>maven-compiler-plugin</artifactId>
            <configuration>
              <outputDirectory>target/plugin-default</outputDirectory>
            </configuration>
            <executions>
              <execution>
                <id>default-compile</id>
                <configuration>
                  <outputDirectory>target/exec-main</outputDirectory>
                </configuration>
              </execution>
              <execution>
                <id>default-testCompile</id>
                <configuration>
                  <outputDirectory>target/exec-test</outputDirectory>
                </configuration>
              </execution>
            </executions>
          </plugin></plugins>
        </build>
      </project>"#;
    let exec_proj = parse_reactor(exec_override_xml).remove(0);
    assert_eq!(
        exec_proj.outputs,
        [
            PathBuf::from("/r/app/target/exec-main"),
            PathBuf::from("/r/app/target/exec-test"),
        ]
    );
}

#[test]
fn explicit_javac_output_dir_respects_option_operands_and_preserves_spaces() {
    let dir = Path::new("/r/app");
    let args = |xs: &[&str]| xs.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
    assert_eq!(
        explicit_javac_output_dir(&args(&["-encoding", "-d", "not-a-dir"]), dir),
        None
    );
    assert_eq!(
        explicit_javac_output_dir(&args(&["-d", "first", "-d", " out dir "]), dir),
        Some(PathBuf::from("/r/app/ out dir "))
    );
    assert_eq!(
        explicit_javac_output_dir(&args(&["-d", "/abs/out"]), dir),
        Some(PathBuf::from("/abs/out"))
    );
}
