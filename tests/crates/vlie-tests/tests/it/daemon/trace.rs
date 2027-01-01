// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! End-to-end daemon request tracing and live Chrome trace recording (`SPC-0755`, `REQ-0775`).

use std::collections::BTreeMap;
use std::io::BufRead as _;
use std::path::Path;
use std::process::{Child, Stdio};

use super::process::{interrupt, interruptible, is_running, kill};
use super::{Home, eventually};

const TRACE_LOG_FILTER: &str = "warn,vlied::daemon=debug,vlie::client=debug,vlied::worker=debug";

fn extract_request_id(stderr: &str) -> String {
    stderr
        .lines()
        .find_map(|line| {
            let (_, rest) = line.split_once("request_id=")?;
            let token = rest.split_whitespace().next()?;
            Some(token.trim_matches('"').to_owned())
        })
        .unwrap_or_else(|| panic!("missing request_id in stderr:\n{stderr}"))
}

fn wait_for_line(
    reader: &mut std::io::BufReader<std::process::ChildStderr>,
    needle: &str,
) -> String {
    let mut collected = String::new();
    loop {
        let mut line = String::new();
        let read = reader.read_line(&mut line).unwrap();
        assert_ne!(
            read, 0,
            "process ended before emitting {needle:?}:\n{collected}"
        );
        collected.push_str(&line);
        if line.contains(needle) {
            return collected;
        }
    }
}

fn start_trace(
    home: &Home,
    trace_path: &Path,
    extra_args: &[&str],
) -> (Child, std::io::BufReader<std::process::ChildStderr>) {
    let mut cmd = home.vlie();
    interruptible(&mut cmd);
    let mut child = cmd
        .env("VLIE_LOG", "warn,vlie::client=info")
        .args(["daemon", "trace", "--output"])
        .arg(trace_path)
        .args(extra_args)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = std::io::BufReader::new(child.stderr.take().unwrap());
    wait_for_line(&mut stderr, "recording daemon trace");
    (child, stderr)
}

fn read_trace_events(trace_path: &Path) -> (String, Vec<serde_json::Value>) {
    let text = std::fs::read_to_string(trace_path).unwrap();
    let json: serde_json::Value = serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("invalid Chrome trace JSON ({e}):\n{text}"));
    let events = json["traceEvents"]
        .as_array()
        .expect("traceEvents array")
        .clone();
    assert_no_partial_overlaps(&events);
    (text, events)
}

/// Chrome Trace Event Format disallows partially overlapping `ph: "X"` events
/// on the same `tid` (every pair must be either disjoint or strictly nested).
fn assert_no_partial_overlaps(events: &[serde_json::Value]) {
    let mut by_tid: BTreeMap<u64, Vec<(u64, u64, String)>> = BTreeMap::new();
    for event in events {
        if event["ph"] != "X" {
            continue;
        }
        let tid = event["tid"].as_u64().expect("X event tid");
        let ts = event["ts"].as_u64().expect("X event ts");
        let dur = event["dur"].as_u64().expect("X event dur");
        let name = event["name"].as_str().unwrap_or("?").to_owned();
        by_tid.entry(tid).or_default().push((ts, ts + dur, name));
    }
    for (tid, mut spans) in by_tid {
        spans.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
        let mut stack: Vec<(u64, u64, String)> = Vec::new();
        for span in spans {
            while let Some(top) = stack.last() {
                if top.1 <= span.0 {
                    stack.pop();
                } else {
                    break;
                }
            }
            if let Some(top) = stack.last() {
                assert!(
                    span.1 <= top.1,
                    "partial overlap on tid={tid}: outer {} ({}..{}) vs inner {} ({}..{})",
                    top.2,
                    top.0,
                    top.1,
                    span.2,
                    span.0,
                    span.1,
                );
            }
            stack.push(span);
        }
    }
}

