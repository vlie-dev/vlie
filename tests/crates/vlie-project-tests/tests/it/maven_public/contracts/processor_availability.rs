// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reactor processor output availability and compilation ownership.

use std::fmt::Write;

use super::super::fixture::archive;
use super::super::sync_maven;
use vlie_sync_core::{ProjectConfig, SyncOptions};

/// The dependency-list recovery succeeds independently of the compile run.
/// The test switches the lifecycle and fallback outcomes without changing
/// the declared processors or input sources.
#[test]
fn reactor_processor_outputs_follow_compile_phase_availability() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |path: &str, content: &str| {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    };
    write(
        "pom.xml",
        "<project><modules><module>missing</module><module>available</module>\
        <module>empty</module><module>test-only</module><module>extra</module>\
        <module>extra-root</module></modules></project>",
    );
    let processor = "<annotationProcessors><annotationProcessor>p.Gen</annotationProcessor>\
        </annotationProcessors>";
    let mut pom = String::from("<projects>");
    for module in [
        "missing",
        "available",
        "empty",
        "test-only",
        "extra",
        "extra-root",
    ] {
        write(&format!("{module}/pom.xml"), "<project/>");
        if module != "empty" {
            write(
                &format!("{module}/src/main/java/Main.java"),
                "class Main {}",
            );
            write(
                &format!("{module}/src/test/java/Test.java"),
                "class Test {}",
            );
        }
        let default_processor = if matches!(module, "test-only" | "extra" | "extra-root") {
            ""
        } else {
            processor
        };
        let extra = if matches!(module, "extra" | "extra-root") {
            let extra_processor = if module == "extra" {
                processor
            } else {
                "<proc>none</proc>"
            };
            format!(
                "<execution><id>special</id><goals><goal>compile</goal></goals>\
                <configuration>{extra_processor}<generatedSourcesDirectory>target/special-output\
                </generatedSourcesDirectory><compileSourceRoots>\
                <compileSourceRoot>src/main/java</compileSourceRoot>\
                <compileSourceRoot>target/generated-input</compileSourceRoot>\
                </compileSourceRoots></configuration></execution>"
            )
        } else {
            String::new()
        };
        let test_output = if module == "test-only" {
            "<generatedTestSourcesDirectory>target/custom-test</generatedTestSourcesDirectory>"
        } else {
            ""
        };
        let dir = root.join(module);
        write!(
            pom,
            "<project><groupId>g</groupId><artifactId>{module}</artifactId>\
          <version>1</version><build><directory>{dir}/target</directory>\
          <sourceDirectory>{dir}/src/main/java</sourceDirectory>\
          <testSourceDirectory>{dir}/src/test/java</testSourceDirectory><plugins>\
          <plugin><artifactId>maven-compiler-plugin</artifactId><executions>\
          <execution><id>default-compile</id><goals><goal>compile</goal></goals>\
          <configuration>{default_processor}<generatedSourcesDirectory>target/custom-main\
          </generatedSourcesDirectory></configuration></execution>\
          <execution><id>default-testCompile</id><goals><goal>testCompile</goal></goals>\
          <configuration>{processor}{test_output}</configuration></execution>\
          {extra}</executions></plugin></plugins></build><dependencies><dependency>\
          <groupId>g</groupId><artifactId>lib</artifactId><version>1</version>\
          </dependency></dependencies></project>",
            dir = dir.display()
        )
        .unwrap();
    }
    pom.push_str("</projects>");
    write("effective-pom.fixture", &pom);
    archive(&root, false);
    write("available/target/custom-main/Gen.java", "class Gen {}");
    write(
        "available/target/generated-test-sources/test-annotations/TestGen.java",
        "class TestGen {}",
    );
    // The test-only execution overrides the default output. The presence of
    // the conventional directory must not hide missing custom output.
    std::fs::create_dir_all(root.join("test-only/target/generated-test-sources/test-annotations"))
        .unwrap();
    vlie_test_support::write_executable(
        root.join("mvnw"),
        r#"#!/bin/sh
case "$*" in
  *fallback-reactor*)
    touch fallback-ran
    for d in .vlie/fallback-reactor/m*; do
      echo "g:lib:jar:1:compile:$PWD/lib.jar" > "$d/deps.txt"
    done;;
  *help:effective-pom*)
    cp effective-pom.fixture .vlie/effective-pom.xml
    for d in available empty test-only extra; do
      mkdir -p "$d/.vlie"
      echo "g:lib:jar:1:compile:$PWD/lib.jar" > "$d/.vlie/dependencies.txt"
    done
    if [ -f fail-model ]; then
      echo '[ERROR] The reactor stopped before missing'
      exit 1
    fi
    for d in missing extra-root; do
      mkdir -p "$d/.vlie"
      echo "g:lib:jar:1:compile:$PWD/lib.jar" > "$d/.vlie/dependencies.txt"
    done;;
  test-compile*)
    if [ -f fail-test ]; then
      echo '[ERROR] Processor test compilation failed'
      exit 1
    fi;;
  compile*)
    if [ -f fail-main ]; then
      echo '[ERROR] Processor main compilation failed'
      exit 1
    fi;;
