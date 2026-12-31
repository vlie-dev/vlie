// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use std::io::{self, BufReader, Cursor, Read, Write};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use vlie_mcp::{
    Code, EvalContext, EvalError, EvalHost, EvalItem, EvalOptions, EvalOutcome, PackagedScript,
    serve,
};

mod scripts;

const MODERN: &str = "2026-07-28";
const LEGACY: &str = "2025-11-25";

#[derive(Default)]
struct Fixture {
    started: Option<SyncSender<()>>,
    stopped: Option<Sender<()>>,
    scripts: parking_lot::Mutex<Vec<PackagedScript>>,
}

impl EvalHost for Fixture {
    fn api_reference(&self) -> &str {
        "fixture API\nsecond line"
    }

    fn scripts(&self, _: &Path) -> Vec<PackagedScript> {
        self.scripts.lock().clone()
    }

    fn eval(
        &self,
        code: &Code,
        options: &EvalOptions,
        context: &EvalContext<'_>,
    ) -> Result<EvalOutcome, EvalError> {
        let script = match code {
            Code::Inline(script) => script.as_str(),
            Code::Packaged(name) if name == "untrusted" => {
                return Err(EvalError::Untrusted("run 'vlie sync --trust'".into()));
            }
            Code::Packaged(name) => {
                return Ok(EvalOutcome::success(vec![EvalItem::Result(format!(
                    "{name}|{}|{}",
                    json!(options.args),
                    options.no_sync
                ))]));
            }
        };
        Ok(match script {
            "printing" => EvalOutcome::success(vec![EvalItem::Result("7".into())])
                .with_log("one\ntwo\n".into()),
            "large-result" => EvalOutcome::success(vec![EvalItem::Result(large_text(false))]),
            "cancel" | "write-fails" => {
                self.started
                    .as_ref()
                    .expect("cancellation fixture provides a start signal")
                    .send(())
                    .expect("reader receives the start signal");
                if script == "write-fails" {
                    context.progress(1, None);
                }
                let deadline = Instant::now() + Duration::from_secs(5);
                while !context.is_cancelled() {
                    assert!(
                        Instant::now() < deadline,
                        "host did not receive cancellation"
                    );
                    std::thread::yield_now();
                }
                if let Some(stopped) = &self.stopped {
                    stopped.send(()).expect("test observes cancellation");
                }
                context.progress(1, None);
                EvalOutcome::success(vec![EvalItem::Text("cancelled".into())])
            }
            "error" => EvalOutcome::error("invalid Starlark"),
            "invalid-overlay" => {
                return Err(EvalError::InvalidParams {
                    message: "overlay path escapes workspace root".into(),
                    log: "before invalid overlay\n".into(),
                });
            }
            "disk" => EvalOutcome::success(vec![EvalItem::Result(options.disk.to_string())]),
            "sources" => EvalOutcome::success(vec![
                EvalItem::Result("1".into()),
                diagnostic("A.java", &"long ".repeat(100)),
            ])
            .with_text_sources(SOURCES.into()),
            "large-error" => EvalOutcome::error(large_text(true)),
            "large-text" => EvalOutcome::success(vec![EvalItem::Text(large_text(false))]),
            "skipped" => panic!("a cancelled queued call reached the host"),
            "panic" => {
                self.started
                    .as_ref()
                    .expect("panic fixture provides a start signal")
                    .send(())
                    .expect("test receives the start signal");
                panic!("fixture host panicked");
            }
            "diagnostics" => EvalOutcome::success(vec![
                diagnostic("A.java", "small"),
                diagnostic("B.kt", &"😀\"\n".repeat(300)),
                diagnostic("B.kt", "also omitted"),
            ]),
            _ => {
                context.progress(1, Some(2));
                context.progress(1, Some(2));
                context.progress(2, Some(2));
                EvalOutcome::success(vec![EvalItem::Text(format!(
                    "{}|{script}|{:?}|{:?}",
                    options.root.display(),
                    options.verify,
                    options.max_steps
                ))])
            }
        })
    }
}

const SOURCES: &str = "{\"file\":\"Clean.java\",\"text_source\":\"overlay\"}\n";

