// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How Maven sync fails and what it keeps, driven by the shared process port.

use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::Duration;
use vlie_core::{ProcessOutput, ProcessRequest};
use vlie_sync_core::model_file::load_project_config;
use vlie_sync_core::{BuildTool, ProjectConfig, SyncError, SyncOptions};
use vlie_test_mocks::MockProcessRunner;

fn sync_maven(
    root: &Path,
    options: &SyncOptions,
    process: &MockProcessRunner,
) -> Result<ProjectConfig, SyncError> {
    let options = options
        .clone()
        .with_environment(vlie_sync_core::SyncEnvironment::collect(
            [("PATH", "")],
            false,
        ))
        .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted);
    vlie_test_mocks::sync_backend::publish_extraction(root, &options, || {
        vlie_sync_maven::extract_with_process(root, &options, process)
    })
}

/// The effective POM `help:effective-pom` writes for a module at each of
/// `dirs`, in a reactor where there are several: its build directory
/// `target`, its conventional roots and the compiler's default
/// executions, which compile them.
fn effective_pom(dirs: &[PathBuf]) -> String {
    let project = |dir: &PathBuf| {
        let name = dir.file_name().unwrap().to_string_lossy();
        let dir = dir.display();
        format!(
            "<project><groupId>x</groupId><artifactId>{name}</artifactId>\
             <version>1</version><build><directory>{dir}/target</directory>\
             <sourceDirectory>{dir}/src/main/java</sourceDirectory>\
             <testSourceDirectory>{dir}/src/test/java</testSourceDirectory>\
             <plugins><plugin><artifactId>maven-compiler-plugin</artifactId><executions>\
             <execution><id>default-compile</id><goals><goal>compile</goal></goals>\
             </execution><execution><id>default-testCompile</id><goals>\
             <goal>testCompile</goal></goals></execution></executions></plugin></plugins>\
             </build></project>"
        )
    };
    match dirs {
        [one] => project(one),
        many => format!(
            "<projects>{}</projects>",
            many.iter().map(project).collect::<String>()
        ),
    }
}

/// A single-module project with a discoverable launcher. All invocations
/// are performed by the supplied process adapter.
#[cfg(unix)]
fn project() -> (tempfile::TempDir, PathBuf, MockProcessRunner) {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
    std::fs::create_dir_all(root.join("src/main/java")).unwrap();
    std::fs::write(
        root.join("effective-pom.fixture"),
        effective_pom(std::slice::from_ref(&root)),
    )
    .unwrap();
    vlie_test_support::write_executable(root.join("mvnw"), "#!/bin/sh\nexit 99\n").unwrap();
    (tmp, root, MockProcessRunner::new())
}

fn output(code: i32, stdout: &str, stderr: &str) -> ProcessOutput {
    ProcessOutput {
        success: code == 0,
        code: Some(code),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.as_bytes().to_vec(),
    }
}

fn model_report(root: &Path, request: &ProcessRequest, list: bool) -> io::Result<()> {
    assert!(request.args.iter().any(|arg| arg == "help:effective-pom"));
    let destination = request
        .args
        .iter()
        .find_map(|arg| arg.to_str()?.strip_prefix("-Doutput="))
        .unwrap();
    std::fs::copy(root.join("effective-pom.fixture"), destination)?;
    if list {
        std::fs::write(root.join(".vlie/dependencies.txt"), "none\n")?;
    }
    Ok(())
}

/// Declares an external dependency in the project's effective POM, so a
/// module the model run wrote no list for needs the resolve run.
#[cfg(unix)]
fn declare_dependency(root: &Path) {
    let fixture = root.join("effective-pom.fixture");
    let pom = std::fs::read_to_string(&fixture).unwrap().replace(
        "</build></project>",
        "</build><dependencies><dependency><groupId>g</groupId><artifactId>a</artifactId>\
         <version>1</version></dependency></dependencies></project>",
    );
    std::fs::write(fixture, pom).unwrap();
}

