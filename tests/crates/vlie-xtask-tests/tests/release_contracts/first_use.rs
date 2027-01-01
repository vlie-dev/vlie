// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::{fs::PermissionsExt, process::CommandExt};

use anyhow::{Context as _, Result};
use serde_json::{Value, json};
use std::{
    fs,
    process::Command,
    time::{Duration, Instant},
};
use vlie_xtask_release::release::first_use::*;
use vlie_xtask_release::release::{
    canonical_path, file_uri,
    server::{Framing, JsonRpcServer},
};

#[test]
fn first_use_checks_require_installation_trust_and_diagnostic_order() {
    let report = json!({
        "installed": true, "trusted": true, "sync_accept_event": 1,
        "sync_start_event": 2, "first_syntax_event": 3, "sync_end_event": 4,
        "first_correct_semantic_event": 5,
    });
    assert!(validate_checks(&report).is_ok());
    for (field, value) in [
        ("installed", json!(false)),
        ("trusted", json!(false)),
        ("sync_accept_event", Value::Null),
        ("sync_start_event", Value::Null),
        ("first_syntax_event", json!(5)),
        ("first_correct_semantic_event", json!(3)),
    ] {
        let mut invalid = report.clone();
        invalid[field] = value;
        assert!(validate_checks(&invalid).is_err(), "{field}");
    }
}

#[test]
fn first_use_gate_checks_cached_budget_and_syntax_order() {
    let mut report = json!({
        "cache":"cached", "first_syntax_s":5, "sync_end_s":59,
        "first_correct_semantic_s":60
    });
    assert!(validate(&report).is_ok());
    report["sync_end_s"] = json!(61);
    report["first_correct_semantic_s"] = json!(62);
    assert!(
        validate(&report)
            .unwrap_err()
            .to_string()
            .contains("exceeded 60 seconds")
    );
    report["cache"] = json!("cold");
    assert!(validate(&report).is_ok());
    report["first_syntax_s"] = json!(61);
    assert!(
        validate(&report)
            .unwrap_err()
            .to_string()
            .contains("syntax diagnostic")
    );
}

#[test]
fn first_use_report_retains_every_trial_after_a_slow_sync() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let args = FirstUseArgs {
        assets: scratch.path().to_owned(),
        version: "0.0.4-pre-alpha".to_owned(),
        report: scratch.path().join("report.json"),
        checks_only: false,
    };
    let measure = |input: &Trial<'_>, report: &mut Value| {
        // The daemon refuses a directory below one that others can change.
        for private in [input.base, input.base.parent().unwrap()] {
            let mode = fs::metadata(private)?.permissions().mode();
            assert_eq!(mode & 0o777, 0o700, "{}", private.display());
        }
        report["first_syntax_s"] = json!(5);
        report["sync_end_s"] = json!(10);
        report["first_correct_semantic_s"] = json!(11);
        if input.name == "android" && input.mode == "cached" {
            report["sync_end_s"] = json!(61);
            report["first_correct_semantic_s"] = json!(62);
        }
        validate(report)
    };
    let mut summary = String::new();
    let result = report_rows(&args, scratch.path(), measure, |text| {
        summary.push_str(text);
        Ok(())
    });
    assert!(result.is_err());
    assert_eq!(
        summary,
        "### First use of an installed release\n\n\
         | Project | Caches | Installed | First syntax error | Synced | First correct diagnostic | Result |\n\
         | --- | --- | --- | --- | --- | --- | --- |\n\
         | maven | cold | – | 5.0 s | 10.0 s | 11.0 s | passed |\n\
         | maven | cached | – | 5.0 s | 10.0 s | 11.0 s | passed |\n\
         | gradle | cold | – | 5.0 s | 10.0 s | 11.0 s | passed |\n\
         | gradle | cached | – | 5.0 s | 10.0 s | 11.0 s | passed |\n\
         | android | cold | – | 5.0 s | 10.0 s | 11.0 s | passed |\n\
         | android | cached | – | 5.0 s | 61.0 s | 62.0 s | failed |\n\n\
         Errors:\n\n\
         - android, cached: cached first correct diagnostic exceeded 60 seconds\n"
    );
    let rows: Vec<Value> = serde_json::from_slice(&fs::read(args.report)?)?;
    assert_eq!(rows.len(), 6);
    assert_eq!(
        rows.iter().filter(|row| row.get("error").is_some()).count(),
        1
    );
    assert!(
        rows[5]["error"]
            .as_str()
            .unwrap()
            .contains("exceeded 60 seconds")
    );
    Ok(())
}