/// Sends concurrent, worker-routed, and cancelled requests (both during `work`
/// and during `slot_wait`, plus a cancelled worker) to one daemon while
/// recording a live trace, then verifies correlation across client logs, daemon
/// logs, worker logs, and the Chrome trace JSON without leaking source or env.
#[test]
fn concurrent_requests_correlate_across_client_daemon_and_trace() {
    let home = Home::new();
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("ws");
    std::fs::create_dir(&root).unwrap();
    let source_secret = "UNIQUE_SOURCE_SECRET_TOKEN_2250";
    let env_secret = "SECRET_ENV_VALUE_2250";
    std::fs::write(
        root.join("A.java"),
        format!("class A {{ String s = \"{source_secret}\"; int f() {{ return s.length(); }} }}\n"),
    )
    .unwrap();

    let started = home
        .vlie()
        .env("VLIE_LOG", TRACE_LOG_FILTER)
        .args(["daemon", "start"])
        .output()
        .unwrap();
    assert!(
        started.status.success(),
        "{}",
        String::from_utf8_lossy(&started.stderr)
    );
    eventually("daemon started log", || {
        home.log().contains("started process=")
    });
    let daemon_pid = home.only_daemon();

    let trace_dir = tempfile::tempdir().unwrap();
    let trace_path = trace_dir.path().join("daemon-trace.json");
    let (mut trace_child, _trace_stderr) = start_trace(&home, &trace_path, &[]);

    // 1. First request holds `root`'s workspace slot until `.vlie-probe-release`.
    let mut first = home
        .vlie()
        .env("VLIE_LOG", TRACE_LOG_FILTER)
        .args([
            "check",
            "--all",
            "--no-sync",
            "--session-probe",
            "drain",
            "--project",
        ])
        .arg(&root)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut first_stderr_reader = std::io::BufReader::new(first.stderr.take().unwrap());
    let mut first_stderr = wait_for_line(&mut first_stderr_reader, "session probe entered");

    // 2. Second request targets `root` concurrently and blocks in `slot_wait`.
    let second = home
        .vlie()
        .env("VLIE_LOG", TRACE_LOG_FILTER)
        .args(["check", "--all", "--no-sync", "--project"])
        .arg(&root)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    // Wait until the daemon has admitted the second request (observable in daemon log).
    eventually("second concurrent check admitted", || {
        home.log().matches("runs a command call").count() >= 2
    });
    std::fs::write(root.join(".vlie-probe-release"), "").unwrap();

    std::io::Read::read_to_string(&mut first_stderr_reader, &mut first_stderr).unwrap();
    assert!(first.wait().unwrap().success(), "{first_stderr}");
    let second_output = second.wait_with_output().unwrap();
    let second_stderr = String::from_utf8(second_output.stderr).unwrap();
    assert!(second_output.status.success(), "{second_stderr}");
    // Finite-command stderr retains plain format even at debug log level.
    assert!(
        !second_stderr.contains("work{") && !second_stderr.contains("daemon_request{"),
        "daemon spans leaked into finite command stderr:\n{second_stderr}"
    );

    // 3. Worker-process request run from `parent` checking `ws` resolves `ws` as workspace.
    let worker_output = home
        .vlie()
        .current_dir(parent.path())
        .env("VLIE_LOG", TRACE_LOG_FILTER)
        .env("VLIE_TEST_SECRET_ENV", env_secret)
        .args(["check", "--all", "--no-sync", "--project", "ws"])
        .output()
        .unwrap();
    let worker_stderr = String::from_utf8(worker_output.stderr).unwrap();
    assert!(worker_output.status.success(), "{worker_stderr}");

    // 4. Cancelled in-process check during `work`.
    let cancel_root = tempfile::tempdir().unwrap();
    std::fs::write(cancel_root.path().join("C.java"), "class C {}\n").unwrap();
    let mut cancel_cmd = home.vlie();
    interruptible(&mut cancel_cmd);
    let mut cancelled_work = cancel_cmd
        .env("VLIE_LOG", TRACE_LOG_FILTER)
        .args([
            "check",
            "--all",
            "--no-sync",
            "--session-probe",
            "wait",
            "--project",
        ])
        .arg(cancel_root.path())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut cancelled_work_reader = std::io::BufReader::new(cancelled_work.stderr.take().unwrap());
    let mut cancelled_work_stderr =
        wait_for_line(&mut cancelled_work_reader, "session probe entered");
    interrupt(cancelled_work.id());
    std::io::Read::read_to_string(&mut cancelled_work_reader, &mut cancelled_work_stderr).unwrap();
    assert!(
        !cancelled_work.wait().unwrap().success(),
        "{cancelled_work_stderr}"
    );
    let cancelled_work_id = extract_request_id(&cancelled_work_stderr);

    // 5. Cancelled in-process check during `slot_wait`.
    let wait_root = tempfile::tempdir().unwrap();
    std::fs::write(wait_root.path().join("W.java"), "class W {}\n").unwrap();
    let mut holder = home
        .vlie()
        .env("VLIE_LOG", TRACE_LOG_FILTER)
        .args([
            "check",
            "--all",
            "--no-sync",
            "--session-probe",
            "drain",
            "--project",
        ])
        .arg(wait_root.path())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut holder_reader = std::io::BufReader::new(holder.stderr.take().unwrap());
    wait_for_line(&mut holder_reader, "session probe entered");

    let mut wait_cancel_cmd = home.vlie();
    interruptible(&mut wait_cancel_cmd);
    let mut cancelled_wait = wait_cancel_cmd
        .env("VLIE_LOG", TRACE_LOG_FILTER)
        .args(["check", "--all", "--no-sync", "--project"])
        .arg(wait_root.path())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut cancelled_wait_reader = std::io::BufReader::new(cancelled_wait.stderr.take().unwrap());
    let mut cancelled_wait_stderr =
        wait_for_line(&mut cancelled_wait_reader, "sending daemon request");
    let cancelled_wait_id = extract_request_id(&cancelled_wait_stderr);
    eventually("waiter admitted in daemon log", || {
        home.log().contains(&cancelled_wait_id)
    });
    interrupt(cancelled_wait.id());
    std::io::Read::read_to_string(&mut cancelled_wait_reader, &mut cancelled_wait_stderr).unwrap();
    assert!(!cancelled_wait.wait().unwrap().success());
    std::fs::write(wait_root.path().join(".vlie-probe-release"), "").unwrap();
    let mut drain_sink = String::new();
    std::io::Read::read_to_string(&mut holder_reader, &mut drain_sink).unwrap();
    assert!(holder.wait().unwrap().success());

    // 6. Cancelled worker request (`check --watch` always runs in a worker).
    let mut worker_cancel_cmd = home.vlie();
    interruptible(&mut worker_cancel_cmd);
    let mut cancelled_worker = worker_cancel_cmd
        .env("VLIE_LOG", TRACE_LOG_FILTER)
        .args(["check", "--all", "--no-sync", "--watch", "--project"])
        .arg(cancel_root.path())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut cancelled_worker_reader =
        std::io::BufReader::new(cancelled_worker.stderr.take().unwrap());
    let mut cancelled_worker_stderr = wait_for_line(&mut cancelled_worker_reader, "Watching");
    interrupt(cancelled_worker.id());
    std::io::Read::read_to_string(&mut cancelled_worker_reader, &mut cancelled_worker_stderr)
        .unwrap();
    let _ = cancelled_worker.wait().unwrap();
    let cancelled_worker_id = extract_request_id(&cancelled_worker_stderr);

    let first_id = extract_request_id(&first_stderr);
    let second_id = extract_request_id(&second_stderr);
    let worker_id = extract_request_id(&worker_stderr);
    assert_ne!(first_id, second_id);

    // A client can leave before the daemon has closed its request, so wait for
    // every request to finish before stopping the trace.
    let request_ids = [
        &first_id,
        &second_id,
        &worker_id,
        &cancelled_work_id,
        &cancelled_wait_id,
        &cancelled_worker_id,
    ];
    eventually("all requests finished in daemon log", || {
        let log = home.log();
        request_ids
            .iter()
            .all(|id| log.contains(&format!("request_id={id} status=")))
    });
    interrupt(trace_child.id());
    let trace_status = trace_child.wait().unwrap();
    assert!(
        trace_status.success(),
        "trace command failed: {trace_status}"
    );

    // Daemon and `root`'s workspace session remain open after trace stops.
    assert!(is_running(daemon_pid));
    let list = home.vlie().args(["daemon", "list"]).output().unwrap();
    assert!(list.status.success());
    let canonical_root = root.canonicalize().unwrap();
    assert!(
        String::from_utf8_lossy(&list.stdout).contains(&canonical_root.display().to_string()),
        "workspace session closed after trace: {}",
        String::from_utf8_lossy(&list.stdout)
    );

    // Worker process logged its request_id too.
    assert!(
        worker_stderr.contains("handling daemon worker request")
            && worker_stderr.contains(&worker_id),
        "worker stderr missing request_id {worker_id}:\n{worker_stderr}"
    );

    // Daemon log records every request_id.
    let daemon_log = home.log();
    for id in request_ids {
        assert!(
            daemon_log.contains(id),
            "daemon log missing request_id {id}:\n{daemon_log}"
        );
    }

    // Trace parses as valid non-overlapping Chrome trace JSON with zero leaks.
    let (trace_text, events) = read_trace_events(&trace_path);
    assert!(
        !trace_text.contains(source_secret),
        "source text leaked into trace"
    );
    assert!(
        !trace_text.contains(env_secret),
        "environment value leaked into trace"
    );

    let find_span = |name: &str, request_id: &str| {
        events
            .iter()
            .find(|e| {
                e["name"] == name
                    && e["ph"] == "X"
                    && e["args"]["request_id"].as_str() == Some(request_id)
            })
            .cloned()
    };

    for id in [&first_id, &second_id] {
        let req = find_span("daemon_request", id).expect("daemon_request");
        let handshake = find_span("handshake", id).expect("backfilled handshake");
        let wait = find_span("slot_wait", id).expect("slot_wait");
        let work = find_span("work", id).expect("work");
        let reply = find_span("write_reply", id).expect("write_reply");
        // All lifecycle spans share one per-request synthetic track.
        assert_eq!(handshake["tid"], req["tid"]);
        assert_eq!(wait["tid"], req["tid"]);
        assert_eq!(work["tid"], req["tid"]);
        assert_eq!(reply["tid"], req["tid"]);
    }

    // Second request waited until at least the first request's work finished.
    let first_work = find_span("work", &first_id).unwrap();
    let second_wait = find_span("slot_wait", &second_id).unwrap();
    let first_work_end = first_work["ts"].as_u64().unwrap() + first_work["dur"].as_u64().unwrap();
    let second_wait_end =
        second_wait["ts"].as_u64().unwrap() + second_wait["dur"].as_u64().unwrap();
    assert!(
        second_wait_end + 1_000 >= first_work_end,
        "second slot_wait ended ({second_wait_end}) before first work finished ({first_work_end})"
    );

    assert!(
        events.iter().any(|e| {
            e["name"] == "analysis_stage"
                && e["ph"] == "X"
                && (e["args"]["request_id"].as_str() == Some(first_id.as_str())
                    || e["args"]["request_id"].as_str() == Some(second_id.as_str()))
        }),
        "missing nested analysis_stage spans"
    );

    // Worker request resolves `ws` (not `parent`) as workspace.
    let worker_req = find_span("daemon_request", &worker_id).expect("worker daemon_request");
    assert_eq!(worker_req["args"]["session_kind"], "worker");
    assert_eq!(
        worker_req["args"]["workspace"].as_str(),
        Some(canonical_root.to_string_lossy().as_ref())
    );
    assert!(worker_req["args"]["worker_pid"].as_u64().is_some());
    assert!(find_span("work", &worker_id).is_some());

    // Cancelled during `work`: daemon_request and work both say `cancelled`, slot_wait says `ok`.
    let cw_req = find_span("daemon_request", &cancelled_work_id).expect("cancelled work request");
    let cw_wait = find_span("slot_wait", &cancelled_work_id).expect("cancelled work slot_wait");
    let cw_work = find_span("work", &cancelled_work_id).expect("cancelled work span");
    assert_eq!(cw_req["args"]["status"], "cancelled");
    assert_eq!(cw_wait["args"]["status"], "ok");
    assert_eq!(cw_work["args"]["status"], "cancelled");

    // Cancelled during `slot_wait`: daemon_request and slot_wait say `cancelled`, no `work`.
    let sw_req = find_span("daemon_request", &cancelled_wait_id).expect("cancelled wait request");
    let sw_wait = find_span("slot_wait", &cancelled_wait_id).expect("cancelled wait slot_wait");
    assert_eq!(sw_req["args"]["status"], "cancelled");
    assert_eq!(sw_wait["args"]["status"], "cancelled");
    assert!(find_span("work", &cancelled_wait_id).is_none());

    // Cancelled worker: daemon_request and work both say `cancelled`.
    let kw_req =
        find_span("daemon_request", &cancelled_worker_id).expect("cancelled worker request");
    let kw_work = find_span("work", &cancelled_worker_id).expect("cancelled worker work");
    assert_eq!(kw_req["args"]["session_kind"], "worker");
    assert_eq!(kw_req["args"]["status"], "cancelled");
    assert_eq!(kw_work["args"]["status"], "cancelled");

    assert!(
        home.vlie()
            .args(["daemon", "stop"])
            .status()
            .unwrap()
            .success()
    );
    eventually("daemon stops", || !is_running(daemon_pid));
}