fn large_text(is_error: bool) -> String {
    if is_error {
        format!("invalid Starlark: {}", "😀\"\n\u{1}\\é".repeat(40))
    } else {
        "😀\"\n\u{1}\\é".repeat(20_000)
    }
}

fn diagnostic(file: &str, message: &str) -> EvalItem {
    EvalItem::Diagnostic {
        object: json!({
            "file": file, "code": "J06004", "severity": "error", "message": message,
            "range": { "start": {"line":0,"character":0}, "end":{"line":0,"character":1} },
            "tags": [], "relatedInformation": [], "rule": null, "fixes": []
        }),
        text: format!("{file}:1:1: error[J06004]: {message}"),
    }
}

fn request(id: u32, method: &str, mut params: Value, version: &str) -> Value {
    if version != LEGACY {
        params["_meta"]["io.modelcontextprotocol/protocolVersion"] = json!(version);
        params["_meta"]["io.modelcontextprotocol/clientCapabilities"] = json!({});
    }
    json!({"jsonrpc":"2.0", "id":id, "method":method, "params":params})
}

fn startup(version: &str) -> Vec<Value> {
    if version == LEGACY {
        vec![
            request(
                1,
                "initialize",
                json!({
                    "protocolVersion":LEGACY, "capabilities":{"roots":{}},
                    "clientInfo":{"name":"fixture","version":"1"}
                }),
                LEGACY,
            ),
            json!({"jsonrpc":"2.0", "method":"notifications/initialized"}),
        ]
    } else {
        vec![request(1, "server/discover", json!({}), version)]
    }
}

fn frames(messages: &[Value]) -> Vec<u8> {
    messages
        .iter()
        .map(|message| format!("{message}\n"))
        .collect::<String>()
        .into_bytes()
}

// Keeping the request sender alive lets tests observe replies while the
// session is still blocked reading its next frame.
struct Input {
    chunks: Receiver<Vec<u8>>,
    current: Cursor<Vec<u8>>,
}

impl Read for Input {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let count = self.current.read(buf)?;
        if count > 0 {
            return Ok(count);
        }
        let Ok(next) = self.chunks.recv() else {
            return Ok(0);
        };
        self.current = Cursor::new(next);
        self.current.read(buf)
    }
}

struct Output(Sender<Value>, Vec<u8>);

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.1.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        let line = self.1.strip_suffix(b"\n").expect("reply ends in a newline");
        let frame = serde_json::from_slice(line).expect("reply is a JSON frame");
        self.1.clear();
        self.0
            .send(frame)
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }
}

fn receive(replies: &Receiver<Value>) -> Value {
    replies
        .recv_timeout(Duration::from_secs(5))
        .expect("server sends a frame")
}

fn session<T>(
    host: &Fixture,
    client: impl FnOnce(Sender<Vec<u8>>, Receiver<Value>) -> T,
) -> (T, io::Result<()>) {
    let (send, input) = mpsc::channel();
    let (output, receive) = mpsc::channel();
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| {
            let input = BufReader::new(Input {
                chunks: input,
                current: Cursor::default(),
            });
            serve(
                input,
                Output(output, Vec::new()),
                host,
                Path::new("selected"),
                "1.2.3",
            )
        });
        let result = client(send, receive);
        (
            result,
            worker.join().expect("serve returns without panicking"),
        )
    })
}

fn exchange(host: &Fixture, input: Vec<u8>, count: usize) -> Vec<Value> {
    let ((mut output, replies), result) = session(host, |send, replies| {
        send.send(input).expect("server reads the request frames");
        let output: Vec<_> = (0..count).map(|_| receive(&replies)).collect();
        drop(send);
        (output, replies)
    });
    result.expect("session exits at EOF");
    output.extend(replies.try_iter());
    assert_eq!(output.len(), count);
    output
}

fn reply(output: &[Value], id: u32) -> &Value {
    output
        .iter()
        .find(|frame| frame["id"] == id)
        .unwrap_or_else(|| panic!("missing response for request {id}"))
}

fn params(arguments: Value) -> Value {
    let mut params = json!({"name":"vlie_eval"});
    params["arguments"] = arguments;
    params
}