#[test]
fn first_use_summary_names_each_error_on_one_line() {
    let passed = json!({"project": "maven", "cache": "cold", "install_s": 1.26});
    let text = markdown(std::slice::from_ref(&passed));
    assert!(text.ends_with("| maven | cold | 1.3 s | – | – | – | passed |\n"));

    let failed = json!({
        "project": "gradle", "cache": "cached",
        "error": "sync failed:\n  <a> | b & C:\\d\n", "cleanup_error": "busy",
    });
    let text = markdown(&[passed, failed]);
    let (_, rows) = text.split_once("| passed |\n").unwrap();
    assert_eq!(
        rows,
        "| gradle | cached | – | – | – | – | failed |\n\nErrors:\n\n\
         - gradle, cached: sync failed: &lt;a> \\| b &amp; C:\\\\d\n\
         - gradle, cached: busy\n"
    );
}

#[test]
fn first_use_silent_lsp_times_out() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", "while IFS= read -r line; do :; done"])
        .process_group(0);
    let mut server = JsonRpcServer::spawn_command(&mut command, Framing::ContentLength, TIMEOUT)?;
    let result = session(
        &mut server,
        scratch.path(),
        Instant::now(),
        &mut json!({}),
        Duration::from_millis(100),
    );
    server.stop_group();
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("LSP session timed out")
    );
    Ok(())
}

#[test]
fn first_use_diagnostic_requires_exact_complete_error() {
    let diagnostic = json!({"code":"J08001", "severity":1, "range":{"start":{"line":9}}});
    assert!(diagnostic_matches(&json!([diagnostic]), "J08001", 9));
    assert!(!diagnostic_matches(
        &json!([diagnostic, diagnostic]),
        "J08001",
        9
    ));
    for (field, value) in [
        ("code", json!("J01022")),
        ("severity", json!(2)),
        ("message", json!("error [partial analysis]")),
        ("range", json!({"start":{"line":8}})),
    ] {
        let mut wrong = diagnostic.clone();
        wrong[field] = value;
        assert!(!diagnostic_matches(&json!([wrong]), "J08001", 9));
    }
}

#[test]
fn first_use_timed_out_command_is_reaped() {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", "exec sleep 60"]).process_group(0);
    let error = wait_for(&mut command, false, Duration::from_millis(100)).unwrap_err();
    assert!(error.to_string().contains("timed out"));
}

#[test]
fn first_use_daemon_stop_waits_for_exit() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let binary = scratch.path().join("vlie");
    vlie_test_support::write_executable(
        &binary,
        r#"#!/bin/sh
case "$2" in
    status) printf '{"pid":%s}\n' "$FIRST_USE_CHILD_PID" ;;
    stop) kill -TERM "$FIRST_USE_CHILD_PID" ;;
    *) exit 1 ;;
esac
"#,
    )?;
    let mut child = Command::new("/bin/sh")
        .args(["-c", "exec sleep 60"])
        .spawn()?;
    let environment =
        Environment::from([("FIRST_USE_CHILD_PID".into(), child.id().to_string().into())]);
    let result = stop_daemon(&binary, scratch.path(), &environment);
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    result?;
    assert!(!status.success());
    Ok(())
}

#[test]
fn first_use_incomplete_sync_reports_server_reason() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let project = canonical_path(scratch.path())?;
    let app = project.join("src/main/java/example/App.java");
    fs::create_dir_all(app.parent().context("app parent")?)?;
    fs::write(&app, "package example;\nclass App {}\n")?;
    let root_uri = file_uri(&project)?;
    let reason =
        "module :: 1 unresolved or skipped dependency: Android SDK android-36 unavailable (main)";
    let warning = json!({
        "jsonrpc": "2.0",
        "method": "window/showMessage",
        "params": {
            "type": 2,
            "message": format!("Project sync of {} wrote an incomplete model. Failed builds:\n.: {reason}", project.display())
        }
    });
    let status = json!({
        "jsonrpc": "2.0",
        "method": "vlie/syncStatus",
        "params": {
            "folderUri": root_uri,
            "status": "incomplete"
        }
    });
    let init_reply = json!({"jsonrpc": "2.0", "id": 1, "result": {}});
    let script = scratch.path().join("fake-lsp.sh");
    let frame = |value: &Value| {
        let body = value.to_string();
        format!("Content-Length: {}\r\n\r\n{}", body.len(), body)
    };
    let payload = format!(
        "{}{}{}",
        frame(&init_reply),
        frame(&warning),
        frame(&status)
    );
    let payload_path = scratch.path().join("payload.bin");
    fs::write(&payload_path, payload)?;
    vlie_test_support::write_executable(
        &script,
        format!(
            "#!/bin/sh\ncat '{}'\ncat >/dev/null\n",
            payload_path.display()
        ),
    )?;
    let mut command = Command::new(&script);
    command.process_group(0);
    let mut server = JsonRpcServer::spawn_command(&mut command, Framing::ContentLength, TIMEOUT)?;
    let mut report = json!({});
    let result = session(
        &mut server,
        &project,
        Instant::now(),
        &mut report,
        Duration::from_secs(5),
    );
    server.stop_group();
    let error = result.unwrap_err().to_string();
    assert!(
        error.contains("Android SDK android-36 unavailable")
            || report
                .to_string()
                .contains("Android SDK android-36 unavailable"),
        "incomplete sync report must include the server's reason; error={error}; report={report}"
    );
    Ok(())
}

