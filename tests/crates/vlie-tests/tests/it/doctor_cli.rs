// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

fn write_stdlib(path: &Path) {
    // A minimal JVM class with the binary name kotlin.Unit.
    let class = b"\xca\xfe\xba\xbe\x00\x00\x00\x34\x00\x05\x01\x00\x0bkotlin/Unit\x07\x00\x01\x01\x00\x10java/lang/Object\x07\x00\x03\x00\x31\x00\x02\x00\x04\x00\x00\x00\x00\x00\x00\x00\x00";
    let mut jar = zip::ZipWriter::new(fs::File::create(path).unwrap());
    jar.start_file(
        "kotlin/Unit.class",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    jar.write_all(class).unwrap();
    jar.finish().unwrap();
}

#[derive(Debug, PartialEq, Eq)]
struct Entry {
    bytes: Option<Vec<u8>>,
    permissions: fs::Permissions,
    link_target: Option<PathBuf>,
}

fn contents(root: &Path) -> BTreeMap<PathBuf, Entry> {
    let mut snapshot = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in dir.read_dir().unwrap() {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            let path = entry.path();
            let bytes = if kind.is_dir() {
                pending.push(path.clone());
                None
            } else if kind.is_file() {
                Some(fs::read(&path).unwrap())
            } else {
                assert!(kind.is_symlink(), "{path:?}");
                None
            };
            let link_target = kind.is_symlink().then(|| fs::read_link(&path).unwrap());
            snapshot.insert(
                path,
                Entry {
                    bytes,
                    link_target,
                    permissions: entry.metadata().unwrap().permissions(),
                },
            );
        }
    }
    snapshot
}

fn doctor(directory: &Path, fixture: &Path) -> Command {
    let mut command = super::vlie_command();
    command
        .current_dir(directory)
        .arg("doctor")
        .env("XDG_CONFIG_HOME", fixture.join("config"))
        .env("XDG_CACHE_HOME", fixture.join("cache"))
        .env_remove("VLIE_DAEMON_ENABLED")
        .env_remove("VLIE_DAEMON_IDLE_TIMEOUT_SECS")
        .env_remove("VLIE_DAEMON_IDLE_SECS")
        .env_remove("VLIE_DAEMON_MAX_MEMORY_MB")
        .env_remove("VLIE_DAEMON_ADDRESS")
        .env_remove("VLIE_DAEMON_ADDR")
        .env_remove("VLIE_DAEMON_LOG_LEVEL")
        .env_remove("VLIE_LOG")
        .env_remove("RUST_LOG")
        .env("HOME", fixture.join("home"))
        .env_remove("MAVEN_OPTS")
        .env_remove("MAVEN_ARGS")
        .env_remove("JAVA_TOOL_OPTIONS");
    for name in [
        "GRADLE_USER_HOME",
        "GRADLE_OPTS",
        "GRADLE_HOME",
        "JAVA_OPTS",
    ] {
        command.env_remove(name);
    }
    for name in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
        command
            .env_remove(name)
            .env_remove(name.to_ascii_lowercase());
    }
    command
}