#[test]
fn discovery_and_one_tool_in_both_revisions() {
    for version in [MODERN, LEGACY] {
        let mut input = startup(version);
        input.extend([
            request(2, "tools/list", json!({}), version),
            request(3, "tools/list", json!({}), version),
            request(4, "resources/list", json!({}), version),
            request(5, "resources/read", json!({"uri":"vlie://api"}), version),
            request(6, "resources/templates/list", json!({}), version),
        ]);
        let output = exchange(&Fixture::default(), frames(&input), 6);
        let hello = &reply(&output, 1)["result"];
        assert_eq!(
            hello["capabilities"],
            json!({"tools":{},"resources":{"listChanged":true},"logging":{}})
        );
        if version == MODERN {
            assert_eq!(hello["supportedVersions"], json!([MODERN, LEGACY]));
            assert_eq!(
                hello["_meta"]["io.modelcontextprotocol/serverInfo"]["version"],
                "1.2.3"
            );
        } else {
            assert_eq!(hello["protocolVersion"], LEGACY);
            assert_eq!(hello["serverInfo"]["version"], "1.2.3");
        }
        let tools = &reply(&output, 2)["result"]["tools"];
        assert_eq!(tools, &reply(&output, 3)["result"]["tools"]);
        let [tool] = tools.as_array().unwrap().as_slice() else {
            panic!("expected exactly one tool")
        };
        let name = tool["name"].as_str().unwrap();
        assert_eq!(name, "vlie_eval");
        assert!((1..=128).contains(&name.len()));
        assert!(
            name.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
        );
        assert_eq!(
            tool["annotations"],
            json!({"destructiveHint":true,"readOnlyHint":false})
        );
        assert_eq!(
            tool["inputSchema"]["properties"]["max_output_bytes"]["default"],
            262_144
        );
        assert_eq!(
            tool["inputSchema"]["properties"]["mode"]["default"],
            "read_only"
        );
        assert_eq!(
            tool["inputSchema"]["properties"]["mode"]["enum"],
            json!(["read_only", "dry_run", "commit"])
        );
        assert_eq!(
            tool["inputSchema"]["properties"]["verify"]["enum"],
            json!(["none", "parse_ok", "no_new_errors"])
        );
        assert_eq!(
            reply(&output, 4)["result"]["resources"][0]["uri"],
            "vlie://api"
        );
        assert_eq!(
            reply(&output, 5)["result"]["contents"][0]["text"],
            "fixture API\nsecond line"
        );
        assert_eq!(reply(&output, 6)["result"]["resourceTemplates"], json!([]));
        for id in 1..=6 {
            let result = &reply(&output, id)["result"];
            assert_eq!(result["ttlMs"], 0);
            assert_eq!(result["cacheScope"], "private");
            if version == MODERN {
                assert_eq!(result["resultType"], "complete");
            }
        }
    }
}

#[test]
fn call_state_and_progress_are_request_local() {
    for version in [MODERN, LEGACY] {
        let mut input = if version == MODERN {
            vec![]
        } else {
            startup(version)
        };
        let args = json!({"script":"same","verify":"none","max_steps":42});
        let mut with_token = request(2, "tools/call", params(args.clone()), version);
        with_token["params"]["_meta"]["progressToken"] = json!("only-this-call");
        input.extend([
            with_token,
            request(3, "tools/call", params(args), version),
            request(
                4,
                "tools/call",
                params(json!({"script":"default"})),
                version,
            ),
            request(
                5,
                "tools/call",
                params(json!({"script":"same","verify":"parse_ok","max_steps":42})),
                version,
            ),
            request(
                6,
                "tools/call",
                params(json!({"script":"same","verify":"no_new_errors","max_steps":42})),
                version,
            ),
        ]);
        let output = exchange(
            &Fixture::default(),
            frames(&input),
            if version == MODERN { 7 } else { 8 },
        );
        assert_eq!(reply(&output, 2)["result"], reply(&output, 3)["result"]);
        assert_eq!(
            reply(&output, 2)["result"]["content"][0]["text"],
            "selected|same|None|Some(42)"
        );
        assert_eq!(
            reply(&output, 4)["result"]["content"][0]["text"],
            "selected|default|ParseOk|None"
        );
        assert_eq!(
            reply(&output, 5)["result"]["content"][0]["text"],
            "selected|same|ParseOk|Some(42)"
        );
        assert_eq!(
            reply(&output, 6)["result"]["content"][0]["text"],
            "selected|same|NoNewErrors|Some(42)"
        );
        let notifications: Vec<_> = output
            .iter()
            .enumerate()
            .filter(|(_, f)| f["method"].is_string())
            .collect();
        assert_eq!(notifications.len(), 2);
        let result_index = output.iter().position(|f| f["id"] == 2).unwrap();
        for (index, (position, frame)) in notifications.into_iter().enumerate() {
            assert!(position < result_index);
            assert_eq!(frame["method"], "notifications/progress");
            assert_eq!(frame["params"]["progressToken"], "only-this-call");
            assert_eq!(frame["params"]["progress"], index + 1);
        }
    }
}