#[test]
fn first_use_incomplete_sync_reads_failed_builds_from_project_model() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let project = canonical_path(scratch.path())?;
    let app = project.join("src/main/java/example/App.java");
    fs::create_dir_all(app.parent().context("app parent")?)?;
    fs::write(&app, "package example;\nclass App {}\n")?;
    fs::create_dir_all(project.join(".vlie"))?;
    fs::write(
        project.join(".vlie/project.json"),
        json!({
            "version": 2,
            "modules": [],
            "failed_builds": [{
                "path": ".",
                "error": "module :: 1 unresolved or skipped dependency: Android SDK android-36 unavailable (main)"
            }]
        })
        .to_string(),
    )?;
    let root_uri = file_uri(&project)?;
    let init_reply = json!({"jsonrpc": "2.0", "id": 1, "result": {}});
    let status = json!({
        "jsonrpc": "2.0",
        "method": "vlie/syncStatus",
        "params": {
            "folderUri": root_uri,
            "status": "incomplete"
        }
    });
    let frame = |value: &Value| {
        let body = value.to_string();
        format!("Content-Length: {}\r\n\r\n{}", body.len(), body)
    };
    let payload_path = scratch.path().join("payload.bin");
    fs::write(
        &payload_path,
        format!("{}{}", frame(&init_reply), frame(&status)),
    )?;
    let script = scratch.path().join("fake-lsp.sh");
    vlie_test_support::write_executable(
        &script,
        format!(
            "#!/bin/sh\ncat '{}'\ncat >/dev/null\n",
            payload_path.display()
        ),
    )?;
    let mut command = Command::new(&script);
    command.process_group(0);
    let mut server = JsonRpcServer::spawn_command(&mut command, Framing::ContentLength, TIMEOUT)?;
    let mut report = json!({});
    let result = session(
        &mut server,
        &project,
        Instant::now(),
        &mut report,
        Duration::from_secs(5),
    );
    server.stop_group();
    let error = result.unwrap_err().to_string();
    assert!(
        error.contains("Android SDK android-36 unavailable"),
        "error={error}; report={report}"
    );
    assert!(
        report["sync_reason"]
            .as_str()
            .is_some_and(|s| s.contains("Android SDK android-36 unavailable")),
        "report={report}"
    );
    Ok(())
}

#[test]
fn first_use_failed_sync_reports_show_message_request_reason() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let project = canonical_path(scratch.path())?;
    let app = project.join("src/main/java/example/App.java");
    fs::create_dir_all(app.parent().context("app parent")?)?;
    fs::write(&app, "package example;\nclass App {}\n")?;
    let root_uri = file_uri(&project)?;
    let init_reply = json!({"jsonrpc": "2.0", "id": 1, "result": {}});
    let unrelated_warning = json!({
        "jsonrpc": "2.0",
        "method": "window/logMessage",
        "params": {"type": 2, "message": "unrelated warning"}
    });
    let status = json!({
        "jsonrpc": "2.0",
        "method": "vlie/syncStatus",
        "params": {"folderUri": root_uri, "status": "failed"}
    });
    let failure_prompt = json!({
        "jsonrpc": "2.0",
        "id": 99,
        "method": "window/showMessageRequest",
        "params": {
            "type": 1,
            "message": "Gradle failed: could not resolve plugin",
            "actions": [{"title": "Show Log"}, {"title": "Retry"}]
        }
    });
    let frame = |value: &Value| {
        let body = value.to_string();
        format!("Content-Length: {}\r\n\r\n{}", body.len(), body)
    };
    let payload_path = scratch.path().join("payload.bin");
    // Send the error showMessageRequest after vlie/syncStatus to mirror show_failure's spawned task.
    fs::write(
        &payload_path,
        format!(
            "{}{}{}{}",
            frame(&init_reply),
            frame(&unrelated_warning),
            frame(&status),
            frame(&failure_prompt)
        ),
    )?;
    let script = scratch.path().join("fake-lsp.sh");
    vlie_test_support::write_executable(
        &script,
        format!(
            "#!/bin/sh\ncat '{}'\ncat >/dev/null\n",
            payload_path.display()
        ),
    )?;
    let mut command = Command::new(&script);
    command.process_group(0);
    let mut server = JsonRpcServer::spawn_command(&mut command, Framing::ContentLength, TIMEOUT)?;
    let mut report = json!({});
    let result = session(
        &mut server,
        &project,
        Instant::now(),
        &mut report,
        Duration::from_secs(5),
    );
    server.stop_group();
    let error = result.unwrap_err().to_string();
    assert!(
        error.contains("Gradle failed: could not resolve plugin"),
        "error={error}; report={report}"
    );
    assert!(
        !error.contains("unrelated warning"),
        "failed sync must not report an unrelated warning: error={error}; report={report}"
    );
    assert_eq!(
        report["sync_reason"],
        json!("Gradle failed: could not resolve plugin")
    );
    Ok(())
}
