// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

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
    };
    let result = report_rows(&args, scratch.path(), |input, report| {
        report["first_syntax_s"] = json!(5);
        report["sync_end_s"] = json!(10);
        report["first_correct_semantic_s"] = json!(11);
        if input.name == "android" && input.mode == "cached" {
            report["sync_end_s"] = json!(61);
            report["first_correct_semantic_s"] = json!(62);
        }
        validate(report)
    });
    assert!(result.is_err());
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