#[test]
fn validation_distinguishes_protocol_errors_from_correctable_calls() {
    for version in [MODERN, LEGACY] {
        let mut input = startup(version);
        input.extend([
            request(2, "tools/call", params(json!({"script":"error"})), version),
            request(
                3,
                "tools/call",
                params(json!({"script":"x","mode":"invalid"})),
                version,
            ),
            request(4, "tools/call", params(json!({"script":7})), version),
            request(5, "tools/call", json!({"arguments":{}}), version),
            request(6, "missing", json!({}), version),
            request(
                7,
                "resources/read",
                json!({"uri":"vlie://missing"}),
                version,
            ),
            request(8, "ping", json!({}), "1900-01-01"),
            request(9, "tools/call", json!({"name":"missing"}), version),
            request(
                10,
                "tools/call",
                params(json!({"script":"x","max_output_bytes":0})),
                version,
            ),
            request(
                11,
                "tools/call",
                params(json!({"script":"x","max_steps":0})),
                version,
            ),
            json!({"jsonrpc":"2.0","id":12,"method":"tools/list","params":[]}),
            json!({"jsonrpc":"2.0","id":13,"method":false}),
            json!({
                "jsonrpc":"2.0", "id":14, "method":"tools/list",
                "params":{"_meta":{"io.modelcontextprotocol/protocolVersion":MODERN}}
            }),
            json!({"jsonrpc":"2.0","id":14.5,"method":"tools/list"}),
            request(
                15,
                "tools/call",
                params(json!({"script":"x","name":"y"})),
                version,
            ),
            request(16, "tools/call", params(json!({})), version),
            request(
                17,
                "tools/call",
                params(json!({"name":"y","args":[]})),
                version,
            ),
            request(
                18,
                "tools/call",
                params(json!({"name":"y","no_sync":1})),
                version,
            ),
            request(
                19,
                "tools/call",
                params(json!({"script":"42","mode":"dry_run","base":"HEAD"})),
                version,
            ),
            request(
                20,
                "tools/call",
                params(json!({"script":"42","mode":"commit","base":"HEAD"})),
                version,
            ),
        ]);
        let output = exchange(
            &Fixture::default(),
            [frames(&input), b"{bad json\n[]\n".to_vec()].concat(),
            23,
        );
        for id in [2, 3, 4, 10, 11, 15, 16, 17, 18, 19, 20] {
            assert_eq!(reply(&output, id)["result"]["isError"], true, "{id}");
        }
        assert_eq!(
            reply(&output, 2)["result"]["content"][0]["text"],
            "invalid Starlark"
        );
        for id in [19, 20] {
            let reply = reply(&output, id);
            assert!(
                reply["result"]["content"][0]["text"]
                    .as_str()
                    .unwrap()
                    .contains("base is read_only"),
                "{reply}"
            );
        }
        for (id, code) in [
            (5, -32602),
            (6, -32601),
            (7, -32602),
            (8, -32022),
            (9, -32602),
            (12, -32602),
            (13, -32600),
            (14, -32602),
        ] {
            assert_eq!(reply(&output, id)["error"]["code"], code, "{id}");
        }
        let uncorrelated: Vec<_> = output
            .iter()
            .filter(|frame| frame.get("id").is_none())
            .map(|frame| &frame["error"]["code"])
            .collect();
        assert_eq!(
            uncorrelated,
            [&json!(-32600), &json!(-32700), &json!(-32600)]
        );
    }
}

