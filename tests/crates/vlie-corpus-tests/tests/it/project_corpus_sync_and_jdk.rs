// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused public-API tests for real-project checkout, rusage wrapper, OpenJDK
//! modeling, build sync recovery, and build-time sync fingerprinting.

use std::collections::BTreeSet;
use std::fs;
#[cfg(unix)]
use std::io::Write as _;
use std::path::Path;
#[cfg(unix)]
use std::process::Command;

use vlie_real_project_corpus::check_corpus::download::{ensure_snapshot, head};
use vlie_real_project_corpus::check_corpus::openjdk::jdk::installed_jdk;
use vlie_real_project_corpus::check_corpus::openjdk::settings::read_build_settings;
use vlie_real_project_corpus::check_corpus::openjdk::{Os, model, units};
use vlie_real_project_corpus::check_corpus::sync::SYNC_FINGERPRINT;
#[cfg(unix)]
use vlie_real_project_corpus::check_corpus::sync::{
    ensure_synced, missing_archives, project_stamp, stamp_path,
};
use vlie_real_project_corpus::checkout::git;
use vlie_real_project_corpus::projects::Model;
#[cfg(unix)]
use vlie_real_project_corpus::projects::{BuildProperty, Language, Project};
use vlie_real_project_corpus::rusage::command_reporting_peak_rss;

#[cfg(unix)]
const OPENJDK_CHILD_TREE: &str = "VLIE_TEST_OPENJDK_ENSURE_MODEL_TREE";
#[cfg(unix)]
const OPENJDK_CHILD_FEATURE: &str = "VLIE_TEST_OPENJDK_ENSURE_MODEL_FEATURE";
#[cfg(unix)]
const OPENJDK_CHILD_RESULT: &str = "VLIE_TEST_OPENJDK_ENSURE_MODEL_OK=";

#[cfg(unix)]
fn run_openjdk_ensure_model_child() -> bool {
    let Some(tree) = std::env::var_os(OPENJDK_CHILD_TREE) else {
        return false;
    };
    let feature: u8 = std::env::var(OPENJDK_CHILD_FEATURE)
        .expect("feature env var set for child")
        .parse()
        .expect("valid feature u8");
    let result =
        vlie_real_project_corpus::check_corpus::openjdk::ensure_model(Path::new(&tree), feature);
    if let Err(error) = &result {
        let _ = writeln!(std::io::stderr(), "{error:#}");
    }
    let _ = writeln!(
        std::io::stdout(),
        "\n{OPENJDK_CHILD_RESULT}{}",
        result.is_ok()
    );
    true
}

#[cfg(unix)]
fn invoke_ensure_model_subprocess(tree: &Path, feature: u8, home: Option<&Path>) -> (bool, String) {
    let name = std::thread::current()
        .name()
        .expect("test thread has a name")
        .to_owned();
    let mut cmd = Command::new(std::env::current_exe().expect("current test binary"));
    cmd.args(["--exact", &name, "--nocapture"])
        .env(OPENJDK_CHILD_TREE, tree)
        .env(OPENJDK_CHILD_FEATURE, feature.to_string());
    match home {
        Some(home) => {
            cmd.env("HOME", home);
        }
        None => {
            cmd.env_remove("HOME");
        }
    }
    let output = cmd.output().expect("spawn ensure_model child");
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let ok = stdout
        .lines()
        .find_map(|line| line.strip_prefix(OPENJDK_CHILD_RESULT))
        .expect("child prints ensure_model outcome")
        .parse()
        .expect("boolean outcome");
    (ok, String::from_utf8_lossy(&output.stderr).into_owned())
}

#[cfg(unix)]
fn write_synthetic_jdk_21(home: &Path) {
    let jdk_home = home.join(".local/share/mise/installs/java/temurin-21.0.4");
    fs::create_dir_all(jdk_home.join("bin")).unwrap();
    vlie_test_support::write_executable(jdk_home.join("bin/java"), "#!/bin/sh\nexit 0\n").unwrap();
    fs::write(
        jdk_home.join("release"),
        "JAVA_VERSION=\"21.0.4\"\nMODULES=\"java.base\"\n",
    )
    .unwrap();
}