esac
"#,
    )
    .unwrap();
    let options =
        SyncOptions::new(root.clone()).capture_mode(vlie_sync_core::CaptureMode::Disabled);
    let sync = || sync_maven(&root, &options).unwrap();
    let flags = |model: &ProjectConfig, module: &str, compilation: &str| {
        let compilation = model
            .modules
            .iter()
            .find(|m| m.id == module)
            .unwrap()
            .compilations
            .iter()
            .find(|c| c.name == compilation)
            .unwrap();
        assert!(!compilation.classpath_incomplete);
        compilation.generated_sources_incomplete
    };
    write("fail-model", "");
    write("fail-test", "");
    write("fail-main", "");
    let failed = sync();
    assert!(root.join("fallback-ran").is_file());
    assert!(flags(&failed, ":missing", "main"));
    assert!(flags(&failed, ":missing", "test"));
    assert!(!flags(&failed, ":available", "main"));
    assert!(!flags(&failed, ":available", "test"));
    assert!(!flags(&failed, ":empty", "main"));
    assert!(!flags(&failed, ":empty", "test"));
    assert!(!flags(&failed, ":test-only", "main"));
    assert!(flags(&failed, ":test-only", "test"));
    assert!(flags(&failed, ":extra", "special"));
    assert!(flags(&failed, ":extra-root", "special"));
    assert!(
        !failed
            .modules
            .iter()
            .find(|m| m.id == ":extra")
            .unwrap()
            .compilations
            .iter()
            .any(|c| c.name == "main")
    );
    assert!(
        failed
            .incomplete_compilations()
            .contains(&(":extra".into(), "test".into()))
    );
    let available = failed
        .modules
        .iter()
        .find(|m| m.id == ":available")
        .unwrap();
    assert!(
        available
            .source_roots
            .iter()
            .any(|r| r.path.ends_with("custom-main") && r.generated)
    );

    std::fs::remove_file(root.join("fail-model")).unwrap();
    let failed_compile = sync();
    assert!(flags(&failed_compile, ":missing", "main"));
    assert!(flags(&failed_compile, ":missing", "test"));
    std::fs::remove_file(root.join("fail-main")).unwrap();
    let main_verified = sync();
    assert!(!flags(&main_verified, ":missing", "main"));
    assert!(flags(&main_verified, ":missing", "test"));
    assert!(!flags(&main_verified, ":extra", "special"));
    assert!(!flags(&main_verified, ":extra-root", "special"));
    std::fs::remove_file(root.join("fail-test")).unwrap();
    let all_verified = sync();
    assert!(!flags(&all_verified, ":missing", "main"));
    assert!(!flags(&all_verified, ":missing", "test"));
}

#[test]
fn skipped_processor_phase_requires_an_output_only_for_compilations_with_inputs() {
    let tmp = super::super::fixture::fake_project(true);
    let root = tmp.path().canonicalize().unwrap();
    let jar = archive(&root, true);
    let options =
        SyncOptions::new(root.clone()).capture_mode(vlie_sync_core::CaptureMode::Disabled);
    let sync = |scope: &str| {
        std::fs::write(
            root.join("deps.fixture"),
            format!("g:proc:jar:1:{scope}:{}\n", jar.display()),
        )
        .unwrap();
        sync_maven(&root, &options).unwrap()
    };
    // Only the test classpath has a processor, and there are no Java test
    // inputs. A built module with no generator output is complete here.
    let tests_only = sync("test");
    assert!(tests_only.is_complete());
    let main = sync("compile");
    assert!(!main.is_complete());
    let module = &main.modules[0];
    assert!(
        module
            .compilations
            .iter()
            .any(|c| c.name == "main" && c.generated_sources_incomplete)
    );
    assert!(
        !module
            .compilations
            .iter()
            .any(|c| c.name == "test" && c.generated_sources_incomplete)
    );
    assert!(!super::super::fixture::calls(&tmp).contains("test-compile"));
    std::fs::create_dir_all(root.join("target/generated-sources/annotations")).unwrap();
    assert!(sync("compile").is_complete());
}
