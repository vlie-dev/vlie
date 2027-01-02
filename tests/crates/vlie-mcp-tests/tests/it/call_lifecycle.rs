// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn malformed_duplicate_request_cannot_reply_to_the_live_request_id() {
    let (started, ready) = mpsc::sync_channel(0);
    let host = Fixture {
        started: Some(started),
        ..Fixture::default()
    };
    let ((), result) = session(&host, |send, replies| {
        send.send(frames(&[request(
            1,
            "tools/call",
            params(json!({"script":"cancel"})),
            MODERN,
        )]))
        .unwrap();
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        send.send(frames(&[
            json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":[]}),
            json!({"jsonrpc":"2.0","id":1,"method":false}),
        ]))
        .unwrap();
        for _ in 0..2 {
            let error = receive(&replies);
            assert!(error.get("id").is_none(), "{error}");
            assert_eq!(error["error"]["code"], -32600, "{error}");
        }
        send.send(frames(&[
            json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}),
            request(2, "tools/list", json!({}), MODERN),
        ]))
        .unwrap();
        assert_eq!(receive(&replies)["id"], 2);
    });
    result.unwrap();
}

#[test]
fn modern_progress_tokens_must_be_strings_or_integers() {
    let mut invalid = request(1, "tools/call", params(json!({"script":"invalid"})), MODERN);
    invalid["params"]["_meta"]["progressToken"] = json!(42.5);
    let mut valid = request(2, "tools/call", params(json!({"script":"valid"})), MODERN);
    valid["params"]["_meta"]["progressToken"] = json!(42);
    let ((), result) = session(&Fixture::default(), |send, replies| {
        send.send(frames(&[invalid])).unwrap();
        let error = receive(&replies);
        assert_eq!(error["id"], 1);
        assert_eq!(error["error"]["code"], -32602);
        send.send(frames(&[valid])).unwrap();
        for step in [1, 2] {
            let progress = receive(&replies);
            assert_eq!(progress["params"]["progressToken"], 42);
            assert_eq!(progress["params"]["progress"], step);
        }
        assert_eq!(receive(&replies)["id"], 2);
    });
    result.unwrap();
}

#[test]
fn active_requests_reserve_progress_tokens_until_completion_or_cancellation() {
    let (started, ready) = mpsc::sync_channel(0);
    let host = Fixture {
        started: Some(started),
        ..Fixture::default()
    };
    let token = |mut frame: Value| {
        frame["params"]["_meta"]["progressToken"] = json!("shared-token");
        frame
    };
    let listen = |id| {
        token(request(
            id,
            "subscriptions/listen",
            json!({"notifications":{}}),
            MODERN,
        ))
    };
    let list = |id| token(request(id, "tools/list", json!({}), MODERN));
    let cancel =
        |id| json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":id}});
    let ((), result) = session(&host, |send, replies| {
        send.send(frames(&[token(request(
            1,
            "tools/call",
            params(json!({"script":"cancel"})),
            MODERN,
        ))]))
        .unwrap();
        ready.recv_timeout(Duration::from_secs(5)).unwrap();

        send.send(frames(&[list(2), listen(3)])).unwrap();
        for id in [2, 3] {
            let error = receive(&replies);
            assert_eq!(error["id"], id);
            assert_eq!(error["error"]["code"], -32602);
        }

        send.send(frames(&[cancel(1), listen(4), list(5)])).unwrap();
        assert_eq!(
            receive(&replies)["method"],
            "notifications/subscriptions/acknowledged"
        );
        let error = receive(&replies);
        assert_eq!(error["id"], 5);
        assert_eq!(error["error"]["code"], -32602);

        send.send(frames(&[
            cancel(4),
            token(request(
                6,
                "tools/call",
                params(json!({"script":"valid"})),
                MODERN,
            )),
        ]))
        .unwrap();
        for step in [1, 2] {
            let progress = receive(&replies);
            assert_eq!(progress["params"]["progressToken"], "shared-token");
            assert_eq!(progress["params"]["progress"], step);
        }
        assert_eq!(receive(&replies)["id"], 6);
        send.send(frames(&[list(7)])).unwrap();
        let answer = receive(&replies);
        assert_eq!(answer["id"], 7);
        assert_eq!(answer["result"]["tools"][0]["name"], "vlie_eval");
    });
    result.unwrap();
}