#[test]
fn checkout_git_initializes_repo_and_reports_command_failures() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "--quiet"]).unwrap();
    assert!(dir.path().join(".git").is_dir());

    let err = git(
        dir.path(),
        &["rev-parse", "--verify", "refs/heads/no-such-branch"],
    )
    .unwrap_err();
    let msg = format!("{err:#}");
    assert!(msg.contains("git rev-parse"), "{msg}");
}

#[cfg(unix)]
#[test]
fn rusage_command_sets_no_daemon_and_runs_child_with_output() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("echo_env");
    vlie_test_support::write_executable(
        &script,
        "#!/bin/sh\nprintf 'no_daemon=%s\\n' \"$VLIE_NO_DAEMON\"\n",
    )
    .unwrap();
    let mut cmd = command_reporting_peak_rss(&script).unwrap();
    let output = cmd.output().unwrap();
    assert!(output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout), "no_daemon=1\n");
}

#[test]
fn rusage_command_rejects_missing_and_non_file_binary_paths() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing");
    let error = command_reporting_peak_rss(&missing).unwrap_err();
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::NotFound
    );
    assert!(error.to_string().contains(&missing.display().to_string()));

    let error = command_reporting_peak_rss(dir.path()).unwrap_err();
    let message = error.to_string();
    assert!(message.contains(&dir.path().display().to_string()));
    assert!(message.contains("isn't a file"));
}

#[cfg(unix)]
#[test]
fn openjdk_ensure_model_rejects_missing_home() {
    if run_openjdk_ensure_model_child() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (ok, stderr) = invoke_ensure_model_subprocess(dir.path(), 21, None);
    assert!(!ok);
    assert!(stderr.contains("HOME isn't set"), "{stderr}");
}

#[cfg(unix)]
#[test]
fn openjdk_ensure_model_deletes_stale_model_when_jdk_is_missing() {
    if run_openjdk_ensure_model_child() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let tree = dir.path().join("jdk21");
    fs::create_dir_all(home.join(".local/share/mise/installs/java")).unwrap();
    fs::create_dir_all(tree.join(".vlie")).unwrap();
    let stale_model = tree.join(".vlie/project.json");
    fs::write(&stale_model, "{}").unwrap();

    let (ok, stderr) = invoke_ensure_model_subprocess(&tree, 21, Some(&home));
    assert!(!ok);
    assert!(stderr.contains("no JDK 21 is installed"), "{stderr}");
    assert!(!stale_model.exists());
}

#[cfg(unix)]
#[test]
fn openjdk_ensure_model_rejects_empty_tree_and_missing_tree() {
    if run_openjdk_ensure_model_child() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    write_synthetic_jdk_21(&home);
    let tree = dir.path().join("empty-jdk21");
    fs::create_dir(&tree).unwrap();

    let (ok, stderr) = invoke_ensure_model_subprocess(&tree, 21, Some(&home));
    assert!(!ok);
    assert!(
        stderr.contains("holds no sources of a JDK 21 tree"),
        "{stderr}"
    );

    let (missing_ok, missing_err) =
        invoke_ensure_model_subprocess(&dir.path().join("no-such-tree"), 21, Some(&home));
    assert!(!missing_ok);
    assert!(missing_err.contains("resolving"), "{missing_err}");
}

#[cfg(unix)]
#[test]
fn openjdk_ensure_model_writes_project_config_for_minimal_jdk_tree() {
    if run_openjdk_ensure_model_child() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    write_synthetic_jdk_21(&home);
    let tree = dir.path().join("jdk21");
    let base_src = tree.join("src/java.base/share/classes/java/lang");
    let make_dir = tree.join("make/modules/java.base");
    fs::create_dir_all(&base_src).unwrap();
    fs::create_dir_all(&make_dir).unwrap();
    fs::write(
        base_src.join("Object.java"),
        "package java.lang; public class Object {}\n",
    )
    .unwrap();
    fs::write(make_dir.join("Java.gmk"), "").unwrap();

    let (ok, stderr) = invoke_ensure_model_subprocess(&tree, 21, Some(&home));
    assert!(ok, "{stderr}");
    assert!(tree.join(".vlie/project.json").is_file());
    let config = vlie_sync_dispatch::load_project_config(&tree)
        .unwrap()
        .unwrap();
    assert_eq!(config.modules.len(), 1);
    assert_eq!(config.modules[0].id, "java.base");
}

