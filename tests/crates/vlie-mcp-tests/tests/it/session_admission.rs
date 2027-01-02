// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;

/// Run the public MCP transport with the supplied reader and writer policy.
fn observed_session<T>(
    host: &dyn EvalHost,
    reader: impl FnOnce(BufReader<Input>, Output, &dyn EvalHost) -> io::Result<()> + Send,
    client: impl FnOnce(Sender<Vec<u8>>, Receiver<Value>) -> T,
) -> (T, io::Result<()>) {
    let (send, input) = mpsc::channel();
    let (output, receive) = mpsc::channel();
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| {
            reader(
                BufReader::new(Input {
                    chunks: input,
                    current: Cursor::default(),
                }),
                Output(output, Vec::new()),
                host,
            )
        });
        let result = client(send, receive);
        (
            result,
            worker.join().expect("serve returns without panicking"),
        )
    })
}

#[test]
fn completed_calls_still_count_toward_the_invocation_limit() {
    let elapsed = Arc::new(AtomicU64::new(0));
    let clock = elapsed.clone();
    let start = Instant::now();
    let call = request(1, "tools/call", params(json!({"script":"1"})), MODERN);
    let ((), result) = observed_session(
        &Fixture::default(),
        move |input, output, host| {
            vlie_mcp::serve_with_shutdown(
                input,
                output,
                host,
                Path::new("selected"),
                "1.2.3",
                move || start + Duration::from_millis(clock.load(Ordering::Acquire)),
                || false,
            )
        },
        |send, replies| {
            // Every call completes and releases its ID before the next.
            for _ in 0..64 {
                send.send(frames(std::slice::from_ref(&call))).unwrap();
                let answer = receive(&replies);
                assert_eq!(answer["id"], 1, "{answer}");
                assert_eq!(answer["result"]["isError"], false, "{answer}");
            }
            elapsed.store(999, Ordering::Release);
            send.send(frames(std::slice::from_ref(&call))).unwrap();
            let reply = receive(&replies);
            assert_eq!(reply["id"], 1, "{reply}");
            assert_eq!(reply["error"]["code"], -32001, "{reply}");
            assert_eq!(
                reply["error"]["message"], "Evaluation rate limit reached",
                "{reply}"
            );

            let mut discovery = call.clone();
            discovery["method"] = json!("server/discover");
            send.send(frames(&[discovery])).unwrap();
            let reply = receive(&replies);
            assert_eq!(reply["result"]["resultType"], "complete", "{reply}");

            elapsed.store(1_000, Ordering::Release);
            send.send(frames(&[call])).unwrap();
            let answer = receive(&replies);
            assert_eq!(answer["id"], 1, "{answer}");
            assert_eq!(answer["result"]["isError"], false, "{answer}");
        },
    );
    result.unwrap();
}

#[test]
fn progress_uses_the_session_clock_for_window_start_and_renewal() {
    struct ProgressHost(Arc<AtomicU64>);

    impl EvalHost for ProgressHost {
        fn api_reference(&self) -> &str {
            ""
        }
        fn scripts(&self, _: &Path) -> Vec<PackagedScript> {
            Vec::new()
        }
        fn script_output(&self, _: &str) {}
        fn eval(
            &self,
            _: &Code,
            _: &EvalOptions,
            context: &EvalContext<'_>,
        ) -> Result<EvalOutcome, EvalError> {
            // Start the burst three quarters of the way through the window.
            self.0.store(750, Ordering::Release);
            for completed in 1..=17 {
                context.progress(completed, Some(99));
            }
            self.0.store(999, Ordering::Release);
            context.progress(18, None);
            self.0.store(1_000, Ordering::Release);
            context.progress(19, None);
            Ok(EvalOutcome::success(Vec::new()))
        }
    }

    let elapsed = Arc::new(AtomicU64::new(0));
    let host = ProgressHost(elapsed.clone());
    // Use a base far from the real monotonic clock so substituting it at
    // either window creation or notification emission breaks the renewal.
    let start = Instant::now() + Duration::from_secs(86_400);
    let mut call = request(1, "tools/call", params(json!({"script":"1"})), MODERN);
    call["params"]["_meta"]["progressToken"] = json!("clock");
    let (progress, result) = observed_session(
        &host,
        move |input, output, host| {
            vlie_mcp::serve_with_shutdown(
                input,
                output,
                host,
                Path::new("selected"),
                "1.2.3",
                move || start + Duration::from_millis(elapsed.load(Ordering::Acquire)),
                || false,
            )
        },
        |send, replies| {
            send.send(frames(&[call])).unwrap();
            let mut progress = Vec::new();
            loop {
                let frame = receive(&replies);
                if frame.get("id").is_some() {
                    assert_eq!(frame["id"], 1, "{frame}");
                    assert_eq!(frame["result"]["isError"], false, "{frame}");
                    break;
                }
                assert_eq!(frame["method"], "notifications/progress", "{frame}");
                assert_eq!(frame["params"]["progressToken"], "clock", "{frame}");
                progress.push(frame["params"].clone());
            }
            progress
        },
    );
    result.unwrap();
    let mut expected: Vec<_> = (1..=16)
        .map(|completed| json!({"progressToken":"clock","progress":completed,"total":99}))
        .collect();
    expected.push(json!({"progressToken":"clock","progress":19}));
    assert_eq!(progress, expected);
}

