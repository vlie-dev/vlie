// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use vlie_binary_archives::{JdkSource, check_jdk_readable};
use vlie_sync_dispatch::sync::{Launcher, LauncherInspection, ModelInspection};
use vlie_sync_dispatch::{BuildSystem, Freshness, ProjectConfig};
use vlied_output::doctor::{
    JdkDiscovery, analysis_platform, build_tool, configuration, model_section, network, store_size,
    workspace_store, write_report,
};

#[test]
fn workspace_store_report_marks_an_unconfirmed_jdk_path() {
    let cache = tempfile::tempdir().unwrap();
    let path = cache.path().join("index");
    let report = workspace_store(&path, true);
    assert_eq!(report.details["platform_default_unconfirmed"], true);
    assert_eq!(report.details["size_bytes"], 0);
    assert!(!path.exists());
    assert_eq!(
        workspace_store(&path, false).details["platform_default_unconfirmed"],
        false
    );
}

#[test]
fn cli_report_finds_no_jdk_in_an_empty_search_environment() {
    use clap::Parser as _;

    let fixture = tempfile::tempdir().unwrap();
    let args = vlie::cli::Cli::try_parse_from([
        "vlie",
        "doctor",
        "--format",
        "json",
        "--project",
        fixture.path().to_str().unwrap(),
    ])
    .unwrap();
    let Some(vlie::cli::Commands::Doctor { project }) = args.command else {
        panic!("expected doctor subcommand");
    };
    let discovery = JdkDiscovery {
        analysis: |root| {
            vlie_binary_archives::JdkSearch {
                java_home: Some(root.join("missing-home")),
                unix_roots: &[root.join("empty-installations")],
                path: Some(root.as_os_str().to_os_string()),
                ..Default::default()
            }
            .inspect()
        },
        launcher: |root, _| {
            vlie_sync_dispatch::sync::inspect_launcher_jvm_in(root, None, Some(root.as_os_str()))
        },
    };
    let mut bytes = Vec::new();
    write_report(
        &project,
        args.config.as_deref(),
        args.format,
        &discovery,
        &mut bytes,
    )
    .unwrap();
    let report: Value = serde_json::from_slice(&bytes).unwrap();
    for section in ["analysis_jdk", "sync_jdk"] {
        assert_eq!(report[section]["status"], "error");
        assert!(report[section]["path"].is_null());
        assert!(
            report[section]["hint"]
                .as_str()
                .unwrap()
                .contains("JAVA_HOME")
        );
    }
}

#[test]
fn store_size_sums_nested_files_and_returns_none_when_missing() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("absent");
    assert_eq!(store_size(&missing).unwrap(), None);

    let root = dir.path().join("store");
    let nested = root.join("sub/deep");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(root.join("a.bin"), b"12345").unwrap();
    std::fs::write(nested.join("b.bin"), b"6789").unwrap();
    assert_eq!(store_size(&root).unwrap(), Some(9));
}

#[test]
fn model_section_reports_newer_schema_failed_builds_and_corrupt_json() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".vlie")).unwrap();
    std::fs::write(dir.path().join(".vlie/project.json"), "{not valid json").unwrap();
    let corrupt = model_section(&vlie_sync_dispatch::sync::inspect_model(dir.path()));
    assert_eq!(corrupt.status.label(), "error");
    assert_eq!(corrupt.details["freshness"], "invalid");
    assert!(corrupt.details["error"].is_string());

    let newer: ProjectConfig =
        serde_json::from_value(json!({ "version": 999, "modules": [] })).unwrap();
    let newer_section = model_section(&ModelInspection {
        path: dir.path().join(".vlie/project.json"),
        model: Ok(Some(newer)),
        writer_version: Some("9.9.9".into()),
        freshness: Some(Freshness::Current),
        last_sync_failure: None,
    });
    assert_eq!(newer_section.status.label(), "warning");
    assert_eq!(newer_section.summary, "Model uses a newer schema.");

    let failed: ProjectConfig = serde_json::from_value(json!({
        "version": vlie_sync_dispatch::sync::PROJECT_CONFIG_VERSION,
        "failed_builds": [{ "path": "sub", "error": "build failed" }],
        "modules": [],
    }))
    .unwrap();
    let failed_section = model_section(&ModelInspection {
        path: dir.path().join(".vlie/project.json"),
        model: Ok(Some(failed)),
        writer_version: None,
        freshness: Some(Freshness::Current),
        last_sync_failure: None,
    });
    assert_eq!(failed_section.status.label(), "warning");
    assert_eq!(
        failed_section.summary,
        "Model is current but a build reported a failure."
    );
}

#[test]
fn build_tool_handles_bazel_and_unknown_workspaces() {
    let bazel = build_tool(LauncherInspection {
        system: BuildSystem::Bazel,
        launcher: Ok(Some(Launcher::System(std::path::PathBuf::from(
            "/usr/bin/bazel",
        )))),
    });
    assert_eq!(bazel.status.label(), "ok");
    assert_eq!(bazel.details["tool"], "bazel");
    assert_eq!(bazel.details["readiness"], "launchable");

    let unknown = build_tool(LauncherInspection {
        system: BuildSystem::Unknown,
        launcher: Ok(None),
    });
    assert_eq!(unknown.status.label(), "warning");
    assert_eq!(
        unknown.summary,
        "No Gradle, Maven, or Bazel workspace detected."
    );
    assert!(unknown.details["tool"].is_null());
}

#[test]
fn network_skips_proxy_warning_for_bazel_and_unknown() {
    let dir = tempfile::tempdir().unwrap();
    let unknown = network(dir.path(), BuildSystem::Unknown);
    assert_eq!(unknown.status.label(), "ok");
    assert_eq!(unknown.summary, "No build tool downloads.");

    let bazel = network(dir.path(), BuildSystem::Bazel);
    assert_eq!(bazel.status.label(), "ok");
}

#[test]
fn configuration_warns_when_daemon_section_is_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let config_path = dir.path().join(".vlie.toml");
    std::fs::write(&config_path, "[daemon]\nenabled = false\n").unwrap();
    let section = configuration(dir.path(), Some(&config_path));
    assert_eq!(section.status.label(), "warning");
    assert_eq!(
        section.summary,
        "[daemon] in workspace configuration is ignored."
    );
}

#[test]
fn analysis_platform_records_unreadable_jdk_error() {
    let dir = tempfile::tempdir().unwrap();
    let bad_image = dir.path().join("modules");
    std::fs::write(&bad_image, b"not a valid jimage").unwrap();
    let jdk = JdkSource::JImage {
        path: bad_image.clone(),
    };
    assert!(check_jdk_readable(&jdk).is_err());

    let section = analysis_platform(&jdk, Some("JAVA_HOME"));
    assert_eq!(section.status.label(), "error");
    assert_eq!(section.summary, "Analysis JDK image is unreadable.");
    assert!(section.hint.unwrap().contains("JAVA_HOME"));
    assert_eq!(section.details["origin"], "JAVA_HOME");
    assert_eq!(
        section.details["path"],
        bad_image.to_string_lossy().into_owned()
    );
    let error = section.details["error"].as_str().expect("error detail");
    assert!(!error.is_empty());
}