#[test]
fn openjdk_installed_jdk_skips_invalid_entries_and_finds_matching_feature() {
    let dir = tempfile::tempdir().unwrap();
    assert!(installed_jdk(&dir.path().join("missing"), 21).is_none());

    let installs = dir.path().join("jdks");
    fs::create_dir(&installs).unwrap();
    fs::create_dir(installs.join("empty")).unwrap();

    let no_release = installs.join("no-release");
    fs::create_dir_all(no_release.join("bin")).unwrap();
    fs::write(no_release.join("bin/java"), "").unwrap();

    let bad_ver = installs.join("bad-ver");
    fs::create_dir_all(bad_ver.join("bin")).unwrap();
    fs::write(bad_ver.join("bin/java"), "").unwrap();
    fs::write(bad_ver.join("release"), "JAVA_VERSION=\"abc\"\n").unwrap();

    let ok = installs.join("z-jdk-21");
    fs::create_dir_all(ok.join("bin")).unwrap();
    fs::write(ok.join("bin/java"), "").unwrap();
    fs::write(ok.join("release"), "JAVA_VERSION=\"21.0.2\"\n").unwrap();

    let found = installed_jdk(&installs, 21).unwrap();
    assert_eq!(found.home, ok.canonicalize().unwrap());
    assert!(found.modules.is_empty());
}

#[test]
fn openjdk_makefile_evaluator_parses_flags_deduplicates_excludes_and_skips_jdk8() {
    let dir = tempfile::tempdir().unwrap();
    let jdk_home = dir.path().join("jdk-21");
    fs::create_dir(&jdk_home).unwrap();

    let tree = dir.path().join("jdk-tree");
    let make_dir = tree.join("make/modules/java.base");
    let src_dir = tree.join("src/java.base/share/classes/p");
    fs::create_dir_all(&make_dir).unwrap();
    fs::create_dir_all(&src_dir).unwrap();
    fs::write(src_dir.join("A.java"), "package p; class A {}\n").unwrap();
    fs::write(
        make_dir.join("Java.gmk"),
        "\
define IGNORED_BLOCK
  EXCLUDES += should/not/apply
endef
\tEXCLUDES += recipe/ignored
DEFAULT_VAR ?= first
DEFAULT_VAR ?= second
APPEND_VAR += one
APPEND_VAR += two
LITERAL := a\\#b # trailing comment
ifneq ($(DEFAULT_VAR), second)
  EXCLUDES += p/Excluded.java
  EXCLUDES += p/Excluded.java
endif
ifndef UNDEFINED_VAR
  JAVAC_FLAGS += --add-exports
endif
ifeq (broken-cond)
  EXCLUDES += broken
endif
",
    )
    .unwrap();

    let modules = vec!["java.base".to_string()];
    let mut u = units(&tree, 21, Os::host(), &modules);
    read_build_settings(&mut u, &tree, 21, Os::host()).unwrap();
    assert_eq!(u.len(), 1);
    let cfg = model(&u, &tree, 21, &jdk_home).unwrap();
    let excludes = &cfg.modules[0].source_roots[0].excludes;
    assert_eq!(
        excludes
            .iter()
            .filter(|e| e.as_str() == "p/Excluded.java/**")
            .count(),
        1
    );

    // Feature < 9 returns Ok(()) immediately without touching makefiles.
    let mut u8 = units(&tree, 8, Os::Linux, &modules);
    read_build_settings(&mut u8, &tree, 8, Os::Linux).unwrap();
    assert_eq!(Os::Linux.name(), "linux");
    assert_eq!(Os::Macos.name(), "macosx");
}