#[test]
fn cancellation_reaches_the_host_and_suppresses_its_reply() {
    for version in [MODERN, LEGACY] {
        let (started, ready) = mpsc::sync_channel(0);
        let host = Fixture {
            started: Some(started),
            ..Fixture::default()
        };
        let (replies, result) = session(&host, |send, replies| {
            let mut input = startup(version);
            let mut call = request(
                2,
                "tools/call",
                params(json!({"script":"cancel","verify":"none","max_steps":42})),
                version,
            );
            call["params"]["_meta"]["progressToken"] = if version == MODERN {
                json!(42)
            } else {
                json!(42.5)
            };
            input.push(call);
            send.send(frames(&input)).unwrap();
            ready.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(receive(&replies)["id"], 1);
            let cancel = json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":2}});
            send.send(frames(&[
                cancel,
                request(3, "tools/call", params(json!({"script":"after"})), version),
            ]))
            .unwrap();
            let reply = receive(&replies);
            assert_eq!(reply["id"], 3);
            assert_eq!(
                reply["result"]["content"][0]["text"],
                "selected|after|ParseOk|None"
            );
            replies
        });
        result.unwrap();
        assert!(replies.try_iter().next().is_none());
    }
}

#[test]
fn frame_limit_preserves_framing_and_uses_a_custom_error() {
    let mut input = vec![b' '; 1_048_577];
    input.extend_from_slice(b"{}\n");
    input.extend(frames(&[request(1, "tools/list", json!({}), MODERN)]));
    let output = exchange(&Fixture::default(), input, 2);
    assert_eq!(output.len(), 2);
    assert_eq!(output[0]["error"]["code"], -32000);
    assert_eq!(reply(&output, 1)["result"]["tools"][0]["name"], "vlie_eval");
}

#[test]
fn a_full_queue_still_accepts_cancellation_and_discovery() {
    let (started, ready) = mpsc::sync_channel(0);
    let host = Fixture {
        started: Some(started),
        ..Fixture::default()
    };
    let (replies, result) = session(&host, |send, replies| {
        let first = request(1, "tools/call", params(json!({"script":"cancel"})), MODERN);
        send.send(frames(&[first])).unwrap();
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        let mut rest = vec![request(
            1,
            "tools/call",
            params(json!({"script":"skipped"})),
            MODERN,
        )];
        rest.extend((2..=10).map(|id| {
            let script = if id == 2 { "skipped" } else { "queued" };
            request(id, "tools/call", params(json!({"script":script})), MODERN)
        }));
        rest.extend([
            json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":2}}),
            json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}),
            request(11, "server/discover", json!({}), MODERN),
        ]);
        send.send(frames(&rest)).unwrap();
        let output: Vec<_> = (0..10).map(|_| receive(&replies)).collect();
        assert!(output[0].get("id").is_none());
        assert_eq!(output[0]["error"]["code"], -32600);
        for id in 3..=9 {
            assert_eq!(reply(&output, id)["result"]["isError"], false);
        }
        assert_eq!(reply(&output, 10)["error"]["code"], -32001);
        assert_eq!(
            reply(&output, 11)["result"]["supportedVersions"],
            json!([MODERN, LEGACY])
        );
        replies
    });
    result.unwrap();
    assert!(replies.try_iter().next().is_none());
}

#[test]
fn eof_cancels_running_and_queued_calls() {
    let (started, ready) = mpsc::sync_channel(0);
    let (stopped, cancelled) = mpsc::channel();
    let host = Fixture {
        started: Some(started),
        stopped: Some(stopped),
        ..Fixture::default()
    };
    let (replies, result) = session(&host, |send, replies| {
        send.send(frames(&[request(
            1,
            "tools/call",
            params(json!({"script":"cancel"})),
            MODERN,
        )]))
        .unwrap();
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        send.send(frames(&[request(
            2,
            "tools/call",
            params(json!({"script":"skipped"})),
            MODERN,
        )]))
        .unwrap();
        replies
    });
    result.unwrap();
    cancelled.try_recv().unwrap();
    assert!(replies.try_iter().next().is_none());
}