/// Requests already in flight when recording starts and still open when it
/// stops appear as `in_progress`, and spans crossing two recordings clamp to
/// the second recording's origin without overlapping subsequent phases.
#[test]
fn in_flight_requests_and_two_recordings_clamp_cleanly() {
    let home = Home::new();
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("A.java"), "class A {}\n").unwrap();

    assert!(
        home.vlie()
            .env("VLIE_LOG", TRACE_LOG_FILTER)
            .args(["daemon", "start"])
            .status()
            .unwrap()
            .success()
    );
    eventually("daemon started", || home.log().contains("started process="));

    // Start two requests BEFORE recording 1 begins.
    let mut first = home
        .vlie()
        .env("VLIE_LOG", TRACE_LOG_FILTER)
        .args([
            "check",
            "--all",
            "--no-sync",
            "--session-probe",
            "drain",
            "--project",
        ])
        .arg(root.path())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut first_reader = std::io::BufReader::new(first.stderr.take().unwrap());
    let mut first_stderr = wait_for_line(&mut first_reader, "session probe entered");
    let first_id = extract_request_id(&first_stderr);

    let mut second = home
        .vlie()
        .env("VLIE_LOG", TRACE_LOG_FILTER)
        .args(["check", "--all", "--no-sync", "--project"])
        .arg(root.path())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut second_reader = std::io::BufReader::new(second.stderr.take().unwrap());
    let mut second_stderr = wait_for_line(&mut second_reader, "sending daemon request");
    let second_id = extract_request_id(&second_stderr);
    eventually("second request admitted", || {
        home.log().contains(&second_id)
    });

    // Recording 1 starts and stops while both requests are still blocked.
    let trace_dir = tempfile::tempdir().unwrap();
    let trace1 = trace_dir.path().join("rec1.json");
    let (mut t1, _t1_err) = start_trace(&home, &trace1, &[]);
    interrupt(t1.id());
    assert!(t1.wait().unwrap().success());

    let (_, events1) = read_trace_events(&trace1);
    let wait1 = events1
        .iter()
        .find(|e| {
            e["name"] == "slot_wait" && e["args"]["request_id"].as_str() == Some(second_id.as_str())
        })
        .expect("in-flight slot_wait missing from recording 1");
    assert_eq!(wait1["ts"], 0);
    assert_eq!(wait1["args"]["status"], "in_progress");
    let req1 = events1
        .iter()
        .find(|e| {
            e["name"] == "daemon_request"
                && e["args"]["request_id"].as_str() == Some(first_id.as_str())
        })
        .expect("in-flight first daemon_request missing from recording 1");
    assert_eq!(req1["args"]["status"], "in_progress");

    // Recording 2 starts, then we release the first request so both finish during recording 2.
    let trace2 = trace_dir.path().join("rec2.json");
    let (mut t2, _t2_err) = start_trace(&home, &trace2, &[]);
    std::fs::write(root.path().join(".vlie-probe-release"), "").unwrap();
    std::io::Read::read_to_string(&mut first_reader, &mut first_stderr).unwrap();
    assert!(first.wait().unwrap().success());
    std::io::Read::read_to_string(&mut second_reader, &mut second_stderr).unwrap();
    assert!(second.wait().unwrap().success());
    eventually("second request finished", || {
        home.log()
            .contains(&format!("request_id={second_id} status=\"ok\""))
    });
    interrupt(t2.id());
    assert!(t2.wait().unwrap().success());

    // `read_trace_events` asserts zero partial overlaps across every tid.
    let (_, events2) = read_trace_events(&trace2);
    let wait2 = events2
        .iter()
        .find(|e| {
            e["name"] == "slot_wait" && e["args"]["request_id"].as_str() == Some(second_id.as_str())
        })
        .expect("slot_wait missing from recording 2");
    let work2 = events2
        .iter()
        .find(|e| {
            e["name"] == "work" && e["args"]["request_id"].as_str() == Some(second_id.as_str())
        })
        .expect("work missing from recording 2");
    assert_eq!(wait2["ts"], 0);
    assert_eq!(wait2["args"]["status"], "ok");
    assert_eq!(work2["args"]["status"], "ok");
}