#[cfg(unix)]
#[test]
fn sync_ensure_synced_reports_failing_maven_build_without_leaving_model() {
    let dir = tempfile::tempdir().unwrap();
    let project = Project::sync(
        "demo",
        "org/demo",
        "main",
        "0123456789abcdef0123456789abcdef01234567",
        Language::Java,
    );

    let mvn_dir = dir.path().join("mvn");
    fs::create_dir(&mvn_dir).unwrap();
    fs::write(
        mvn_dir.join("pom.xml"),
        "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId><artifactId>a</artifactId><version>1</version></project>\n",
    )
    .unwrap();
    vlie_test_support::write_executable(
        mvn_dir.join("mvnw"),
        "#!/bin/sh\necho 'missing JDK for maven build' >&2\nexit 1\n",
    )
    .unwrap();

    let err = ensure_synced(&project, &mvn_dir, false).unwrap_err();
    assert!(
        matches!(err, vlie_sync_dispatch::SyncError::MavenFailed(_)),
        "expected MavenFailed, got {err:?}"
    );
    assert!(!mvn_dir.join(".vlie/project.json").exists());
}

#[cfg(unix)]
#[test]
fn sync_ensure_synced_reports_failing_gradle_build_without_leaving_model() {
    let dir = tempfile::tempdir().unwrap();
    let project = Project::sync(
        "demo-gradle",
        "org/demo-gradle",
        "main",
        "0123456789abcdef0123456789abcdef01234567",
        Language::Java,
    );

    let gradle_dir = dir.path().join("gradle");
    fs::create_dir(&gradle_dir).unwrap();
    fs::write(
        gradle_dir.join("settings.gradle"),
        "rootProject.name = 'demo'\n",
    )
    .unwrap();
    fs::write(gradle_dir.join("build.gradle"), "plugins { id 'java' }\n").unwrap();
    vlie_test_support::write_executable(
        gradle_dir.join("gradlew"),
        "#!/bin/sh\necho 'gradle wrapper build failed' >&2\nexit 1\n",
    )
    .unwrap();

    let err = ensure_synced(&project, &gradle_dir, false).unwrap_err();
    assert!(
        matches!(err, vlie_sync_dispatch::SyncError::GradleFailed(_)),
        "expected GradleFailed, got {err:?}"
    );
    assert!(!gradle_dir.join(".vlie/project.json").exists());
}

#[cfg(unix)]
#[test]
fn sync_ensure_synced_recovers_from_corrupt_model_and_missing_archives() {
    let dir = tempfile::tempdir().unwrap();
    let project = Project::sync(
        "demo",
        "org/demo",
        "main",
        "0123456789abcdef0123456789abcdef01234567",
        Language::Java,
    );

    let mvn_dir = dir.path().join("mvn");
    fs::create_dir(&mvn_dir).unwrap();
    fs::write(
        mvn_dir.join("pom.xml"),
        "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId><artifactId>a</artifactId><version>1</version></project>\n",
    )
    .unwrap();
    vlie_test_support::write_executable(
        mvn_dir.join("mvnw"),
        "#!/bin/sh\necho 'maven resync failed' >&2\nexit 1\n",
    )
    .unwrap();

    // Corrupt `.vlie/project.json` triggers a from-scratch resync and deletes the corrupt file.
    fs::create_dir_all(mvn_dir.join(".vlie")).unwrap();
    fs::write(mvn_dir.join(".vlie/project.json"), "{not-json").unwrap();
    let err = ensure_synced(&project, &mvn_dir, false).unwrap_err();
    assert!(!mvn_dir.join(".vlie/project.json").exists(), "{err:#}");

    // Model naming a deleted jar outside the project is detected and triggers resync.
    fs::create_dir_all(mvn_dir.join(".vlie")).unwrap();
    fs::write(
        mvn_dir.join(".vlie/project.json"),
        r#"{"version":4,"modules":[{"id":":a","source_roots":[],"dependencies":[{"id":"g:a:1","group":"g","artifact":"a","version":"1","path":"/no/such/missing.jar","scope":"compile","direct":true}]}]}"#,
    )
    .unwrap();
    fs::write(stamp_path(&mvn_dir), project_stamp(&project)).unwrap();
    let loaded = vlie_sync_dispatch::load_project_config(&mvn_dir)
        .unwrap()
        .unwrap();
    let missing = missing_archives(&loaded, &mvn_dir);
    assert_eq!(missing, vec!["/no/such/missing.jar"]);
    assert!(ensure_synced(&project, &mvn_dir, false).is_err());

    // Build properties change the corpus sync stamp.
    const PROPS: &[BuildProperty] = &[BuildProperty {
        tool: vlie_sync_dispatch::BuildPropertyTool::Maven,
        name: "skipTests",
        value: "true",
        reason: "test",
    }];
    let prop_project = Project::sync(
        "demo",
        "org/demo",
        "main",
        "0123456789abcdef0123456789abcdef01234567",
        Language::Java,
    )
    .with_build_properties(PROPS);
    assert_ne!(project_stamp(&project), project_stamp(&prop_project));
}

