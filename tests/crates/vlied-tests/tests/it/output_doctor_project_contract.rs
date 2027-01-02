// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API contract tests for `vlied_output::doctor` and
//! `vlied_output::project_cli`.

use std::fmt;
use std::io::{self, Read as _, Write};
use std::path::PathBuf;

use serde_json::{Value, json};
use vlie::cli::OutputFormat;
use vlie_binary_archives::JdkSource;
use vlie_sync_dispatch::sync::{Launcher, LauncherInspection, LauncherJvm, ModelInspection};
use vlie_sync_dispatch::{
    BuildSystem, Freshness, InputChange, ProjectConfig, StaleInput, SyncError,
};
use vlied_output::doctor::{
    JdkDiscovery, Report, Status, analysis_platform, build_tool, configuration, model_section,
    network, run as doctor_run, store_size, workspace_store, write_report,
};
use vlied_output::project_cli::{
    SyncReporting, ensure_model_current, format_error_chain, plain, report_explicit_sync_failure,
    report_failure, report_incomplete, report_sync_failure, resolve_dir, trust,
};
use vlied_output::streams::set_stdout;

struct FailingWriter;
impl Write for FailingWriter {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed"))
    }
    fn flush(&mut self) -> io::Result<()> {
        Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed"))
    }
}

#[derive(Debug)]
struct NestedError {
    message: &'static str,
    cause: Option<Box<NestedError>>,
}

impl fmt::Display for NestedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message)
    }
}

impl std::error::Error for NestedError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.cause
            .as_deref()
            .map(|c| c as &(dyn std::error::Error + 'static))
    }
}

#[test]
fn doctor_run_and_write_report_render_text_and_json_and_handle_errors() {
    let dir = tempfile::tempdir().expect("tempdir");

    // Non-existent path -> exit code 2.
    assert_eq!(
        doctor_run(&dir.path().join("missing"), None, OutputFormat::Text),
        2
    );

    // Regular file (not directory) -> exit code 2.
    let file = dir.path().join("plain.txt");
    std::fs::write(&file, "x").expect("write file");
    assert_eq!(doctor_run(&file, None, OutputFormat::Text), 2);

    // Valid directory via redirected stdout works for Text and Json.
    let (mut reader, writer) = io::pipe().expect("pipe");
    let code = {
        let _scope = set_stdout(writer);
        doctor_run(dir.path(), None, OutputFormat::Text)
    };
    assert_eq!(code, 0);
    let mut text = String::new();
    reader.read_to_string(&mut text).expect("read text");
    assert!(text.contains("Workspace: "), "{text}");
    assert!(text.contains("Analysis JDK ["), "{text}");
    assert!(text.contains("Daemon configuration ["), "{text}");

    let (mut j_reader, j_writer) = io::pipe().expect("pipe");
    let j_code = {
        let _scope = set_stdout(j_writer);
        doctor_run(dir.path(), None, OutputFormat::Json)
    };
    assert_eq!(j_code, 0);
    let mut json_text = String::new();
    j_reader.read_to_string(&mut json_text).expect("read json");
    let parsed: Value = serde_json::from_str(&json_text).expect("valid doctor JSON");
    assert!(parsed["workspace"].is_string());

    // Closed stdout pipe returns exit code 2.
    let (closed_r, closed_w) = io::pipe().expect("pipe");
    drop(closed_r);
    let _scope = set_stdout(closed_w);
    assert_eq!(doctor_run(dir.path(), None, OutputFormat::Text), 2);
}