/// REQ-1142: a POM Maven can't read fails the sync with Maven's `[ERROR]`
/// lines, and writes no model.
#[cfg(unix)]
#[test]
fn a_broken_pom_fails_with_its_error_lines() {
    let (_tmp, root, process) = project();
    process.script_ok(root.join("mvnw"), output(1,
        "[INFO] Scanning for projects...\n[ERROR] Non-parseable POM /p/pom.xml: unexpected end tag @ line 3\n[ERROR] The build could not read 1 project -> [Help 1]\n[ERROR] Re-run Maven using the -X switch to enable full debug logging.\n", ""));
    let synced = sync_maven(&root, &SyncOptions::new(root.clone()), &process);
    let Err(SyncError::MavenFailed(lines)) = synced else {
        panic!("{synced:?}");
    };
    assert_eq!(
        lines,
        "[ERROR] Non-parseable POM /p/pom.xml: unexpected end tag @ line 3\n\
         [ERROR] The build could not read 1 project"
    );
    assert!(!root.join(".vlie/project.json").exists());
}

/// REQ-8698: even when every list was written, a failed model run leaves
/// an incomplete model. Maven's `-fn` can report errors and exit zero.
#[cfg(unix)]
#[test]
fn a_failed_model_run_keeps_its_error_in_the_saved_model() {
    for status in [1, 0] {
        let (_tmp, root, process) = project();
        let report_root = root.clone();
        process.script_with(root.join("mvnw"), move |request| {
            model_report(&report_root, request, true)?;
            Ok(output(status, "[INFO] Scanning for projects...\n[ERROR] Failed to execute goal on project app: generation failed -> [Help 1]\n", ""))
        });
        let model = sync_maven(&root, &SyncOptions::new(root.clone()), &process).unwrap();
        assert!(!model.is_complete(), "exit {status}");
        let saved = load_project_config(&root).unwrap().unwrap();
        assert_eq!(saved.failed_builds, model.failed_builds, "exit {status}");
        assert_eq!(saved.failed_builds.len(), 1);
        assert_eq!(saved.failed_builds[0].path, ".");
        assert_eq!(
            saved.failed_builds[0].error,
            "[ERROR] Failed to execute goal on project app: generation failed"
        );
    }
}

/// REQ-1129, REQ-8698: a missing list after all three tiers identifies
/// the affected module. A sibling with an explicitly empty list succeeded.
#[cfg(unix)]
#[test]
fn an_unresolved_module_leaves_the_reactor_incomplete() {
    let (_tmp, root, process) = project();
    let report_root = root.clone();
    process.script_with(root.join("mvnw"), move |request| {
        model_report(&report_root, request, true)?;
        Ok(output(0, "", ""))
    });
    let child = root.join("child");
    std::fs::create_dir_all(child.join("src/main/java")).unwrap();
    std::fs::write(
        root.join("effective-pom.fixture"),
        effective_pom(&[root.clone(), child]),
    )
    .unwrap();
    let model = sync_maven(&root, &SyncOptions::new(root.clone()), &process).unwrap();
    assert!(!model.is_complete());
    let saved = load_project_config(&root).unwrap().unwrap();
    assert!(saved.modules.iter().any(|m| m.path.as_deref() == Some(".")));
    assert_eq!(saved.failed_builds, model.failed_builds);
    assert_eq!(saved.failed_builds.len(), 1);
    assert_eq!(saved.failed_builds[0].path, "child");
    assert!(saved.failed_builds[0].error.contains("classpath"));
}

