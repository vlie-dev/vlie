// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reactor processor output availability and compilation ownership.

use std::fmt::Write;

use super::super::fixture::{archive, sync_mock_model, sync_model_with_process};
use vlie_core::ProcessOutput;
use vlie_sync_core::{ProjectConfig, SyncOptions};
use vlie_test_mocks::MockProcessRunner;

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
    let process = MockProcessRunner::new();
    let wrapper = root.join("mvnw");
    vlie_test_support::write_executable(&wrapper, "").unwrap();
    process.script_with(wrapper, move |request| {
        let cwd = request.current_dir.as_ref().unwrap();
        let report = format!("g:lib:jar:1:compile:{}/lib.jar\n", cwd.display());
        let output = |success, text: &str| ProcessOutput {
            success,
            code: Some(if success { 0 } else { 1 }),
            stdout: text.as_bytes().to_vec(),
            stderr: Vec::new(),
        };
        if request
            .args
            .iter()
            .any(|arg| arg.to_string_lossy().contains("fallback-reactor"))
        {
            for child in std::fs::read_dir(cwd.join(".vlie/fallback-reactor"))? {
                let child = child?.path();
                if child.is_dir() {
                    std::fs::write(child.join("deps.txt"), &report)?;
                }
            }
        } else if request.args.iter().any(|arg| arg == "help:effective-pom") {
            let path = request
                .args
                .iter()
                .find_map(|arg| arg.to_str()?.strip_prefix("-Doutput="))
                .unwrap();
            std::fs::copy(cwd.join("effective-pom.fixture"), path)?;
            let write_report = |module: &str| -> std::io::Result<()> {
                let dir = cwd.join(module).join(".vlie");
                std::fs::create_dir_all(&dir)?;
                std::fs::write(dir.join("dependencies.txt"), &report)
            };
            for module in ["available", "empty", "test-only", "extra"] {
                write_report(module)?;
            }
            if cwd.join("fail-model").is_file() {
                return Ok(output(false, "[ERROR] The reactor stopped before missing"));
            }
            for module in ["missing", "extra-root"] {
                write_report(module)?;
            }
        } else if request
            .args
            .first()
            .is_some_and(|arg| arg == "test-compile")
            && cwd.join("fail-test").is_file()
        {
            return Ok(output(false, "[ERROR] Processor test compilation failed"));
        } else if request.args.first().is_some_and(|arg| arg == "compile")
            && cwd.join("fail-main").is_file()
        {
            return Ok(output(false, "[ERROR] Processor main compilation failed"));
        }
        Ok(output(true, ""))
    });
    let options =
        SyncOptions::new(root.clone()).capture_mode(vlie_sync_core::CaptureMode::Disabled);
    let sync = || sync_model_with_process(&tmp, &options, &process).0;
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
    assert!(process.recorded_requests().iter().any(|request| {
        request
            .args
            .iter()
            .any(|arg| arg.to_string_lossy().contains("fallback-reactor"))
    }));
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
    assert!(!flags(&all_verified, ":test-only", "test"));
    assert!(!flags(&all_verified, ":extra", "special"));
    assert!(!flags(&all_verified, ":extra-root", "special"));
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
        sync_mock_model(&tmp, &options)
    };
    // Only the test classpath has a processor, and there are no Java test
    // inputs. A built module with no generator output is complete here.
    let (tests_only, test_requests) = sync("test");
    assert!(tests_only.is_complete());
    let (main, main_requests) = sync("compile");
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
    assert!(
        test_requests
            .iter()
            .chain(&main_requests)
            .all(|request| !request.args.iter().any(|arg| arg == "test-compile"))
    );
    std::fs::create_dir_all(root.join("target/generated-sources/annotations")).unwrap();
    assert!(sync("compile").0.is_complete());
}