#[test]
fn doctor_report_write_text_formats_null_sentinels_hints_and_propagates_io_errors() {
    let dir = tempfile::tempdir().expect("tempdir");
    let discovery = JdkDiscovery {
        analysis: |_| (JdkSource::Unknown, None),
        launcher: |_, _| LauncherJvm::Missing,
    };

    let report = Report::inspect(dir.path(), None, &discovery);
    let mut text_buf = Vec::new();
    report.write_text(&mut text_buf).expect("write text");
    let text = String::from_utf8(text_buf).expect("utf8");
    assert!(text.contains("Workspace: "), "{text}");
    assert!(text.contains("Analysis JDK [error]"), "{text}");
    assert!(text.contains("Sync JDK [error]"), "{text}");
    assert!(text.contains("address: local"), "{text}");
    assert!(text.contains("Fix: "), "{text}");

    // `write_report` propagates writer I/O failures in both Text and Json formats.
    assert!(
        write_report(
            dir.path(),
            None,
            OutputFormat::Text,
            &discovery,
            FailingWriter
        )
        .is_err()
    );
    assert!(
        write_report(
            dir.path(),
            None,
            OutputFormat::Json,
            &discovery,
            FailingWriter
        )
        .is_err()
    );

    // `Status::label` covers all three variants.
    assert_eq!(Status::Ok.label(), "ok");
    assert_eq!(Status::Warning.label(), "warning");
    assert_eq!(Status::Error.label(), "error");
}