fn output(command: &mut Command) -> String {
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn json(command: &mut Command) -> Value {
    serde_json::from_str(&output(command.args(["--format", "json"]))).unwrap()
}

#[test]
fn doctor_reports_an_untrusted_stale_maven_workspace_without_writing() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let workspace = root.join("workspace");
    fs::create_dir_all(workspace.join(".vlie")).unwrap();
    fs::create_dir_all(root.join("jdk/lib")).unwrap();
    fs::create_dir_all(root.join("cache/vlie/stubs/format-4")).unwrap();
    fs::write(root.join("jdk/lib/modules"), "invalid image").unwrap();
    write_stdlib(&root.join("kotlin-stdlib.jar"));
    fs::write(root.join("cache/vlie/stubs/format-4/data.mdb"), [0; 7]).unwrap();
    fs::write(root.join(".vlie.toml"), "").unwrap();
    fs::write(workspace.join("pom.xml"), "<project/>").unwrap();
    let model = r#"{"version":3,"writer_version":"0.0.2","build_system":"maven",
        "modules":[],"build_files":{},"failed_builds":[{"path":"nested","error":"broken"}]}"#;
    fs::write(workspace.join(".vlie/project.json"), model).unwrap();

    let before = contents(&root);
    let run = |args: &[&str]| {
        output(
            doctor(&root, &root)
                .args(["--project", "workspace"])
                .args(args)
                .env("JAVA_HOME", root.join("jdk"))
                .env("KOTLIN_STDLIB", root.join("kotlin-stdlib.jar"))
                .env("PATH", ""),
        )
    };
    let encoded_root = serde_json::to_string(&root.to_string_lossy()).unwrap();
    let normalized = run(&["--format", "json"])
        .replace(encoded_root.trim_matches('"'), "$ROOT")
        .replace(r"\\", "/");
    let mut report: Value = serde_json::from_str(&normalized).unwrap();
    let format = format!("/format-{}", vlie_store::STORE_FORMAT_VERSION);
    let path = report["workspace_store"]["path"].as_str().unwrap();
    let name = path
        .strip_prefix("$ROOT/cache/vlie/repos/")
        .unwrap()
        .strip_suffix(format.as_str())
        .unwrap();
    let (group, salt) = name.split_once('/').unwrap();
    for (digest, digits) in [(group, 64), (salt, 16)] {
        assert_eq!(digest.len(), digits);
        assert!(digest.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }
    report["workspace_store"]["path"] = "$ROOT/cache/vlie/repos/$GROUP/$SALT/format-4".into();
    let snapshot: Value = serde_json::from_str(include_str!("doctor_cli.json")).unwrap();
    assert_eq!(report, snapshot);

    let text = run(&[]);
    for (key, title) in [
        ("analysis_jdk", "Analysis JDK"),
        ("sync_jdk", "Sync JDK"),
        ("kotlin_stdlib", "Kotlin stdlib"),
        ("build_tool", "Build tool"),
        ("network", "Downloads"),
        ("trust", "Workspace trust"),
        ("model", "Model"),
        ("workspace_store", "Workspace store"),
        ("library_store", "Shared library store"),
        ("configuration", "Configuration"),
        ("daemon", "Daemon configuration"),
    ] {
        let section = &report[key];
        assert!(text.contains(&format!(
            "{title} [{}] {}",
            section["status"].as_str().unwrap(),
            section["summary"].as_str().unwrap()
        )));
        if let Some(hint) = section["hint"].as_str() {
            assert!(text.contains(&format!("Fix: {hint}")));
        }
    }
    assert!(text.contains("writer version: 0.0.2"));
    assert_eq!(contents(&root), before);
}

#[cfg(unix)]
fn launcher(path: &Path, sentinel: &Path) {
    let quoted = sentinel.to_str().unwrap().replace('\'', "'\"'\"'");
    vlie_test_support::write_executable(path, format!("#!/bin/sh\n: > '{quoted}'\n")).unwrap();
}

/// REQ-1140: the proxy a project's own `gradle.properties` configures applies
/// though the user has a file of their own, and no credential is printed.
#[test]
fn doctor_reports_the_configured_proxy_and_its_file() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let workspace = root.join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    fs::create_dir_all(root.join("home/.gradle")).unwrap();
    fs::write(workspace.join("settings.gradle"), "").unwrap();
    let project = workspace.join("gradle.properties");
    fs::write(
        &project,
        "systemProp.https.proxyHost=project-proxy\nsystemProp.https.proxyPort=3128\n\
         systemProp.https.proxyPassword=pr0ject-s3cret\n",
    )
    .unwrap();
    let user = root.join("home/.gradle/gradle.properties");
    fs::write(&user, "repoPassword=us3r-s3cret\n").unwrap();
    let run = |format: &str| {
        output(
            doctor(&workspace, &root)
                .args(["--format", format])
                .env("HTTPS_PROXY", "http://me:env-s3cret@env-proxy:8080"),
        )
    };
    let text = run("json") + &run("text");
    assert!(!text.contains("s3cret"), "{text}");
    let report: Value = serde_json::from_str(&run("json")).unwrap();
    let network = &report["network"];
    assert_eq!(network["status"], "ok", "{network}");
    assert_eq!(network["proxy"], "project-proxy:3128");
    assert_eq!(network["proxy_source"], project.to_string_lossy().as_ref());
    assert_eq!(network["settings_file"], user.to_string_lossy().as_ref());
    assert_eq!(network["proxy_variable"], "env-proxy:8080");
}