/// REQ-1140: a Maven that couldn't reach a repository and described no
/// reactor fails the sync with the suggestion to sync offline.
#[cfg(unix)]
#[test]
fn an_unreachable_repository_suggests_an_offline_sync() {
    let (_tmp, root, process) = project();
    process.script_ok(root.join("mvnw"), output(1,
        "[ERROR] Non-resolvable parent POM: Could not transfer artifact p:p:pom:1 from/to central: java.net.UnknownHostException: repo.maven.apache.org\n", ""));
    let synced = sync_maven(&root, &SyncOptions::new(root.clone()), &process);
    let Err(error) = synced else {
        panic!("synced without a network");
    };
    assert!(
        matches!(error, SyncError::Download(ref failures) if failures.iter().all(|f| !f.offline)),
        "{error:?}"
    );
    assert!(
        error.to_string().contains("`vlie sync --offline`"),
        "{error}"
    );
}

/// REQ-1130: a Maven-model process timeout ends the sync before publication.
#[cfg(unix)]
#[test]
fn a_model_run_past_the_timeout_fails_the_sync() {
    let (_tmp, root, process) = project();
    process.script_err(
        root.join("mvnw"),
        ErrorKind::TimedOut,
        "model run timed out",
    );
    let options = SyncOptions::new(root.clone()).timeout(Duration::from_secs(2));
    let synced = sync_maven(&root, &options, &process);
    assert!(
        matches!(
            synced,
            Err(SyncError::Timeout {
                tool: BuildTool::Maven,
                ..
            })
        ),
        "{synced:?}"
    );
    assert!(!root.join(".vlie/project.json").exists());
}

/// REQ-1130: a best-effort run past the timeout, here the resolve run for
/// a module the model run wrote no list for, ends the sync rather than
/// leaving the module without a classpath in a model read as complete.
#[cfg(unix)]
#[test]
fn a_best_effort_run_past_the_timeout_fails_the_sync() {
    let (_tmp, root, process) = project();
    let report_root = root.clone();
    process.script_with(root.join("mvnw"), move |request| {
        if request.args.iter().any(|arg| arg == "help:effective-pom") {
            model_report(&report_root, request, false)?;
            return Ok(output(0, "", ""));
        }
        assert!(
            request
                .args
                .iter()
                .any(|arg| arg.to_string_lossy().contains("fallback-reactor"))
        );
        Err(io::Error::new(ErrorKind::TimedOut, "recovery timed out"))
    });
    declare_dependency(&root);
    let options = SyncOptions::new(root.clone()).timeout(Duration::from_secs(2));
    let synced = sync_maven(&root, &options, &process);
    assert!(
        matches!(
            synced,
            Err(SyncError::Timeout {
                tool: BuildTool::Maven,
                ..
            })
        ),
        "{synced:?}"
    );
    assert!(!root.join(".vlie/project.json").exists());
}

/// REQ-8698: a Maven sync run on its own discards the earlier model under
/// `--resync` as `vlie_sync_core::sync_locked` does, so one whose Maven
/// describes no reactor leaves none; a plain sync that fails the same way
/// leaves the model it found.
#[cfg(unix)]
#[test]
fn a_failed_maven_resync_leaves_no_model() {
    for resync in [false, true] {
        let (_tmp, root, process) = project();
        process.script_ok(
            root.join("mvnw"),
            output(
                1,
                "[ERROR] Non-parseable POM /p/pom.xml: unexpected end tag",
                "",
            ),
        );
        let model = root.join(".vlie/project.json");
        std::fs::create_dir_all(root.join(".vlie")).unwrap();
        std::fs::write(
            &model,
            r#"{"version": 2, "modules": [], "working_set": [":core"]}"#,
        )
        .unwrap();
        let options = SyncOptions::new(root.clone()).resync_if(resync);
        let synced = sync_maven(&root, &options, &process);
        assert!(
            matches!(synced, Err(SyncError::MavenFailed(_))),
            "resync {resync}: {synced:?}"
        );
        assert_eq!(model.exists(), !resync, "resync {resync}");
    }
}