#[test]
fn doctor_sections_cover_build_tools_models_stores_network_and_configuration() {
    let dir = tempfile::tempdir().expect("tempdir");

    // `analysis_platform` when JDK is missing.
    let no_jdk = analysis_platform(&JdkSource::Unknown, None);
    assert_eq!(no_jdk.status.label(), "error");
    assert!(no_jdk.hint.is_some());

    // `build_tool` across Wrapper (launchable/not), System, None, and Err.
    let wrap_ok = build_tool(LauncherInspection {
        system: BuildSystem::Gradle,
        launcher: Ok(Some(Launcher::Wrapper {
            path: PathBuf::from("./gradlew"),
            launchable: true,
        })),
    });
    assert_eq!(wrap_ok.status.label(), "ok");
    assert_eq!(wrap_ok.details["readiness"], "launchable");

    let wrap_noexec = build_tool(LauncherInspection {
        system: BuildSystem::Gradle,
        launcher: Ok(Some(Launcher::Wrapper {
            path: PathBuf::from("./gradlew"),
            launchable: false,
        })),
    });
    assert_eq!(wrap_noexec.status.label(), "error");
    assert!(wrap_noexec.hint.is_some());

    let sys_mvn = build_tool(LauncherInspection {
        system: BuildSystem::Maven,
        launcher: Ok(Some(Launcher::System(PathBuf::from("/usr/bin/mvn")))),
    });
    assert_eq!(sys_mvn.status.label(), "ok");
    assert_eq!(sys_mvn.details["tool"], "maven");

    for sys in [BuildSystem::Gradle, BuildSystem::Maven, BuildSystem::Bazel] {
        let missing = build_tool(LauncherInspection {
            system: sys,
            launcher: Ok(None),
        });
        assert_eq!(missing.status.label(), "error", "sys={sys:?}");
        assert!(missing.hint.is_some());
    }

    let err_launcher = build_tool(LauncherInspection {
        system: BuildSystem::Maven,
        launcher: Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied")),
    });
    assert_eq!(err_launcher.status.label(), "error");

    // `network` for Gradle and Maven in a clean workspace.
    for sys in [BuildSystem::Gradle, BuildSystem::Maven] {
        let sec = network(dir.path(), sys);
        assert!(matches!(sec.status.label(), "ok" | "warning"));
    }

    // `model_section`: missing, healthy, stale, and cached failure.
    let absent = model_section(&ModelInspection {
        path: dir.path().join(".vlie/project.json"),
        model: Ok(None),
        writer_version: None,
        freshness: None,
        last_sync_failure: None,
    });
    assert_eq!(absent.status.label(), "warning");

    let healthy_cfg: ProjectConfig = serde_json::from_value(json!({
        "version": vlie_sync_dispatch::sync::PROJECT_CONFIG_VERSION,
        "modules": [],
    }))
    .unwrap();
    let healthy = model_section(&ModelInspection {
        path: dir.path().join(".vlie/project.json"),
        model: Ok(Some(healthy_cfg.clone())),
        writer_version: None,
        freshness: Some(Freshness::Current),
        last_sync_failure: None,
    });
    assert_eq!(healthy.status.label(), "ok");

    let stale = model_section(&ModelInspection {
        path: dir.path().join(".vlie/project.json"),
        model: Ok(Some(healthy_cfg.clone())),
        writer_version: Some("0.0.5".into()),
        freshness: Some(Freshness::Stale {
            changed: vec![StaleInput {
                path: PathBuf::from("pom.xml"),
                change: InputChange::Changed,
            }],
        }),
        last_sync_failure: None,
    });
    assert_eq!(stale.status.label(), "warning");

    let cached_fail = model_section(&ModelInspection {
        path: dir.path().join(".vlie/project.json"),
        model: Ok(Some(healthy_cfg)),
        writer_version: None,
        freshness: Some(Freshness::Current),
        last_sync_failure: Some("build failed".to_owned()),
    });
    assert_eq!(cached_fail.status.label(), "warning");

    // `workspace_store` and `store_size`: populated dir, regular file error, and symlink skip.
    let store_base = dir.path().join("ws_store");
    let format_dir = store_base.join(format!("format-{}", vlie_store::STORE_FORMAT_VERSION));
    std::fs::create_dir_all(&format_dir).unwrap();
    std::fs::write(format_dir.join("data.mdb"), b"abcdef").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(format_dir.join("data.mdb"), format_dir.join("link.mdb")).unwrap();
    assert_eq!(store_size(&format_dir).unwrap(), Some(6));
    let found_store = workspace_store(&store_base, false);
    assert_eq!(found_store.status.label(), "ok");
    assert_eq!(found_store.details["size_bytes"], 6);

    let bad_base = dir.path().join("bad_store");
    std::fs::create_dir_all(&bad_base).unwrap();
    let bad_format_file = bad_base.join(format!("format-{}", vlie_store::STORE_FORMAT_VERSION));
    std::fs::write(&bad_format_file, b"123").unwrap();
    assert!(store_size(&bad_format_file).is_err());
    let bad_store = workspace_store(&bad_base, false);
    assert_eq!(bad_store.status.label(), "error");

    // `configuration`: default, discovered, valid explicit, and invalid explicit.
    let default_cfg = configuration(dir.path(), None);
    assert_eq!(default_cfg.status.label(), "ok");
    assert_eq!(default_cfg.summary, "Using default configuration.");

    let toml_path = dir.path().join(".vlie.toml");
    std::fs::write(&toml_path, "[lint]\n").unwrap();
    let discovered_cfg = configuration(dir.path(), None);
    assert_eq!(discovered_cfg.status.label(), "ok");
    assert_eq!(discovered_cfg.summary, "Configuration read.");

    let explicit_ok = configuration(dir.path(), Some(&toml_path));
    assert_eq!(explicit_ok.status.label(), "ok");

    let missing_cfg = dir.path().join("missing.toml");
    let explicit_err = configuration(dir.path(), Some(&missing_cfg));
    assert_eq!(explicit_err.status.label(), "error");
}

