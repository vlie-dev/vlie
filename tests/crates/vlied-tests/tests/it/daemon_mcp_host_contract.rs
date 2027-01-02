// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Contract tests for `vlied::mcp::ScriptHost` (`EvalHost`), `Failure`,
//! `text_source`, and `exit_code`.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use parking_lot::Mutex;
use serde_json::{Map, json};
use vlie_lsp_protocol::text_source::TextSource;
use vlie_mcp::{Code, EvalContext, EvalError, EvalHost as _, EvalOptions, MAX_OUTPUT_BYTES};
use vlie_runtime::evaluation::{EvalMode, Verify};
use vlie_script::{RunOutput, RunResult, ScriptError};
use vlied::mcp::{Answer, Failure, ScriptHost, exit_code, text_source};

fn options(root: PathBuf) -> EvalOptions {
    EvalOptions {
        root,
        args: Map::new(),
        no_sync: true,
        disk: false,
        base: None,
        mode: EvalMode::DryRun,
        verify: Verify::None,
        allow_dirty: false,
        max_output_bytes: MAX_OUTPUT_BYTES,
        max_steps: None,
    }
}

#[test]
fn script_host_metadata_print_and_eval_cover_inline_packaged_and_errors() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let printed = Arc::new(Mutex::new(String::new()));
    let printed_sink = Arc::clone(&printed);
    let mode = Arc::new(Mutex::new("ok"));
    let mode_answer = Arc::clone(&mode);
    let root_for_answer = root.clone();

    let host = ScriptHost::new(
        move |_script, _opts, _cancelled| match *mode_answer.lock() {
            "ok" => Ok(Answer {
                output: RunOutput {
                    log: "printed line\n".to_owned(),
                    result: Ok(RunResult {
                        text: "42".to_owned(),
                        diagnostics: vec![json!({
                            "file": "src/A.java",
                            "severity": "error",
                            "code": "J0001",
                            "message": "unresolved",
                            "line": 0,
                            "col": 0,
                            "end_line": 0,
                            "end_col": 1
                        })],
                        overlay_text_sources: Vec::new(),
                        transaction: None,
                        next_pass: false,
                        gate_pending: false,
                        transaction_report: None,
                    }),
                },
                unsaved: vec![root_for_answer.join("src/A.java")],
            }),
            "invalid_overlay" => Ok(Answer {
                output: RunOutput {
                    log: "before overlay error\n".to_owned(),
                    result: Err(ScriptError::InvalidOverlay("bad overlay path".to_owned())),
                },
                unsaved: Vec::new(),
            }),
            "untrusted" => Err(Failure::Untrusted("workspace not trusted".to_owned())),
            "cancelled" => Err(Failure::cancelled()),
            "panicked" => Err(Failure::panicked()),
            other => Err(Failure::tool(format!("tool error: {other}"))),
        },
        move |text| printed_sink.lock().push_str(text),
    );

    assert!(!host.api_reference().is_empty());
    let scripts = host.scripts(&root);
    assert!(!scripts.is_empty());
    assert!(scripts.iter().all(|script| !script.name.is_empty()));
    host.script_output("hello mcp\n");
    assert_eq!(&*printed.lock(), "hello mcp\n");

    let cancelled = Arc::new(AtomicBool::new(false));
    let progress = |_: u64, _: Option<u64>| {};
    let ctx = EvalContext::new(&cancelled, &progress);

    // Inline script returning value, diagnostic, and unsaved provenance.
    let outcome = host
        .eval(
            &Code::Inline("workspace_call()".to_owned()),
            &options(root.clone()),
            &ctx,
        )
        .unwrap();
    let response = vlie_mcp::result::bounded_response(outcome, MAX_OUTPUT_BYTES, true, "0.1.0");
    assert_eq!(response["isError"], false);
    let text_blocks: Vec<&str> = response["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|block| block["text"].as_str())
        .collect();
    assert!(text_blocks.iter().any(|text| text.contains("42")));
    assert!(
        text_blocks
            .iter()
            .any(|text| text.contains("src/A.java") && text.contains("overlay")),
        "{text_blocks:?}"
    );

    // InvalidOverlay maps to protocol-level EvalError::InvalidParams with log.
    *mode.lock() = "invalid_overlay";
    let Err(err) = host.eval(
        &Code::Inline("workspace_call()".to_owned()),
        &options(root.clone()),
        &ctx,
    ) else {
        panic!("expected InvalidParams error");
    };
    assert_eq!(
        err,
        EvalError::InvalidParams {
            message: "bad overlay path".to_owned(),
            log: "before overlay error\n".to_owned(),
        }
    );

    // Untrusted failure maps to EvalError::Untrusted.
    *mode.lock() = "untrusted";
    let Err(err) = host.eval(
        &Code::Inline("workspace_call()".to_owned()),
        &options(root.clone()),
        &ctx,
    ) else {
        panic!("expected Untrusted error");
    };
    assert_eq!(
        err,
        EvalError::Untrusted("workspace not trusted".to_owned())
    );

    // Tool-level failures (cancelled, panicked, generic) become tool error outcomes.
    for (case, expected_fragment) in [
        ("cancelled", "cancelled"),
        ("panicked", "panicked"),
        ("custom", "tool error: custom"),
    ] {
        *mode.lock() = case;
        let outcome = host
            .eval(
                &Code::Inline("workspace_call()".to_owned()),
                &options(root.clone()),
                &ctx,
            )
            .unwrap();
        let response = vlie_mcp::result::bounded_response(outcome, MAX_OUTPUT_BYTES, true, "0.1.0");
        assert_eq!(response["isError"], true, "{case}: {response}");
        let body = response.to_string().to_lowercase();
        assert!(body.contains(expected_fragment), "{case}: {body}");
    }

    // Unknown packaged script returns a tool error outcome without invoking `answer`.
    let outcome = host
        .eval(
            &Code::Packaged("no-such-script".to_owned()),
            &options(root.clone()),
            &ctx,
        )
        .unwrap();
    let response = vlie_mcp::result::bounded_response(outcome, MAX_OUTPUT_BYTES, true, "0.1.0");
    assert_eq!(response["isError"], true);

    // Commit mode on an untrusted workspace is refused with EvalError::Untrusted.
    let mut commit_opts = options(root.clone());
    commit_opts.mode = EvalMode::Commit;
    let Err(err) = host.eval(&Code::Inline("1".to_owned()), &commit_opts, &ctx) else {
        panic!("expected Untrusted error for commit mode");
    };
    assert!(matches!(err, EvalError::Untrusted(msg) if msg.contains("vlie trust --grant")));

    // Pure read-only exploration (`api()`) completes without calling `answer`.
    *mode.lock() = "panicked";
    let mut explore_opts = options(root);
    explore_opts.mode = EvalMode::ReadOnly;
    let explored = host
        .eval(&Code::Inline("api()".to_owned()), &explore_opts, &ctx)
        .unwrap();
    let response = vlie_mcp::result::bounded_response(explored, MAX_OUTPUT_BYTES, true, "0.1.0");
    assert_eq!(response["isError"], false, "{response}");
}