#[test]
fn bounded_results_keep_diagnostic_objects_and_text_in_sync() {
    let input = [
        request(
            1,
            "tools/call",
            params(json!({"script":"diagnostics"})),
            MODERN,
        ),
        request(
            2,
            "tools/call",
            params(json!({"script":"diagnostics","max_output_bytes":512})),
            MODERN,
        ),
        request(
            3,
            "tools/call",
            params(json!({"script":"diagnostics","max_output_bytes":256})),
            MODERN,
        ),
    ];
    let output = exchange(&Fixture::default(), frames(&input), 3);
    let full = &reply(&output, 1)["result"];
    assert_eq!(full["content"].as_array().unwrap().len(), 3);
    assert_eq!(
        full["structuredContent"]["diagnostics"][0]["file"],
        "A.java"
    );
    assert_eq!(
        full["content"][0]["text"],
        "A.java:1:1: error[J06004]: small"
    );
    let limited = &reply(&output, 2)["result"];
    assert!(limited.to_string().len() <= 512);
    assert_eq!(
        limited["structuredContent"]["diagnostics"],
        json!([full["structuredContent"]["diagnostics"][0]])
    );
    assert_eq!(limited["content"], json!([full["content"][0]]));
    assert_eq!(limited["truncated"], true);
    assert_eq!(
        limited["summary"],
        json!({"omittedResults":2,"omittedFiles":1})
    );
    let smallest = &reply(&output, 3)["result"];
    assert!(smallest.to_string().len() <= 256);
    assert_eq!(
        smallest["summary"],
        json!({"omittedResults":3,"omittedFiles":2})
    );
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
            call["params"]["_meta"]["progressToken"] = json!(42.5);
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

/// A client writes any bytes at all, so a session answers each line or
/// ignores it, and serves the next one: a line never ends the session.
#[test]
fn any_line_leaves_the_session_serving() {
    // A linear congruential generator, seeded so that a failure repeats.
    let mut state = 9441_u64;
    let mut random = |below: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(state >> 33).unwrap() % below
    };
    let methods = [
        "server/discover",
        "initialize",
        "ping",
        "tools/list",
        "tools/call",
        "resources/list",
        "resources/read",
        "resources/templates/list",
        "logging/setLevel",
        "subscriptions/listen",
        "notifications/initialized",
        "notifications/cancelled",
    ];
    let values = [
        "null",
        "true",
        "-1",
        "1e400",
        "18446744073709551616",
        "\"\"",
        "\"\\ud800\"",
        "[]",
        "{}",
        "[[[[]]]]",
    ];
    let mut input = Vec::new();
    for n in 2..2000_u32 {
        let method = methods[random(methods.len())];
        let params = json!({
            "name":"vlie_eval", "uri":"vlie://api", "level":"info", "notifications":{},
            "requestId":n - 1, "protocolVersion":LEGACY, "capabilities":{},
            "clientInfo":{"name":"fixture","version":"1"},
            "arguments":{"script":"1","args":{},"max_steps":5,"max_output_bytes":300}
        });
        let mut line = request(n, method, params, [LEGACY, MODERN][random(2)])
            .to_string()
            .into_bytes();
        for _ in 0..random(3) {
            let at = random(line.len());
            match random(3) {
                // Any byte but the line end, which would start another line.
                0 => line[at] = u8::try_from(random(245)).unwrap() + 11,
                1 => line.truncate(at + 1),
                _ => {
                    // Put another value in place of what follows a colon.
                    let colon = line[at..].iter().position(|byte| *byte == b':');
                    let start = colon.map_or(line.len(), |colon| at + colon + 1);
                    let end = line[start..]
                        .iter()
                        .position(|byte| b",}".contains(byte))
                        .map_or(line.len(), |end| start + end);
                    line.splice(start..end, values[random(values.len())].bytes());
                }
            }
        }
        input.extend(line);
        input.push(b'\n');
    }
    input.extend(frames(&[request(9999, "tools/list", json!({}), MODERN)]));
    let (_replies, result) = session(&Fixture::default(), |send, replies| {
        send.send(input).expect("server reads the request frames");
        while receive(&replies)["id"] != 9999 {}
        replies
    });
    result.expect("session exits at EOF");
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
fn oversized_text_and_errors_keep_the_longest_fitting_prefix() {
    let (output, result) = session(&Fixture::default(), |send, replies| {
        let input = [
            request(
                1,
                "tools/call",
                params(json!({"script":"large-text"})),
                MODERN,
            ),
            request(
                2,
                "tools/call",
                params(json!({"script":"large-error","max_output_bytes":256})),
                MODERN,
            ),
        ];
        send.send(frames(&input)).unwrap();
        [receive(&replies), receive(&replies)]
    });
    result.unwrap();
    for (id, budget, is_error) in [(1, 262_144, false), (2, 256, true)] {
        let result = &reply(&output, id)["result"];
        assert_eq!(result["isError"], is_error);
        assert_eq!(result["truncated"], true);
        assert_eq!(
            result["summary"],
            json!({"omittedResults":1,"omittedFiles":0,"partialResults":1})
        );
        let source = large_text(is_error);
        let prefix = result["content"][0]["text"].as_str().unwrap();
        assert!(!prefix.is_empty() && prefix.len() < source.len() && source.starts_with(prefix));
        if is_error {
            assert!(prefix.starts_with("invalid Starlark"));
        }
        assert!(result.to_string().len() <= budget);
        let next = source[prefix.len()..].chars().next().unwrap();
        let mut longer = result.clone();
        longer["content"][0]["text"] = json!(format!("{prefix}{next}"));
        assert!(longer.to_string().len() > budget);
    }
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

/// REQ-0767: truncation drops diagnostics and never the record of where the
/// text of a file without any came from. An answer without room for it is an
/// error.
#[test]
fn bounded_results_keep_the_text_sources_of_clean_files() {
    let call = |id, limit: u64| {
        request(
            id,
            "tools/call",
            params(json!({"script":"sources","max_output_bytes":limit})),
            MODERN,
        )
    };
    let input = [call(1, 512), call(2, 256)];
    let output = exchange(&Fixture::default(), frames(&input), 2);
    let limited = &reply(&output, 1)["result"];
    assert!(limited.to_string().len() <= 512, "{limited}");
    assert_eq!(limited["truncated"], true, "{limited}");
    let content = limited["content"].as_array().unwrap();
    assert_eq!(content[0]["text"], "1");
    assert_eq!(content.last().unwrap()["text"], SOURCES);
    let refused = &reply(&output, 2)["result"];
    assert!(refused.to_string().len() <= 256, "{refused}");
    assert_eq!(refused["isError"], true, "{refused}");
}

/// The `disk` argument is off unless given, and is a boolean.
#[test]
fn the_disk_argument_defaults_to_false_and_is_a_boolean() {
    let call = |id, arguments| request(id, "tools/call", params(arguments), MODERN);
    let input = [
        call(1, json!({"script":"disk"})),
        call(2, json!({"script":"disk","disk":true})),
        call(3, json!({"script":"disk","disk":"true"})),
    ];
    let output = exchange(&Fixture::default(), frames(&input), 3);
    let text = |id| reply(&output, id)["result"]["content"][0]["text"].clone();
    assert_eq!(text(1), "false");
    assert_eq!(text(2), "true");
    assert_eq!(reply(&output, 3)["result"]["isError"], true);
    assert_eq!(text(3), "disk must be a boolean");
}

/// REQ-0671, REQ-0790: invalid parameters reported by the evaluator (such as
/// an invalid overlay) are answered as protocol-level JSON-RPC `-32602` errors
/// rather than tool results, after delivering any log printed before failure.
#[test]
fn evaluator_invalid_params_becomes_json_rpc_error() {
    let mut call_params = params(json!({"script":"invalid-overlay"}));
    call_params["_meta"]["io.modelcontextprotocol/logLevel"] = json!("info");
    let call = request(1, "tools/call", call_params, MODERN);
    let output = exchange(&Fixture::default(), frames(&[call]), 2);
    assert_eq!(output[0]["method"], "notifications/message", "{output:?}");
    assert_eq!(
        output[0]["params"]["data"], "before invalid overlay\n",
        "{output:?}"
    );
    let response = reply(&output, 1);
    assert!(response.get("result").is_none(), "{response}");
    assert_eq!(response["error"]["code"], -32602, "{response}");
    assert_eq!(
        response["error"]["message"], "overlay path escapes workspace root",
        "{response}"
    );
}