#[test]
fn sync_fingerprint_covers_all_sync_dispatch_crates_and_existing_sources() {
    assert_eq!(SYNC_FINGERPRINT.len(), 32);
    assert!(
        SYNC_FINGERPRINT
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
        "unexpected SYNC_FINGERPRINT format: {SYNC_FINGERPRINT}"
    );

    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR")
        .unwrap_or_else(|_| env!("CARGO_MANIFEST_DIR").to_owned());
    let root = Path::new(&manifest_dir).join("../../..");
    let build_rs = fs::read_to_string(root.join("crates/tools/vlie-real-project-corpus/build.rs"))
        .expect("read build.rs");

    let start = build_rs
        .find("const SYNC_SOURCES")
        .expect("SYNC_SOURCES constant in build.rs");
    let array_body = &build_rs[start..];
    let open = array_body.find("&[").expect("SYNC_SOURCES opening &[") + 2;
    let close = array_body[open..]
        .find("];")
        .expect("SYNC_SOURCES closing ];");
    let mut entries = Vec::new();
    for line in array_body[open..open + close].lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix('"')
            && let Some((value, _)) = rest.split_once('"')
        {
            entries.push(value.to_owned());
        }
    }
    assert!(!entries.is_empty(), "SYNC_SOURCES parsed empty");

    let mut seen = BTreeSet::new();
    for entry in &entries {
        assert!(
            seen.insert(entry.as_str()),
            "duplicate SYNC_SOURCES entry: {entry}"
        );
        assert!(
            root.join(entry).exists(),
            "SYNC_SOURCES entry does not exist in workspace: {entry}"
        );
    }

    // Walk every `crates/workspace/*` path dependency from `vlie-sync-dispatch`.
    let mut sync_crates = BTreeSet::new();
    let mut queue = vec!["vlie-sync-dispatch".to_owned()];
    while let Some(crate_name) = queue.pop() {
        if !sync_crates.insert(crate_name.clone()) {
            continue;
        }
        let cargo_toml = fs::read_to_string(
            root.join("crates/workspace")
                .join(&crate_name)
                .join("Cargo.toml"),
        )
        .unwrap_or_else(|e| panic!("reading Cargo.toml for {crate_name}: {e}"));
        let mut in_deps = false;
        for line in cargo_toml.lines().map(str::trim) {
            if line.starts_with('[') {
                in_deps = line == "[dependencies]";
                continue;
            }
            if !in_deps {
                continue;
            }
            if let Some((_, after_path)) = line.split_once("path = \"../")
                && let Some((dep, _)) = after_path.split_once('"')
                && !dep.contains('/')
            {
                queue.push(dep.to_owned());
            }
        }
    }

    for crate_name in &sync_crates {
        let manifest = format!("crates/workspace/{crate_name}/Cargo.toml");
        let src = format!("crates/workspace/{crate_name}/src");
        assert!(
            seen.contains(manifest.as_str()),
            "build.rs SYNC_SOURCES is missing {manifest}"
        );
        assert!(
            seen.contains(src.as_str()),
            "build.rs SYNC_SOURCES is missing {src}"
        );
    }
    assert!(
        seen.contains("tools/vlie-capture"),
        "build.rs SYNC_SOURCES is missing tools/vlie-capture"
    );
}

#[test]
fn download_head_returns_none_outside_git_and_ensure_snapshot_rejects_bad_repo() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(head(dir.path()), None);
    let snap = dir.path().join("snap");
    assert!(ensure_snapshot(&snap, "/no/such/repo.git", "deadbeef", Model::Sync).is_err());
}