#[test]
fn cancellation_debug_records_exclude_untrusted_ids_and_reasons() {
    #[derive(Clone)]
    struct Capture(Arc<parking_lot::Mutex<Vec<u8>>>);
    impl Write for Capture {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct Hold {
        started: SyncSender<()>,
        cancelled: Sender<()>,
        release: parking_lot::Mutex<Receiver<()>>,
    }
    impl EvalHost for Hold {
        fn api_reference(&self) -> &str {
            ""
        }
        fn scripts(&self, _: &Path) -> Vec<PackagedScript> {
            Vec::new()
        }
        fn script_output(&self, _: &str) {}
        fn eval(
            &self,
            _: &Code,
            _: &EvalOptions,
            context: &EvalContext<'_>,
        ) -> Result<EvalOutcome, EvalError> {
            self.started.send(()).unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            while !context.is_cancelled() {
                assert!(
                    Instant::now() < deadline,
                    "host did not receive cancellation"
                );
                std::thread::yield_now();
            }
            self.cancelled.send(()).unwrap();
            // Keep the reservation alive until the cancelled progress token
            // is reused by another subscription.
            self.release
                .lock()
                .recv_timeout(Duration::from_secs(5))
                .unwrap();
            Ok(EvalOutcome::success(Vec::new()))
        }
    }

    let capture = Capture(Arc::new(parking_lot::Mutex::new(Vec::new())));
    let writer = capture.clone();
    let subscriber = tracing_subscriber::fmt()
        .without_time()
        .with_ansi(false)
        .with_max_level(tracing::Level::DEBUG)
        .with_writer(move || writer.clone())
        .finish();
    let (started, ready) = mpsc::sync_channel(0);
    let (cancelled, was_cancelled) = mpsc::channel();
    let (release, held) = mpsc::channel();
    let host = Hold {
        started,
        cancelled,
        release: parking_lot::Mutex::new(held),
    };
    let id = json!("private-request-id");
    let cancel = |request_id, reason| {
        json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{
            "requestId":request_id, "reason":reason
        }})
    };
    let valid = cancel(id.clone(), json!("private-password=secret\nsecond line"));
    let (replies, result) = observed_session(
        &host,
        move |input, output, host| {
            tracing::subscriber::with_default(subscriber, || {
                serve(input, output, host, Path::new("selected"), "1.2.3")
            })
        },
        |send, replies| {
            let listen = request(
                9,
                "subscriptions/listen",
                json!({"notifications":{}}),
                MODERN,
            );
            send.send(frames(std::slice::from_ref(&listen))).unwrap();
            assert_eq!(
                receive(&replies)["method"],
                "notifications/subscriptions/acknowledged"
            );
            let mut call = request(1, "tools/call", params(json!({"script":"held"})), MODERN);
            call["id"] = id.clone();
            call["params"]["_meta"]["progressToken"] = json!("token");
            send.send(frames(&[call])).unwrap();
            ready.recv_timeout(Duration::from_secs(5)).unwrap();
            send.send(frames(&[
                cancel(id.clone(), json!(17)),
                cancel(json!("unknown"), json!("unknown reason")),
                valid.clone(),
                valid.clone(),
                json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":9}}),
            ])).unwrap();
            was_cancelled.recv_timeout(Duration::from_secs(5)).unwrap();
            // The same subscription ID and cancelled call's progress token
            // must both be available again, without any cancellation reply.
            let mut again = listen;
            again["params"]["_meta"]["progressToken"] = json!("token");
            send.send(frames(&[again])).unwrap();
            let acknowledged = receive(&replies);
            assert_eq!(
                acknowledged["method"],
                "notifications/subscriptions/acknowledged"
            );
            assert_eq!(
                acknowledged["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"],
                9
            );
            release.send(()).unwrap();
            drop(send);
            replies
        },
    );
    result.unwrap();
    assert!(replies.try_iter().next().is_none());
    let log = String::from_utf8(capture.0.lock().clone()).unwrap();
    assert_eq!(log.lines().count(), 2, "{log}");
    assert_eq!(
        log.matches("cause=\"client cancellation\"").count(),
        2,
        "{log}"
    );
    assert!(log.contains("reason_supplied=true"), "{log}");
    assert!(log.contains("reason_supplied=false"), "{log}");
    assert!(log.contains("subscription=true"), "{log}");
    assert!(log.contains("subscription=false"), "{log}");
    for private in [
        "private-request-id",
        "private-password",
        "secret",
        "second line",
        "unknown reason",
    ] {
        assert!(!log.contains(private), "{log}");
    }
}