/// In-process LSP sessions already open before recording report their
/// initialized workspace root and propagate `request_id` to every
/// `analysis_stage` span on LSP worker threads.
#[test]
fn in_process_lsp_session_traces_workspace_and_stage_spans() {
    for (name, language, original, edited) in [
        (
            "A.java",
            "java",
            "class A { int x = 1; }\n",
            "class A { int x = 2; int f() { return x; }\n",
        ),
        (
            "A.kt",
            "kotlin",
            "class A { val x = 1 }\n",
            "class A { val x = 2; fun f(): Int { return x }\n",
        ),
    ] {
        assert_lsp_session_trace(name, language, original, edited);
    }
}

fn assert_lsp_session_trace(name: &str, language: &str, original: &str, edited: &str) {
    use serde_json::json;

    let home = Home::new();
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join(name);
    std::fs::write(&file, original).unwrap();
    let canonical_root = root.path().canonicalize().unwrap();
    let file_uri = vlie_testsuite::file_uri(&file.canonicalize().unwrap());

    // Open an in-process LSP session BEFORE tracing starts.
    let mut lsp = vlie_testsuite::LspClient::start(home.vlie());
    lsp.initialize_with_capabilities(
        &canonical_root,
        &json!(null),
        &json!({"textDocument": {"publishDiagnostics": {"versionSupport": true}}}),
    );
    lsp.send(&json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didOpen",
        "params": {
            "textDocument": {
                "uri": file_uri,
                "languageId": language,
                "version": 1,
                "text": original
            }
        }
    }));
    // Wait for version 1 diagnostics to publish and the LSP workspace root to
    // appear in `daemon list` before starting the trace.
    let v1_published = lsp.receive_until(|m| {
        m["method"] == "textDocument/publishDiagnostics"
            && m["params"]["uri"] == file_uri
            && m["params"]["version"] == 1
    });
    assert_eq!(
        v1_published["params"]["diagnostics"]
            .as_array()
            .map(Vec::len),
        Some(0),
        "{v1_published}"
    );
    eventually("lsp session registered", || {
        let out = home.vlie().args(["daemon", "list"]).output().unwrap();
        String::from_utf8_lossy(&out.stdout).contains(&canonical_root.display().to_string())
    });

    // Start tracing while the LSP session is already open, then trigger analysis.
    let trace_dir = tempfile::tempdir().unwrap();
    let trace_path = trace_dir.path().join("lsp-trace.json");
    let (mut trace_child, _trace_err) = start_trace(&home, &trace_path, &[]);

    lsp.send(&json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didChange",
        "params": {
            "textDocument": { "uri": file_uri, "version": 2 },
            "contentChanges": [{ "text": edited }]
        }
    }));
    // The edit introduces a syntax error so push delivery cannot deduplicate
    // its report. Wait for analysis of this revision before stopping the trace.
    lsp.receive_until(|message| {
        message["method"] == "textDocument/publishDiagnostics"
            && message["params"]["uri"] == file_uri
            && message["params"]["version"] == 2
            && message["params"]["diagnostics"]
                .as_array()
                .is_some_and(|items| !items.is_empty())
    });

    interrupt(trace_child.id());
    assert!(trace_child.wait().unwrap().success());

    let (_, events) = read_trace_events(&trace_path);
    let lsp_req = events
        .iter()
        .find(|e| e["name"] == "daemon_request" && e["args"]["session_kind"] == "lsp")
        .expect("missing in-process LSP daemon_request");
    let lsp_id = lsp_req["args"]["request_id"]
        .as_str()
        .expect("LSP request_id");
    assert_eq!(lsp_req["args"]["status"], "in_progress");
    assert!(
        lsp_req["args"]["workspace"]
            .as_str()
            .is_some_and(|w| w.contains(canonical_root.to_string_lossy().as_ref())),
        "LSP workspace missing canonical root: {lsp_req}"
    );
    let stage_events: Vec<_> = events
        .iter()
        .filter(|e| e["name"] == "analysis_stage")
        .collect();
    assert!(
        !stage_events.is_empty(),
        "expected analysis_stage events from LSP worker threads"
    );
    for stage in stage_events {
        assert_eq!(
            stage["args"]["request_id"].as_str(),
            Some(lsp_id),
            "LSP analysis_stage missing request_id: {stage}"
        );
    }

    drop(lsp);
}