#[test]
fn output_failure_cancels_evaluation_while_input_is_open() {
    let (started, ready) = mpsc::sync_channel(0);
    let (stopped, cancelled) = mpsc::channel();
    let host = Fixture {
        started: Some(started),
        stopped: Some(stopped),
        ..Fixture::default()
    };
    let ((), result) = session(&host, |send, replies| {
        let mut call = request(
            1,
            "tools/call",
            params(json!({"script":"write-fails"})),
            MODERN,
        );
        call["params"]["_meta"]["progressToken"] = json!(1);
        drop(replies);
        send.send(frames(&[call])).unwrap();
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        cancelled.recv_timeout(Duration::from_secs(5)).unwrap();
        // Unblock the reader if it was already waiting when the writer failed.
        let _ = send.send(frames(&[request(
            2,
            "tools/call",
            params(json!({"script":"skipped"})),
            MODERN,
        )]));
    });
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::BrokenPipe);
}

#[test]
fn evaluator_panic_replies_to_active_and_queued_requests() {
    let (started, ready) = mpsc::sync_channel(0);
    let host = Fixture {
        started: Some(started),
        panic_gate: Some(std::sync::Barrier::new(2)),
        ..Fixture::default()
    };
    let ((), result) = session(&host, |send, replies| {
        let call = |id, script, token| {
            let mut frame = request(id, "tools/call", params(json!({"script":script})), MODERN);
            frame["params"]["_meta"]["progressToken"] = json!(token);
            frame
        };
        send.send(frames(&[call(1, "panic", 11)])).unwrap();
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        send.send(frames(&[
            call(2, "queued", 12),
            call(3, "skipped", 13),
            json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":3}}),
            request(4, "server/discover", json!({}), MODERN),
        ]))
        .unwrap();
        let barrier = receive(&replies);
        assert_eq!(barrier["id"], 4, "{barrier}");
        host.panic_gate.as_ref().unwrap().wait();
        for id in [1, 2] {
            let error = receive(&replies);
            assert_eq!(error["jsonrpc"], "2.0", "{error}");
            assert_eq!(error["id"], id, "{error}");
            assert_eq!(error["error"]["code"], -32603, "{error}");
            assert!(
                error["error"]["message"]
                    .as_str()
                    .is_some_and(|text| !text.is_empty()),
                "{error}"
            );
            assert!(error.get("result").is_none());
        }
        // The worker is stopped, but no failed request holds an ID or token.
        let mut discover = request(1, "server/discover", json!({}), MODERN);
        discover["params"]["_meta"]["progressToken"] = json!(12);
        send.send(frames(&[discover, call(3, "not-run", 13)]))
            .unwrap();
        let discovery = receive(&replies);
        assert_eq!(discovery["id"], 1, "{discovery}");
        assert_eq!(discovery["result"]["resultType"], "complete", "{discovery}");
        let stopped = receive(&replies);
        assert_eq!(stopped["id"], 3, "{stopped}");
        assert_eq!(stopped["error"]["code"], -32603, "{stopped}");
        drop(send);
        assert!(replies.try_iter().next().is_none());
    });
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Other);
}

#[test]
fn evaluator_panic_is_returned_as_a_session_error() {
    let (started, ready) = mpsc::sync_channel(0);
    let host = Fixture {
        started: Some(started),
        ..Fixture::default()
    };
    let ((), result) = session(&host, |send, _| {
        send.send(frames(&[request(
            1,
            "tools/call",
            params(json!({"script":"panic"})),
            MODERN,
        )]))
        .unwrap();
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
    });
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Other);
}

/// The replies to a panic fail when the client has left. The session still
/// reports the panic, which came first.
#[test]
fn evaluator_panic_outranks_the_replies_a_departed_client_misses() {
    let (started, ready) = mpsc::sync_channel(0);
    let host = Fixture {
        started: Some(started),
        panic_gate: Some(std::sync::Barrier::new(2)),
        ..Fixture::default()
    };
    let ((), result) = session(&host, |send, replies| {
        send.send(frames(&[request(
            1,
            "tools/call",
            params(json!({"script":"panic"})),
            MODERN,
        )]))
        .unwrap();
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        drop(replies);
        host.panic_gate.as_ref().unwrap().wait();
    });
    let error = result.unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Other, "{error}");
}