/// REQ-1131: a Maven launcher that finds no JVM fails the sync with the
/// request for JDK 17+ or `JAVA_HOME`, and writes no model.
#[cfg(unix)]
#[test]
fn a_wrapper_without_a_jvm_asks_for_a_jdk() {
    let (_tmp, root, process) = project();
    process.script_ok(root.join("mvnw"), output(1, "",
        "The JAVA_HOME environment variable is not defined correctly,\nthis environment variable is needed to run this program.\n"));
    let synced = sync_maven(&root, &SyncOptions::new(root.clone()), &process);
    let Err(error) = synced else {
        panic!("synced without a JVM");
    };
    assert!(matches!(error, SyncError::NoJvm), "{error:?}");
    assert!(error.to_string().contains("JDK 17+"), "{error}");
    assert!(!root.join(".vlie/project.json").exists());
}

/// REQ-1131: a best-effort Maven run whose launcher finds no JVM ends the
/// sync rather than leaving the module without a classpath.
#[cfg(unix)]
#[test]
fn a_best_effort_run_without_a_jvm_fails_the_sync() {
    let (_tmp, root, process) = project();
    let report_root = root.clone();
    process.script_with(root.join("mvnw"), move |request| {
        if request.args.iter().any(|arg| arg == "help:effective-pom") {
            model_report(&report_root, request, false)?;
            return Ok(output(0, "", ""));
        }
        assert!(
            request
                .args
                .iter()
                .any(|arg| arg.to_string_lossy().contains("fallback-reactor"))
        );
        Ok(output(
            1,
            "",
            "Error: JAVA_HOME not found in your environment.",
        ))
    });
    declare_dependency(&root);
    let synced = sync_maven(&root, &SyncOptions::new(root.clone()), &process);
    assert!(matches!(synced, Err(SyncError::NoJvm)), "{synced:?}");
    assert!(!root.join(".vlie/project.json").exists());
}

#[cfg(unix)]
#[test]
fn maven_unit_model_run_discards_stale_reports_even_when_maven_writes_nothing() {
    let (_tmp, root, process) = project();
    let child = root.join("child");
    std::fs::write(
        root.join("pom.xml"),
        "<project><modules><module>child</module></modules></project>",
    )
    .unwrap();
    std::fs::create_dir_all(child.join(".vlie")).unwrap();
    std::fs::write(child.join("pom.xml"), "<project/>").unwrap();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    for path in [
        root.join(".vlie/effective-pom.xml"),
        root.join(".vlie/dependencies.txt"),
        child.join(".vlie/dependencies.txt"),
    ] {
        std::fs::write(path, "old report").unwrap();
    }
    let report_root = root.clone();
    process.script_with(root.join("mvnw"), move |_| {
        for path in [
            report_root.join(".vlie/effective-pom.xml"),
            report_root.join(".vlie/dependencies.txt"),
            report_root.join("child/.vlie/dependencies.txt"),
        ] {
            assert!(!path.exists());
        }
        Ok(output(0, "", ""))
    });
    let result = sync_maven(&root, &SyncOptions::new(root.clone()), &process);
    assert!(
        matches!(result, Err(SyncError::MavenFailed(message)) if message.contains("without writing a readable effective POM"))
    );
    assert!(!root.join(".vlie/effective-pom.xml").exists());
    assert!(!root.join(".vlie/project.json").exists());
    assert_eq!(process.recorded_requests().len(), 1);
}

#[cfg(unix)]
#[test]
fn maven_unit_model_run_does_not_invoke_maven_if_a_stale_report_cannot_be_removed() {
    for name in ["effective-pom.xml", "dependencies.txt"] {
        let (_tmp, root, process) = project();
        std::fs::create_dir_all(root.join(".vlie").join(name)).unwrap();
        let result = sync_maven(&root, &SyncOptions::new(root.clone()), &process);
        assert!(
            matches!(result, Err(SyncError::IoError(_))),
            "{name}: {result:?}"
        );
        assert!(process.recorded_requests().is_empty());
        assert!(!root.join(".vlie/project.json").exists());
    }
}
