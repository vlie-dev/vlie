// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::Command;

use serde_json::Value;

#[test]
fn doctor_reports_an_untrusted_stale_maven_workspace_without_writing() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let workspace = root.join("workspace");
    fs::create_dir_all(workspace.join(".vlie")).unwrap();
    fs::create_dir_all(root.join("jdk/lib")).unwrap();
    fs::create_dir_all(root.join("cache/vlie/stubs/format-1")).unwrap();
    fs::write(root.join("jdk/lib/modules"), "invalid image").unwrap();
    fs::write(root.join("kotlin-stdlib.jar"), []).unwrap();
    fs::write(root.join("cache/vlie/stubs/format-1/data.mdb"), [0; 7]).unwrap();
    fs::write(root.join(".vlie.toml"), "").unwrap();
    fs::write(workspace.join("pom.xml"), "<project/>").unwrap();
    let model = r#"{"version":3,"writer_version":"0.0.2","build_system":"maven",
        "modules":[],"build_files":{},"failed_builds":[{"path":"nested","error":"broken"}]}"#;
    fs::write(workspace.join(".vlie/project.json"), model).unwrap();

    let run = |args: &[&str]| {
        let output = Command::new(super::vlie_bin())
            .current_dir(&root)
            .args(["doctor", "--project", "workspace"])
            .args(args)
            .env("JAVA_HOME", root.join("jdk"))
            .env("KOTLIN_STDLIB", root.join("kotlin-stdlib.jar"))
            .env("PATH", "")
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("XDG_CACHE_HOME", root.join("cache"))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let encoded_root = serde_json::to_string(&root.to_string_lossy()).unwrap();
    let normalized = run(&["--format", "json"])
        .replace(encoded_root.trim_matches('"'), "$ROOT")
        .replace(r"\\", "/");
    let report: Value = serde_json::from_str(&normalized).unwrap();
    let snapshot: Value = serde_json::from_str(include_str!("doctor_cli.json")).unwrap();
    assert_eq!(report, snapshot);

    let text = run(&[]);
    assert!(text.contains("Workspace trust [warning]"));
    assert!(text.contains("Model [warning]"));
    assert!(text.contains("vlie sync --trust"));
    assert_eq!(
        fs::read_to_string(workspace.join(".vlie/project.json")).unwrap(),
        model
    );
    assert_eq!(fs::read_dir(workspace.join(".vlie")).unwrap().count(), 1);
    assert!(!root.join("config").exists());
    assert_eq!(
        fs::read_dir(root.join("cache/vlie/stubs/format-1"))
            .unwrap()
            .count(),
        1
    );
}

#[cfg(unix)]
#[test]
fn doctor_inspects_an_executable_wrapper_in_a_trusted_workspace_without_running_it() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = tempfile::tempdir().unwrap();
    let workspace = fixture.path().join("workspace");
    let config = fixture.path().join("config");
    fs::create_dir(&workspace).unwrap();
    fs::write(workspace.join("settings.gradle.kts"), "").unwrap();
    let wrapper = workspace.join("gradlew");
    fs::write(&wrapper, "#!/bin/sh\n: > ran-wrapper\n").unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    let shims = fixture.path().join("shims");
    fs::create_dir(&shims).unwrap();
    let java = shims.join("java");
    fs::write(&java, "#!/bin/sh\n: > ran-java\n").unwrap();
    fs::set_permissions(&java, fs::Permissions::from_mode(0o755)).unwrap();
    vlie_project::trust::trust_workspace_in(&workspace, Some(&config.join("vlie"))).unwrap();

    let run = || {
        let output = Command::new(super::vlie_bin())
            .current_dir(&workspace)
            .args(["doctor", "--format", "json"])
            .env("PATH", &shims)
            .env_remove("JAVA_HOME")
            .env("XDG_CONFIG_HOME", &config)
            .env("XDG_CACHE_HOME", fixture.path().join("cache"))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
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
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o644)).unwrap();
    let report = run();
    assert_eq!(report["build_tool"]["readiness"], "not_launchable");
    assert_eq!(
        wrapper.metadata().unwrap().permissions().mode() & 0o777,
        0o644
    );
    assert!(!workspace.join("ran-wrapper").exists());
    assert!(!workspace.join("ran-java").exists());
    assert!(!workspace.join(".vlie").exists());
    assert!(!fixture.path().join("cache").exists());
}