/// REQ-0671, REQ-0790: invalid parameters reported by the evaluator (such as
/// an invalid overlay) are answered as protocol-level JSON-RPC `-32602` errors
/// rather than tool results, after delivering any log printed before failure.
#[test]
fn evaluator_invalid_params_becomes_json_rpc_error() {
    let mut call_params = params(json!({"script":"invalid-overlay"}));
    call_params["_meta"]["io.modelcontextprotocol/logLevel"] = json!("info");
    let call = request(1, "tools/call", call_params, MODERN);
    let host = Fixture::default();
    let output = exchange(&host, frames(&[call]), 1);
    assert_eq!(host.printed.lock().as_slice(), ["before invalid overlay\n"]);
    assert!(output[0].get("method").is_none(), "{output:?}");
    let response = reply(&output, 1);
    assert!(response.get("result").is_none(), "{response}");
    assert_eq!(response["error"]["code"], -32602, "{response}");
    assert_eq!(
        response["error"]["message"], "overlay path escapes workspace root",
        "{response}"
    );
}

#[test]
fn frame_limit_counts_the_newline_and_drains_only_the_oversized_frame() {
    let frame = request(1, "server/discover", json!({}), MODERN).to_string();
    let padded = |size: usize| {
        let mut bytes = frame.as_bytes().to_vec();
        bytes.resize(size - 1, b' ');
        bytes.push(b'\n');
        bytes
    };
    let mut input = padded(1_048_576);
    input.extend(padded(1_048_577));
    input.extend(padded(1_048_578));
    input.extend(frames(&[request(2, "tools/list", json!({}), MODERN)]));
    let output = exchange(&Fixture::default(), input, 4);
    assert_eq!(output[0]["id"], 1);
    assert_eq!(output[0]["result"]["resultType"], "complete");
    for frame in &output[1..3] {
        assert_eq!(frame["error"]["code"], -32000);
        assert!(frame.get("id").is_none());
    }
    assert_eq!(output[3]["id"], 2);
    assert_eq!(output[3]["result"]["tools"][0]["name"], "vlie_eval");
}

#[test]
fn output_failure_outranks_a_subsequent_evaluator_panic() {
    let (started, ready) = mpsc::sync_channel(0);
    let (stopped, cancelled) = mpsc::channel();
    let host = Fixture {
        started: Some(started),
        stopped: Some(stopped),
        ..Fixture::default()
    };
    let ((), result) = session(&host, |send, replies| {
        let mut call = request(
            1,
            "tools/call",
            params(json!({"script":"write-fails-then-panic"})),
            MODERN,
        );
        call["params"]["_meta"]["progressToken"] = json!(1);
        drop(replies);
        send.send(frames(&[call])).unwrap();
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        cancelled.recv_timeout(Duration::from_secs(5)).unwrap();
        drop(send);
    });
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::BrokenPipe);
}

#[test]
fn input_read_failure_is_returned_without_a_protocol_reply() {
    struct BrokenReader;
    impl Read for BrokenReader {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("input failed"))
        }
    }
    let mut output = Vec::new();
    let result = serve(
        BufReader::new(BrokenReader),
        &mut output,
        &Fixture::default(),
        Path::new("selected"),
        "1.2.3",
    );
    assert_eq!(result.unwrap_err().to_string(), "input failed");
    assert!(output.is_empty());
}

#[test]
fn shutdown_during_a_frame_read_skips_that_frame() {
    use std::sync::atomic::{AtomicBool, Ordering};

    struct StoppingReader<'a> {
        bytes: Cursor<Vec<u8>>,
        shutdown: &'a AtomicBool,
        stop: bool,
    }
    impl Read for StoppingReader<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let count = self.bytes.read(buffer)?;
            if count > 0 && self.stop {
                self.shutdown.store(true, Ordering::Release);
            }
            Ok(count)
        }
    }
    for stop in [false, true] {
        let shutdown = AtomicBool::new(false);
        let reader = StoppingReader {
            bytes: Cursor::new(frames(&[request(1, "server/discover", json!({}), MODERN)])),
            shutdown: &shutdown,
            stop,
        };
        let mut output = Vec::new();
        vlie_mcp::serve_with_shutdown(
            BufReader::new(reader),
            &mut output,
            &Fixture::default(),
            Path::new("selected"),
            "1.2.3",
            Instant::now,
            || shutdown.load(Ordering::Acquire),
        )
        .unwrap();
        if stop {
            assert!(output.is_empty());
        } else {
            let reply: Value = serde_json::from_slice(&output).unwrap();
            assert_eq!(reply["id"], 1);
            assert_eq!(reply["result"]["resultType"], "complete");
        }
    }
}
