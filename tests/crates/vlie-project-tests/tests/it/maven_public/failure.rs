// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How Maven sync fails and what it keeps, driven by a fake wrapper.

use std::path::{Path, PathBuf};
use std::time::Duration;
use vlie_sync_core::{BuildTool, ProjectConfig, SyncError, SyncOptions};
use vlie_sync_core::model_file::load_project_config;

fn sync_maven(root: &Path, options: &SyncOptions) -> Result<ProjectConfig, SyncError> {
    let options = options
        .clone()
        .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted);
    vlie_sync_core::sync_alone(root, &options, || {
        vlie_sync_maven::extract(root, &options)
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

/// A single-module project at a new temporary root whose `mvnw` runs
/// `body`. The root it returns is canonical.
#[cfg(unix)]
#[expect(
    clippy::unwrap_used,
    reason = "a temporary Maven fixture must be writable"
)]
fn project(body: &str) -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
    std::fs::create_dir_all(root.join("src/main/java")).unwrap();
    std::fs::write(
        root.join("effective-pom.fixture"),
        effective_pom(std::slice::from_ref(&root)),
    )
    .unwrap();
    let wrapper = root.join("mvnw");
    vlie_test_support::write_executable(&wrapper, format!("#!/bin/sh\n{body}\n")).unwrap();
    (tmp, root)
}

/// Declares an external dependency in the project's effective POM, so a
/// module the model run wrote no list for needs the resolve run.
#[cfg(unix)]
#[expect(
    clippy::unwrap_used,
    reason = "a temporary Maven fixture must be writable"
)]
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
    let (_tmp, root) = project(
        "echo '[INFO] Scanning for projects...'\n\
         echo '[ERROR] Non-parseable POM /p/pom.xml: unexpected end tag @ line 3'\n\
         echo '[ERROR] The build could not read 1 project -> [Help 1]'\n\
         echo '[ERROR] Re-run Maven using the -X switch to enable full debug logging.'\n\
         exit 1",
    );
    let synced = sync_maven(&root, &SyncOptions::new(root.clone()));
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
        let (_tmp, root) = project(&format!(
            "cp effective-pom.fixture .vlie/effective-pom.xml
             echo none > .vlie/dependencies.txt
             echo '[INFO] Scanning for projects...'
             echo '[ERROR] Failed to execute goal on project app: generation failed -> [Help 1]'
             exit {status}"
        ));
        let model = sync_maven(&root, &SyncOptions::new(root.clone())).unwrap();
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
    let (_tmp, root) = project(
        "case \"$*\" in
           *help:effective-pom*) cp effective-pom.fixture .vlie/effective-pom.xml
             echo none > .vlie/dependencies.txt;;
           *help:evaluate*) echo \"$PWD/repository\";;
         esac",
    );
    let child = root.join("child");
    std::fs::create_dir_all(child.join("src/main/java")).unwrap();
    std::fs::write(
        root.join("effective-pom.fixture"),
        effective_pom(&[root.clone(), child]),
    )
    .unwrap();
    let model = sync_maven(&root, &SyncOptions::new(root.clone())).unwrap();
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
    let (_tmp, root) = project(
        "echo '[ERROR] Non-resolvable parent POM: Could not transfer artifact p:p:pom:1 from/to \
         central: java.net.UnknownHostException: repo.maven.apache.org'\nexit 1",
    );
    let synced = sync_maven(&root, &SyncOptions::new(root.clone()));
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

/// REQ-1130: a Maven model run that runs past the timeout is killed and
/// fails the sync.
#[cfg(unix)]
#[test]
fn a_model_run_past_the_timeout_fails_the_sync() {
    let (_tmp, root) = project("exec sleep 60");
    let options = SyncOptions::new(root.clone()).timeout(Duration::from_secs(2));
    let synced = sync_maven(&root, &options);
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
    let (_tmp, root) = project(
        "here=\"$(dirname \"$0\")\"\ncase \"$*\" in\n\
         *help:effective-pom*) mkdir -p .vlie; cp \"$here/effective-pom.fixture\" \
         .vlie/effective-pom.xml; exit 0;;\n\
         *fallback-reactor*) exec sleep 60;;\nesac\nexit 0",
    );
    declare_dependency(&root);
    let options = SyncOptions::new(root.clone()).timeout(Duration::from_secs(2));
    let synced = sync_maven(&root, &options);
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
        let (_tmp, root) =
            project("echo '[ERROR] Non-parseable POM /p/pom.xml: unexpected end tag'\nexit 1");
        let model = root.join(".vlie/project.json");
        std::fs::create_dir_all(root.join(".vlie")).unwrap();
        std::fs::write(
            &model,
            r#"{"version": 2, "modules": [], "working_set": [":core"]}"#,
        )
        .unwrap();
        let options = SyncOptions::new(root.clone()).resync_if(resync);
        let synced = sync_maven(&root, &options);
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
    let (_tmp, root) = project(
        "echo 'The JAVA_HOME environment variable is not defined correctly,' >&2\n\
         echo 'this environment variable is needed to run this program.' >&2\n\
         exit 1",
    );
    let synced = sync_maven(&root, &SyncOptions::new(root.clone()));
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
    let (_tmp, root) = project(
        "here=\"$(dirname \"$0\")\"\ncase \"$*\" in\n\
         *help:effective-pom*) mkdir -p .vlie; cp \"$here/effective-pom.fixture\" \
         .vlie/effective-pom.xml; exit 0;;\n\
         *fallback-reactor*) echo 'Error: JAVA_HOME not found in your environment.' >&2; exit 1;;\n\
         esac\nexit 0",
    );
    declare_dependency(&root);
    let synced = sync_maven(&root, &SyncOptions::new(root.clone()));
    assert!(matches!(synced, Err(SyncError::NoJvm)), "{synced:?}");
    assert!(!root.join(".vlie/project.json").exists());
}