#[test]
fn project_cli_helpers_cover_plain_resolve_dir_chains_reporting_and_trust() {
    // `plain` strips ANSI escape sequences and leaves plain text intact.
    assert_eq!(plain("\x1b[31merror\x1b[0m: bad"), "error: bad");
    assert_eq!(plain("already plain"), "already plain");

    // `resolve_dir` expands `.` to current_dir and returns explicit paths verbatim.
    let resolved_dot = resolve_dir(PathBuf::from("."));
    assert_eq!(resolved_dot, std::env::current_dir().unwrap());
    assert_eq!(
        resolve_dir(PathBuf::from("/explicit/dir")),
        PathBuf::from("/explicit/dir")
    );

    // `SyncReporting::for_cli` matrix.
    assert_eq!(
        SyncReporting::for_cli(true, OutputFormat::Agent, true),
        SyncReporting::Agent { quiet: true }
    );
    assert_eq!(
        SyncReporting::for_cli(false, OutputFormat::Agent, false),
        SyncReporting::Agent { quiet: false }
    );
    assert_eq!(
        SyncReporting::for_cli(true, OutputFormat::Text, true),
        SyncReporting::Silent
    );
    assert_eq!(
        SyncReporting::for_cli(false, OutputFormat::Text, true),
        SyncReporting::FullProgress
    );
    assert_eq!(
        SyncReporting::for_cli(false, OutputFormat::Text, false),
        SyncReporting::StartAndEnd
    );

    // `format_error_chain` handles 1-level, 2-level, and 3-level chains.
    let e1 = NestedError {
        message: "top",
        cause: None,
    };
    assert_eq!(format_error_chain(&e1), "top");
    let e3 = NestedError {
        message: "outer",
        cause: Some(Box::new(NestedError {
            message: "middle",
            cause: Some(Box::new(NestedError {
                message: "root cause",
                cause: None,
            })),
        })),
    };
    assert_eq!(format_error_chain(&e3), "outer: middle: root cause");

    // `report_failure`, `report_sync_failure`, `report_explicit_sync_failure` return 2.
    assert_eq!(report_failure("\x1b[31mboom\x1b[0m"), 2);
    let sync_err = SyncError::Cancelled;
    assert_eq!(report_sync_failure(&sync_err), 2);
    assert_eq!(report_explicit_sync_failure(&sync_err), 2);

    // `report_incomplete` handles complete and incomplete ProjectConfig cleanly.
    let complete_cfg: ProjectConfig = serde_json::from_value(json!({
        "version": vlie_sync_dispatch::sync::PROJECT_CONFIG_VERSION,
        "modules": [],
    }))
    .unwrap();
    report_incomplete(&complete_cfg);
    let incomplete_cfg: ProjectConfig = serde_json::from_value(json!({
        "version": vlie_sync_dispatch::sync::PROJECT_CONFIG_VERSION,
        "failed_builds": [{ "path": "mod", "error": "\x1b[31mfailed\x1b[0m" }],
        "modules": [],
    }))
    .unwrap();
    report_incomplete(&incomplete_cfg);

    // `ensure_model_current` with `no_sync = true` on a plain directory succeeds cleanly.
    let dir = tempfile::tempdir().expect("tempdir");
    let outcome = ensure_model_current(dir.path(), true, SyncReporting::Silent, None)
        .expect("no-sync on empty dir");
    assert!(matches!(
        outcome,
        vlie_sync_dispatch::ModelSyncOutcome::Skipped(_)
            | vlie_sync_dispatch::ModelSyncOutcome::NotSynced
    ));

    // `trust` grant -> list -> revoke -> revoke-missing lifecycle (uses isolated XDG_CONFIG_HOME
    // provided by `vlie-test-support`).
    let ws = tempfile::tempdir().expect("tempdir");
    assert_eq!(trust(None, Some(ws.path().to_path_buf())), 0);

    let (mut reader, writer) = io::pipe().expect("pipe");
    let list_code = {
        let _scope = set_stdout(writer);
        trust(None, None)
    };
    assert_eq!(list_code, 0);
    let mut listed = String::new();
    reader.read_to_string(&mut listed).expect("read trust list");
    let canon = ws.path().canonicalize().unwrap();
    assert!(listed.contains(&canon.display().to_string()), "{listed}");

    // Closed stdout pipe during `trust` listing returns 2.
    let (closed_r, closed_w) = io::pipe().expect("pipe");
    drop(closed_r);
    let closed_code = {
        let _scope = set_stdout(closed_w);
        trust(None, None)
    };
    assert_eq!(closed_code, 2);

    // Revoke existing returns 0; revoking again (not trusted) also returns 0.
    assert_eq!(trust(Some(ws.path().to_path_buf()), None), 0);
    assert_eq!(trust(Some(ws.path().to_path_buf()), None), 0);
}