#[cfg(unix)]
#[test]
fn doctor_checks_wrapper_access_and_build_launcher_jvm_without_executing_them() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let workspace = root.join("workspace");
    fs::create_dir(&workspace).unwrap();
    fs::write(workspace.join("settings.gradle.kts"), "").unwrap();
    let wrapper = workspace.join("gradlew");
    launcher(&wrapper, &root.join("ran-wrapper"));
    let shims = root.join("shims");
    fs::create_dir(&shims).unwrap();
    let java = shims.join("java");
    launcher(&java, &root.join("ran-java"));
    vlie_sync_dispatch::trust::trust_workspace_in(&workspace, Some(&root.join("config/vlie")))
        .unwrap();

    let run = || {
        json(
            doctor(&workspace, &root)
                .env("PATH", &shims)
                .env_remove("JAVA_HOME"),
        )
    };
    let before = contents(&root);
    let report = run();
    assert_eq!(report["trust"]["trusted"], true);
    assert_eq!(report["sync_jdk"]["status"], "warning");
    assert_eq!(
        report["sync_jdk"]["launcher"],
        java.to_string_lossy().as_ref()
    );
    assert_eq!(report["build_tool"]["tool"], "gradle");
    assert_eq!(report["build_tool"]["readiness"], "launchable");
    assert_eq!(report["build_tool"]["execution_verified"], false);
    assert_eq!(contents(&root), before);

    // Other-execute does not grant access to the owner. Root can execute any
    // file with an execute bit, so the root fixture uses no execute bits.
    let uid = Command::new("id").arg("-u").output().unwrap();
    assert!(uid.status.success());
    let denied = if uid.stdout.starts_with(b"0\n") {
        0o644
    } else {
        0o601
    };
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(denied)).unwrap();
    let before = contents(&root);
    assert_eq!(run()["build_tool"]["readiness"], "not_launchable");
    assert_eq!(contents(&root), before);

    fs::remove_file(&wrapper).unwrap();
    launcher(&shims.join("gradle"), &root.join("ran-system-gradle"));
    let jdk = root.join("path-jdk");
    fs::create_dir_all(jdk.join("bin")).unwrap();
    fs::write(jdk.join("release"), "JAVA_VERSION=\"21\"\n").unwrap();
    launcher(&jdk.join("bin/java"), &root.join("ran-path-java"));
    launcher(&jdk.join("bin/javac"), &root.join("ran-path-javac"));
    fs::remove_file(&java).unwrap();
    std::os::unix::fs::symlink(jdk.join("bin/java"), &java).unwrap();
    let path = std::env::join_paths([&shims, &jdk.join("bin")]).unwrap();
    let invalid = root.join("bad-home");
    let before = contents(&root);
    // Capture discovery can fall back to the real PATH JDK. The Gradle
    // launcher still receives the configured, unusable JAVA_HOME.
    let report = json(
        doctor(&workspace, &root)
            .env("PATH", &path)
            .env("JAVA_HOME", &invalid),
    );
    assert_eq!(report["sync_jdk"]["status"], "error");
    assert_eq!(
        report["sync_jdk"]["path"],
        invalid.to_string_lossy().as_ref()
    );
    assert!(
        report["sync_jdk"]["hint"]
            .as_str()
            .unwrap()
            .contains("JAVA_HOME")
    );
    assert_eq!(
        report["build_tool"]["system_launcher"],
        shims.join("gradle").to_str().unwrap()
    );
    assert_eq!(report["build_tool"]["execution_verified"], false);
    for marker in ["ran-system-gradle", "ran-path-java", "ran-path-javac"] {
        assert!(!root.join(marker).exists());
    }
    let report = json(
        doctor(&workspace, &root)
            .env("PATH", path)
            .env_remove("JAVA_HOME"),
    );
    assert_eq!(report["sync_jdk"]["status"], "ok");
    assert_eq!(report["sync_jdk"]["path"], jdk.to_str().unwrap());
    assert_eq!(contents(&root), before);
}