/// REQ-0797: the addressed caller's opt-out preserves the shared LSP session.
#[test]
fn release_notice_opted_out_addressed_lsp_stays_in_process() {
    let host = Home::new();
    host.configure("release_check = false");
    let address = super::address::unused_address();
    let token_file = host.runtime().path().join("token");
    std::fs::write(&token_file, super::address::TOKEN).unwrap();
    let started = host
        .vlie()
        .env_remove("VLIE_NO_RELEASE_CHECK")
        .args(["daemon", "start", "--listen", &address, "--token-file"])
        .arg(&token_file)
        .output()
        .unwrap();
    assert!(started.status.success(), "{started:?}");
    let root = tempfile::tempdir().unwrap();
    let remote = Home::new();
    let mut command = remote.vlie();
    command
        .env("VLIE_DAEMON_ADDR", address)
        .env("VLIE_DAEMON_TOKEN", super::address::TOKEN)
        .env("VLIE_BUNDLED_SERVER", "1")
        .current_dir(root.path());
    let mut editor = vlie_testsuite::LspClient::start(command);
    editor.initialize(
        &root.path().canonicalize().unwrap(),
        &serde_json::Value::Null,
    );
    let trace_dir = tempfile::tempdir().unwrap();
    let path = trace_dir.path().join("release-notice.json");
    let (mut child, _stderr) = start_trace(&host, &path, &[]);
    interrupt(child.id());
    assert!(child.wait().unwrap().success());
    let (_, events) = read_trace_events(&path);
    assert!(
        events.iter().any(|event| {
            event["name"] == "daemon_request" && event["args"]["session_kind"] == "lsp"
        }),
        "{events:?}"
    );
    drop(editor);
}