#[test]
fn shutdown_completes_only_live_modern_subscription_streams() {
    use std::sync::atomic::AtomicBool;

    for shutdown in [false, true] {
        let requested = AtomicBool::new(false);
        let (replies, result) = observed_session(
            &Fixture::default(),
            |input, output, host| {
                vlie_mcp::serve_with_shutdown(
                    input,
                    output,
                    host,
                    Path::new("selected"),
                    "1.2.3",
                    Instant::now,
                    || requested.load(Ordering::Acquire),
                )
            },
            |send, replies| {
                send.send(frames(&startup(LEGACY))).unwrap();
                assert_eq!(receive(&replies)["result"]["protocolVersion"], LEGACY);
                for id in 2..=4 {
                    send.send(frames(&[request(
                        id,
                        "subscriptions/listen",
                        json!({
                            "notifications":{"resourcesListChanged":id == 2}
                        }),
                        MODERN,
                    )]))
                    .unwrap();
                    let ack = receive(&replies);
                    assert_eq!(ack["method"], "notifications/subscriptions/acknowledged");
                    assert_eq!(
                        ack["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"],
                        id
                    );
                }
                send.send(frames(&[
                    json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":3}}),
                    request(5, "server/discover", json!({}), MODERN),
                ])).unwrap();
                assert_eq!(receive(&replies)["id"], 5);
                requested.store(shutdown, Ordering::Release);
                drop(send);
                replies
            },
        );
        result.unwrap();
        let messages: Vec<_> = replies.try_iter().collect();
        if shutdown {
            assert_eq!(messages.len(), 4, "{messages:?}");
            for (pair, id) in messages.as_chunks::<2>().0.iter().zip([2, 4]) {
                assert_eq!(pair[0]["method"], "notifications/cancelled");
                assert_eq!(pair[0]["params"]["requestId"], id);
                assert_eq!(pair[0]["params"]["reason"], "Server shutting down");
                assert_eq!(
                    pair[0]["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"],
                    id
                );
                assert_eq!(pair[1]["id"], id);
                assert_eq!(pair[1]["result"]["resultType"], "complete");
                assert_eq!(
                    pair[1]["result"]["_meta"]["io.modelcontextprotocol/subscriptionId"],
                    id
                );
            }
        } else {
            assert!(messages.is_empty(), "{messages:?}");
        }
    }
}