#[test]
fn doctor_reports_config_selection_and_errors_and_the_legacy_writer() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let workspace = root.join("workspace");
    fs::create_dir_all(workspace.join(".vlie")).unwrap();
    fs::write(
        workspace.join(".vlie/project.json"),
        r#"{"version":2,"modules":[]}"#,
    )
    .unwrap();

    let report = json(&mut doctor(&workspace, &root));
    assert_eq!(
        report["configuration"]["summary"],
        "Using default configuration."
    );
    assert!(report["configuration"]["path"].is_null());
    assert_eq!(report["model"]["freshness"], "stale");
    assert_eq!(report["model"].get("writer_version"), Some(&Value::Null));
    assert!(output(&mut doctor(&workspace, &root)).contains("writer version: unknown"));

    let ancestor = root.join(".vlie.toml");
    fs::write(&ancestor, "broken = [").unwrap();
    let report = json(&mut doctor(&workspace, &root));
    assert_eq!(report["configuration"]["status"], "error");
    assert_eq!(report["configuration"]["path"], ancestor.to_str().unwrap());
    assert!(report["configuration"]["error"].as_str().is_some());
    let explicit = root.join("explicit.toml");
    fs::write(&explicit, "").unwrap();
    let report = json(doctor(&workspace, &root).arg("--config").arg(&explicit));
    assert_eq!(report["configuration"]["status"], "ok");
    assert_eq!(report["configuration"]["path"], explicit.to_str().unwrap());
}

#[test]
fn doctor_distinguishes_unusable_and_missing_kotlin_archives() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    fs::create_dir(root.join(".vlie")).unwrap();
    let fallback = root.join("kotlin-stdlib.jar");
    fs::write(&fallback, []).unwrap();
    let missing = root.join("missing-stdlib.jar");
    let model = serde_json::json!({
        "version": 3,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "modules": [],
        "jar_pool": [{
            "id": "stdlib", "group": "org.jetbrains.kotlin", "artifact": "kotlin-stdlib",
            "version": "2.4.20", "path": missing
        }]
    });
    fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();

    let run = || json(doctor(&root, &root).env("KOTLIN_STDLIB", &fallback));
    let invalid = run();
    assert_eq!(invalid["kotlin_stdlib"]["status"], "error");
    assert_eq!(
        invalid["kotlin_stdlib"]["fallback_availability"],
        "unusable"
    );
    assert_eq!(
        invalid["kotlin_stdlib"]["model_jars"][0]["availability"],
        "missing"
    );
    write_stdlib(&fallback);
    let valid = run();
    assert_eq!(valid["kotlin_stdlib"]["status"], "warning");
    assert_eq!(valid["kotlin_stdlib"]["fallback_availability"], "readable");
    assert!(
        valid["kotlin_stdlib"]["hint"]
            .as_str()
            .unwrap()
            .contains("vlie sync")
    );
}

#[test]
fn doctor_reports_each_effective_daemon_setting() {
    let fixture = tempfile::tempdir().unwrap();
    let config = fixture.path().join("config/vlie");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("config.toml"), "[daemon]\nenabled = false\nidle_timeout_secs = 12\nmax_memory_mb = 512\naddress = 'unix:///file'\nlog_level = 'info'\n").unwrap();
    std::fs::write(
        fixture.path().join(".vlie.toml"),
        "[daemon]\nenabled = true\nidle_timeout_secs = 99\n",
    )
    .unwrap();
    let text = output(&mut doctor(fixture.path(), fixture.path()));
    assert!(
        text.contains("[daemon] in workspace configuration is ignored"),
        "{text}"
    );
    let report = json(
        doctor(fixture.path(), fixture.path())
            .env_remove("VLIE_NO_DAEMON")
            .env("VLIE_DAEMON_ENABLED", "true")
            .env("VLIE_DAEMON_MAX_MEMORY_MB", "1024"),
    );
    assert_eq!(report["configuration"]["status"], "warning");
    assert!(
        report["configuration"]["summary"]
            .as_str()
            .unwrap()
            .contains("[daemon]")
    );
    let daemon = &report["daemon"];
    assert_eq!(daemon["enabled"], true);
    assert_eq!(daemon["idle_timeout_secs"], 12);
    assert_eq!(daemon["max_memory_mb"], 1024);
    assert_eq!(daemon["address"], "unix:///file");
    assert_eq!(daemon["log_level"], "info");
}
