// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Model Context Protocol message and request isolation contract tests.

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

mod bounded_results;
mod call_lifecycle;
mod eval_context;
mod rate_limits;
mod resource_watch;
mod result_encoding;
mod scripts;
mod session_admission;
mod wire_metadata;

const MODERN: &str = "2026-07-28";
const LEGACY: &str = "2025-11-25";

#[derive(Default)]
struct Fixture {
    started: Option<SyncSender<()>>,
    stopped: Option<Sender<()>>,
    panic_gate: Option<std::sync::Barrier>,
    panic_api: std::sync::atomic::AtomicBool,
    panic_scripts: std::sync::atomic::AtomicBool,
    printed: parking_lot::Mutex<Vec<String>>,
    scripts: parking_lot::Mutex<Vec<PackagedScript>>,
}

impl EvalHost for Fixture {
    fn api_reference(&self) -> &str {
        assert!(
            !self
                .panic_api
                .swap(false, std::sync::atomic::Ordering::AcqRel),
            "fixture API provider panicked"
        );
        "fixture API\nsecond line"
    }

    fn scripts(&self, _: &Path) -> Vec<PackagedScript> {
        assert!(
            !self
                .panic_scripts
                .swap(false, std::sync::atomic::Ordering::AcqRel),
            "fixture script provider panicked"
        );
        self.scripts.lock().clone()
    }

    fn script_output(&self, text: &str) {
        self.printed.lock().push(text.to_owned());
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
            "private-print" => EvalOutcome::success(vec![EvalItem::Result("7".into())])
                .with_log("password=fixture-secret; email=fixture@example.invalid\n".into()),
            "large-result" => EvalOutcome::success(vec![EvalItem::Result(large_text(false))]),
            "summary-value" => EvalOutcome::success(vec![
                EvalItem::Result(json!("x".repeat(120)).to_string()),
                diagnostic("A.java", &"long ".repeat(100)),
            ]),
            "cancel" | "write-fails" | "write-fails-then-panic" => {
                self.started
                    .as_ref()
                    .expect("cancellation fixture provides a start signal")
                    .send(())
                    .expect("reader receives the start signal");
                if script != "cancel" {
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
                assert_ne!(
                    script, "write-fails-then-panic",
                    "host panics after write failure"
                );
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
                if let Some(gate) = &self.panic_gate {
                    gate.wait();
                }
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
            "tags": [], "relatedInformation": [], "rule": null, "codeActions": []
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
        let mut capabilities = json!({"tools":{},"resources":{"listChanged":true}});
        if version == LEGACY {
            capabilities["logging"] = json!({});
        }
        assert_eq!(hello["capabilities"], capabilities);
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
fn tool_declaration_expresses_the_script_choice_and_base_constraints() {
    let input = [
        request(1, "tools/list", json!({}), MODERN),
        request(2, "tools/call", params(json!({"script":"ok"})), MODERN),
        request(3, "tools/call", params(json!({"name":"count"})), MODERN),
        request(
            4,
            "tools/call",
            params(json!({"script":"ok","name":"count"})),
            MODERN,
        ),
        request(5, "tools/call", params(json!({})), MODERN),
        request(
            6,
            "tools/call",
            params(json!({"script":"ok","base":"HEAD","mode":"commit"})),
            MODERN,
        ),
        request(
            7,
            "tools/call",
            params(json!({"script":"ok","base":"HEAD","disk":true})),
            MODERN,
        ),
        request(
            8,
            "tools/call",
            params(json!({"script":"ok","base":"HEAD","mode":"read_only","disk":false})),
            MODERN,
        ),
    ];
    let output = exchange(&Fixture::default(), frames(&input), input.len());
    let schema = &reply(&output, 1)["result"]["tools"][0]["inputSchema"];
    assert_eq!(schema["type"], "object");
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(
        schema["oneOf"],
        json!([{"required":["script"]},{"required":["name"]}])
    );
    assert_eq!(schema["if"], json!({"required":["base"]}));
    assert_eq!(
        schema["then"],
        json!({"properties":{"mode":{"const":"read_only"},"disk":{"const":false}}})
    );
    for id in [2, 3, 8] {
        assert_eq!(
            reply(&output, id)["result"]["isError"],
            false,
            "request {id}"
        );
    }
    for id in [4, 5, 6, 7] {
        assert_eq!(
            reply(&output, id)["result"]["isError"],
            true,
            "request {id}"
        );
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
            assert_eq!(
                frame,
                &json!({"jsonrpc":"2.0","method":"notifications/progress","params":{
                    "progressToken":"only-this-call","progress":index+1,"total":2
                }})
            );
        }
    }
}

#[test]
fn resource_provider_failures_are_correlated_internal_errors() {
    for (method, arguments, panic_api) in [
        ("resources/list", json!({}), false),
        (
            "resources/read",
            json!({"uri":"vlie://scripts/count"}),
            false,
        ),
        ("resources/read", json!({"uri":"vlie://api"}), true),
        (
            "subscriptions/listen",
            json!({"notifications":{"resourcesListChanged":true}}),
            false,
        ),
    ] {
        let host = Fixture {
            panic_api: std::sync::atomic::AtomicBool::new(panic_api),
            panic_scripts: std::sync::atomic::AtomicBool::new(!panic_api),
            ..Fixture::default()
        };
        let input = [
            request(1, method, arguments, MODERN),
            request(2, "server/discover", json!({}), MODERN),
            request(1, "resources/list", json!({}), MODERN),
            request(3, "resources/read", json!({"uri":"vlie://api"}), MODERN),
        ];
        let output = exchange(&host, frames(&input), input.len());
        assert_eq!(output[0]["id"], 1, "{method}: {:?}", output);
        assert_eq!(output[0]["error"]["code"], -32603, "{method}: {:?}", output);
        assert!(
            output[0]["error"]["message"]
                .as_str()
                .is_some_and(|text| !text.is_empty())
        );
        assert!(output[0].get("result").is_none());
        assert_eq!(reply(&output, 2)["result"]["resultType"], "complete");
        assert_eq!(output[2]["id"], 1);
        assert_eq!(output[2]["result"]["resources"][0]["uri"], "vlie://api");
        assert_eq!(
            reply(&output, 3)["result"]["contents"][0]["mimeType"],
            "text/plain"
        );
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