/// Covers `--seconds` on default log level, no-daemon error, unwritable output,
/// concurrent trace rejection, abrupt client kill, and `daemon stop` during trace.
#[test]
fn daemon_trace_lifecycle_and_edge_cases() {
    let home = Home::new();
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("A.java"),
        "class A { int x = 1; int f() { return x; } }\n",
    )
    .unwrap();

    // 1. No daemon running exits 2.
    let trace_dir = tempfile::tempdir().unwrap();
    let no_daemon = home
        .vlie()
        .env_remove("VLIE_LOG")
        .args(["daemon", "trace", "--output"])
        .arg(trace_dir.path().join("missing.json"))
        .output()
        .unwrap();
    assert_eq!(no_daemon.status.code(), Some(2));

    // Warm a session on default log level (no VLIE_LOG set).
    let warm = home
        .vlie()
        .env_remove("VLIE_LOG")
        .args(["check", "--all", "--no-sync", "--project"])
        .arg(root.path())
        .output()
        .unwrap();
    assert!(
        warm.status.success(),
        "{}",
        String::from_utf8_lossy(&warm.stderr)
    );
    let daemon_pid = home.only_daemon();

    // 2. Unwritable output path exits 2 cleanly.
    let unwritable = home
        .vlie()
        .env_remove("VLIE_LOG")
        .args(["daemon", "trace", "--output"])
        .arg(trace_dir.path().join("nonexistent-dir/trace.json"))
        .output()
        .unwrap();
    assert_eq!(unwritable.status.code(), Some(2));

    // 3a. `--seconds 1` stops automatically and writes valid Chrome trace JSON.
    let timed_path = trace_dir.path().join("timed.json");
    let (mut timed_child, _timed_err) = start_trace(&home, &timed_path, &["--seconds", "1"]);
    assert!(timed_child.wait().unwrap().success());
    let _ = read_trace_events(&timed_path);

    // 3b. Unbounded trace on default log level rejects a concurrent trace and
    // records daemon/stage spans without racing a fixed wall-clock timer.
    let default_log_path = trace_dir.path().join("default-log.json");
    let (mut default_trace, _default_err) = start_trace(&home, &default_log_path, &[]);

    let concurrent = home
        .vlie()
        .args(["daemon", "trace", "--output"])
        .arg(trace_dir.path().join("second.json"))
        .output()
        .unwrap();
    assert_eq!(concurrent.status.code(), Some(2));

    std::fs::write(
        root.path().join("A.java"),
        "class A { int x = 2; int f() { return x + 1; } }\n",
    )
    .unwrap();
    let check_out = home
        .vlie()
        .env_remove("VLIE_LOG")
        .args(["check", "--all", "--no-sync", "--project"])
        .arg(root.path())
        .output()
        .unwrap();
    assert!(check_out.status.success());
    interrupt(default_trace.id());
    assert!(default_trace.wait().unwrap().success());

    let (_, default_events) = read_trace_events(&default_log_path);
    assert!(default_events.iter().any(|e| e["name"] == "daemon_request"));
    assert!(default_events.iter().any(|e| e["name"] == "slot_wait"));
    assert!(default_events.iter().any(|e| e["name"] == "work"));
    assert!(default_events.iter().any(|e| e["name"] == "analysis_stage"));

    let list = home.vlie().args(["daemon", "list"]).output().unwrap();
    let canonical_root = root.path().canonicalize().unwrap();
    assert!(String::from_utf8_lossy(&list.stdout).contains(&canonical_root.display().to_string()));

    // 4. Killing a trace client (`SIGKILL`) releases the active recorder.
    let killed_path = trace_dir.path().join("killed.json");
    let (mut killed_child, _killed_err) = start_trace(&home, &killed_path, &[]);
    kill(killed_child.id());
    let _ = killed_child.wait();

    // 5. Next trace starts cleanly, and `daemon stop` flushes it before exiting.
    let stopped_path = trace_dir.path().join("stopped.json");
    let mut stop_trace_child = None;
    eventually("recorder released after client kill", || {
        let mut cmd = home.vlie();
        interruptible(&mut cmd);
        let mut child = cmd
            .env("VLIE_LOG", "warn,vlie::client=info")
            .args(["daemon", "trace", "--output"])
            .arg(&stopped_path)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stderr = std::io::BufReader::new(child.stderr.take().unwrap());
        let mut line = String::new();
        while stderr.read_line(&mut line).unwrap_or(0) > 0 {
            if line.contains("recording daemon trace") {
                stop_trace_child = Some(child);
                return true;
            }
            line.clear();
        }
        let _ = child.wait();
        false
    });
    let mut stop_trace_child = stop_trace_child.unwrap();
    assert!(
        home.vlie()
            .args(["daemon", "stop"])
            .status()
            .unwrap()
            .success()
    );
    assert!(stop_trace_child.wait().unwrap().success());
    let _ = read_trace_events(&stopped_path);
    eventually("daemon stops", || !is_running(daemon_pid));
}