#[test]
fn mcp_helpers_cover_text_source_and_exit_code() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options(dir.path().to_path_buf());
    assert_eq!(text_source(&opts), TextSource::Overlay);
    opts.disk = true;
    assert_eq!(text_source(&opts), TextSource::Disk);

    assert_eq!(exit_code(Ok(()), dir.path()), 0);
    assert_eq!(
        exit_code(Err(io::Error::other("pipe closed")), dir.path()),
        2
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn daemon_mcp_session_thread_serves_initialize_eval_and_trust_transitions() {
    use std::ffi::OsString;
    use std::time::Duration;
    use vlie::daemon::{CALL_ID, Call, Method, Outcome, RequestId, from_payload, to_payload};
    use vlie_ipc::{Endpoint, Message, StreamKind};
    use vlied::daemon::{accept_calls, host::DaemonHost};
    use vlied_transport::listen::Listeners;

    let ws_a = tempfile::tempdir().unwrap();
    let ws_b = tempfile::tempdir().unwrap();
    let root_a = ws_a.path().canonicalize().unwrap();
    let root_b = ws_b.path().canonicalize().unwrap();
    std::fs::write(root_a.join("A.java"), "class A { int a = 1; }\n").unwrap();
    std::fs::write(root_b.join("B.java"), "class B { int b = 2; }\n").unwrap();

    // 1. Real daemon `accept_calls` serving `vlie mcp <root_a>` spawns the
    //    `"vlie-mcp-session"` evaluation thread (configured with
    //    `vlie_runtime::depth::stack_size()`) and serves live JSON-RPC messages.
    #[cfg(unix)]
    let run_dir = {
        use std::os::unix::fs::PermissionsExt as _;
        tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(std::path::Path::new("/tmp").canonicalize().unwrap())
            .unwrap()
    };
    #[cfg(not(unix))]
    let run_dir = tempfile::tempdir().unwrap();

    let endpoint = Endpoint::in_directory("mcp-thread-test", run_dir.path()).unwrap();
    endpoint.create_run_dir().unwrap();
    let listeners = Listeners::new(endpoint.bind().unwrap(), None);
    let host = Arc::new(DaemonHost::of_this_process(None).unwrap());
    let server_ep = Endpoint::in_directory("mcp-thread-test", run_dir.path()).unwrap();
    let server_host = Arc::clone(&host);
    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<&'static str>();
    let server = tokio::spawn(async move {
        let signal = Some(async move { stop_rx.await.unwrap_or("stop") });
        accept_calls(
            &server_ep,
            listeners,
            Duration::from_secs(60),
            &server_host,
            signal,
        )
        .await
    });

    let mut channel = endpoint.connect().await.unwrap();
    let call = Call {
        request_id: RequestId::generate(),
        client_pid: std::process::id(),
        engine: std::env::current_exe().unwrap().into_os_string(),
        args: vec![
            OsString::from("mcp"),
            OsString::from("--root"),
            root_a.as_os_str().to_owned(),
        ],
        path_map: Vec::new(),
        directory: root_a.as_os_str().to_owned(),
        environment: std::env::vars_os()
            .filter(|(k, _)| k != vlie_ipc::TOKEN_VAR)
            .collect(),
        umask: vlie::daemon::umask(),
        stdout_terminal: false,
        stderr_terminal: false,
        one_stream: false,
        no_release_check: true,
    };
    channel
        .send(&Message::Request {
            id: CALL_ID,
            method: Method::Command.name().to_owned(),
            payload: to_payload(&call).unwrap(),
        })
        .await
        .unwrap();

    // Wait for input credit progress confirming the in-process MCP session started.
    let credit = channel.receive().await.unwrap().expect("input credit");
    assert!(matches!(credit, Message::Progress { .. }), "{credit:?}");

    let init = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": { "name": "test-client", "version": "1.0" }
        }
    });
    let initialized = json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized"
    });
    let eval_req = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {
            "name": "vlie_eval",
            "arguments": {
                "script": "len(workspace.files().items)",
                "no_sync": true
            }
        }
    });
    let payload = format!("{init}\n{initialized}\n{eval_req}\n");
    channel
        .send(&Message::Stream {
            id: CALL_ID,
            kind: StreamKind::Stdin,
            bytes: payload.into_bytes(),
        })
        .await
        .unwrap();

    let mut stdout_buf = Vec::new();
    let mut saw_init = false;
    let mut saw_eval = false;
    while !saw_eval {
        match tokio::time::timeout(Duration::from_secs(60), channel.receive())
            .await
            .expect("mcp response timeout")
            .unwrap()
        {
            Some(Message::Stream {
                kind: StreamKind::Stdout,
                bytes,
                ..
            }) => {
                stdout_buf.extend_from_slice(&bytes);
                let text = String::from_utf8_lossy(&stdout_buf);
                for line in text.lines() {
                    if let Ok(msg) = serde_json::from_str::<serde_json::Value>(line) {
                        if msg["id"] == 1 {
                            saw_init = true;
                        } else if msg["id"] == 2 {
                            assert_eq!(msg["result"]["isError"], false, "{msg}");
                            assert!(msg.to_string().contains('1'), "{msg}");
                            saw_eval = true;
                        }
                    }
                }
            }
            Some(Message::Stream { .. } | Message::Progress { .. }) => {}
            other => panic!("unexpected message before eval reply: {other:?}"),
        }
    }
    assert!(saw_init, "initialize response received");
    assert!(saw_eval, "vlie_eval response received from real MCP thread");

    // Close stdin cleanly and confirm MCP session exits 0.
    channel
        .send(&Message::StreamEnd {
            id: CALL_ID,
            kind: StreamKind::Stdin,
        })
        .await
        .unwrap();
    loop {
        match tokio::time::timeout(Duration::from_secs(60), channel.receive())
            .await
            .expect("mcp exit timeout")
            .unwrap()
        {
            Some(Message::Response { payload, .. }) => {
                let outcome: Outcome = from_payload(&payload).unwrap();
                assert_eq!(outcome, Outcome::Exited(0));
                break;
            }
            Some(_) => {}
            None => panic!("channel closed without Outcome"),
        }
    }
    drop(channel);
    let _ = stop_tx.send("stop");
    let _ = tokio::time::timeout(Duration::from_secs(10), server).await;

    // 2. Trust transition (`trust_workspace` -> `revoke_workspace`) governs
    //    `EvalMode::Commit` on the same root, while concurrent distinct roots
    //    evaluate independently.
    let commit_host = ScriptHost::new(
        |_script, opts, _cancelled| {
            Ok(Answer {
                output: RunOutput {
                    log: String::new(),
                    result: Ok(RunResult {
                        text: format!("\"{}\"", opts.root.display()),
                        diagnostics: Vec::new(),
                        overlay_text_sources: Vec::new(),
                        transaction: None,
                        next_pass: false,
                        gate_pending: false,
                        transaction_report: None,
                    }),
                },
                unsaved: Vec::new(),
            })
        },
        |_| {},
    );
    let cancelled = Arc::new(AtomicBool::new(false));
    let progress = |_: u64, _: Option<u64>| {};
    let ctx = EvalContext::new(&cancelled, &progress);
    let mut commit_a = options(root_a.clone());
    commit_a.mode = EvalMode::Commit;
    assert!(matches!(
        commit_host.eval(&Code::Inline("1".to_owned()), &commit_a, &ctx),
        Err(EvalError::Untrusted(_))
    ));
    vlie_sync_dispatch::trust_workspace(&root_a).unwrap();
    let trusted = commit_host
        .eval(&Code::Inline("1".to_owned()), &commit_a, &ctx)
        .unwrap();
    let trusted_resp = vlie_mcp::result::bounded_response(trusted, MAX_OUTPUT_BYTES, true, "0.1.0");
    assert_eq!(trusted_resp["isError"], false);
    vlie_sync_dispatch::revoke_workspace(&root_a).unwrap();
    assert!(matches!(
        commit_host.eval(&Code::Inline("1".to_owned()), &commit_a, &ctx),
        Err(EvalError::Untrusted(_))
    ));

    // Concurrent distinct-root evaluations keep root answers isolated.
    let (res_a, res_b) = std::thread::scope(|scope| {
        let ha = scope.spawn(|| {
            let progress = |_: u64, _: Option<u64>| {};
            let local_ctx = EvalContext::new(&cancelled, &progress);
            commit_host
                .eval(
                    &Code::Inline("1".to_owned()),
                    &options(root_a.clone()),
                    &local_ctx,
                )
                .unwrap()
        });
        let hb = scope.spawn(|| {
            let progress = |_: u64, _: Option<u64>| {};
            let local_ctx = EvalContext::new(&cancelled, &progress);
            commit_host
                .eval(
                    &Code::Inline("1".to_owned()),
                    &options(root_b.clone()),
                    &local_ctx,
                )
                .unwrap()
        });
        (ha.join().unwrap(), hb.join().unwrap())
    });
    let json_a = vlie_mcp::result::bounded_response(res_a, MAX_OUTPUT_BYTES, true, "0.1.0");
    let json_b = vlie_mcp::result::bounded_response(res_b, MAX_OUTPUT_BYTES, true, "0.1.0");
    assert!(
        json_a
            .to_string()
            .contains(root_a.to_string_lossy().as_ref())
    );
    assert!(
        json_b
            .to_string()
            .contains(root_b.to_string_lossy().as_ref())
    );
}