#[test]
fn in_process_scripts_trace_admission_work_and_reply() {
    let home = Home::new();
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("A.java"),
        "class A { int n() { return 1; } }",
    )
    .unwrap();
    std::fs::write(root.path().join("B.kt"), "fun answer(): Int = 42\n").unwrap();
    let script = root.path().join("pure.star");
    std::fs::write(
        &script,
        "def main(args):\n    api(\"scripts\")\n    return 42\n",
    )
    .unwrap();
    let granted = home
        .vlie()
        .args(["--no-daemon", "trust", "--grant"])
        .arg(root.path())
        .output()
        .unwrap();
    assert!(granted.status.success(), "{granted:?}");
    assert!(
        home.vlie()
            .env("VLIE_LOG", TRACE_LOG_FILTER)
            .args(["daemon", "start"])
            .status()
            .unwrap()
            .success()
    );
    let trace_path = root.path().join("trace.json");
    let (mut trace, _stderr) = start_trace(&home, &trace_path, &[]);
    let evaluated = home
        .vlie()
        .env("VLIE_LOG", TRACE_LOG_FILTER)
        .args([
            "eval",
            "workspace.diagnostics().items",
            "--no-sync",
            "--root",
        ])
        .arg(root.path())
        .output()
        .unwrap();
    assert!(evaluated.status.success(), "{evaluated:?}");
    let run = home
        .vlie()
        .env("VLIE_LOG", TRACE_LOG_FILTER)
        .arg("run")
        .arg(&script)
        .args(["--no-sync", "--root"])
        .arg(root.path())
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
    assert_eq!(run.stdout, b"42\n");
    let eval_id = extract_request_id(&String::from_utf8_lossy(&evaluated.stderr));
    let run_id = extract_request_id(&String::from_utf8_lossy(&run.stderr));
    let failed = home
        .vlie()
        .env("VLIE_LOG", TRACE_LOG_FILTER)
        .args(["eval", "api(", "--no-sync", "--root"])
        .arg(root.path())
        .output()
        .unwrap();
    assert!(!failed.status.success(), "{failed:?}");
    let failed_id = extract_request_id(&String::from_utf8_lossy(&failed.stderr));
    eventually("all script requests finished", || {
        let log = home.log();
        [&eval_id, &run_id, &failed_id]
            .iter()
            .all(|id| log.contains(&format!("request_id={id} status=")))
    });
    interrupt(trace.id());
    assert!(trace.wait().unwrap().success());
    let (_, events) = read_trace_events(&trace_path);
    for (id, passes, status) in [
        (&eval_id, 2, "ok"),
        (&run_id, 1, "ok"),
        (&failed_id, 1, "failed"),
    ] {
        let spans: Vec<_> = events
            .iter()
            .filter(|event| event["args"]["request_id"].as_str() == Some(id.as_str()))
            .collect();
        let request = spans
            .iter()
            .find(|event| event["name"] == "daemon_request")
            .expect("script request");
        for phase in ["handshake", "slot_wait", "work", "write_reply"] {
            assert!(
                spans
                    .iter()
                    .any(|event| event["name"] == phase && event["tid"] == request["tid"]),
                "missing {phase} for {id}: {spans:?}"
            );
        }
        assert_eq!(request["args"]["session_kind"], "script");
        assert_eq!(request["args"]["status"], status);
        for phase in ["slot_wait", "work"] {
            assert_eq!(
                spans.iter().filter(|event| event["name"] == phase).count(),
                passes,
                "{phase} for {id}"
            );
        }
        assert!(
            spans
                .iter()
                .any(|event| event["name"] == "work" && event["args"]["status"] == status),
            "work outcome for {id}"
        );
        assert_eq!(
            request["args"]["workspace"],
            root.path()
                .canonicalize()
                .unwrap()
                .to_string_lossy()
                .as_ref()
        );
    }
    assert!(
        events.iter().any(|event| event["name"] == "analysis_stage"
            && event["args"]["request_id"].as_str() == Some(eval_id.as_str())),
        "semantic script stages lack correlation"
    );
}
