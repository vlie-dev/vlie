// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A whole session through every layer, over an in-memory pipe.

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::Instant;
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};
use vlie_item_tree::persist::{StoreEntry, present_masks};
use vlie_test_support::lacks;

mod changes;
mod command_turns;
mod diagnostics;
mod file_ops;
mod middleware;
mod refactor_options;

/// How long any one wait for the server lasts before the test fails, naming
/// what it waited for: long enough for a machine under heavy load, short
/// enough that a server that will never answer fails the test well inside
/// nextest's limit.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(60);

/// The client end of the pipe. A reader task parses the server's frames and
/// a writer task writes the client's, so a wait that times out or is
/// cancelled never leaves half a frame read or written.
pub(crate) struct TestClient {
    /// The frames the writer task writes, in order.
    pub(crate) outgoing: UnboundedSender<Vec<u8>>,
    /// The messages the reader task parsed, in arrival order; the channel
    /// closes when the server closes the connection.
    pub(crate) incoming: UnboundedReceiver<Value>,
    /// Every message a wait passed over, in arrival order.
    pub(crate) skipped: Vec<Value>,
    /// Whether the server indexes a workspace this session, which the
    /// client waits for after `initialized`.
    pub(crate) indexes: bool,
    /// The result the client answers each server request of a method with;
    /// any other gets `null`.
    pub(crate) answers: Vec<(String, Value)>,
    /// The methods whose server requests the client leaves unanswered, for
    /// the test to answer with [`TestClient::answer`].
    pub(crate) withheld: Vec<String>,
}

/// The time one wait started now ends at.
pub(crate) fn deadline() -> Instant {
    Instant::now() + PATIENCE
}

/// How many times the client sends a request an internal change keeps
/// interrupting, as an editor sends it again.
const RETRIES: usize = 5;

/// Whether `response` is the `ContentModified` or `ServerCancelled` a server
/// change, such as the usage counts landing after indexing, answers a
/// request it interrupted with (SPC-0260): a client sends that request
/// again.
fn interrupted(response: &Value) -> bool {
    let error = &response["error"];
    (error["code"] == -32801 && error["message"] == "the project changed while the request ran")
        || error["code"] == -32802
}

impl TestClient {
    pub(crate) fn send(&self, message: &Value) {
        let body = message.to_string();
        let frame = format!("Content-Length: {}\r\n\r\n{body}", body.len());
        // The writer task ends only once the server closed the pipe, and a
        // test that goes on then fails at its next wait.
        let _ = self.outgoing.send(frame.into_bytes());
    }

    /// Answer the server request `request` with an error.
    pub(crate) fn fail(&self, request: &Value) {
        let error = json!({"code": -32603, "message": "the test client failed the request"});
        self.send(&json!({"jsonrpc": "2.0", "id": request["id"], "error": error}));
    }

    /// Answer the server request `request` with `result`.
    pub(crate) fn answer(&self, request: &Value, result: &Value) {
        self.send(&json!({"jsonrpc": "2.0", "id": request["id"], "result": result}));
    }

    pub(crate) async fn request(&mut self, id: i64, method: &str, mut params: Value) -> Value {
        // The server indexes on a background job and answers meanwhile, so
        // a client with a workspace asks for the trace that says indexing
        // ended, as an editor watches its progress, unless the test sets a
        // trace level itself.
        if method == "initialize" && !params["rootUri"].is_null() && params.get("trace").is_none() {
            params["trace"] = json!("messages");
            self.indexes = true;
        }
        let deadline = deadline();
        let awaited = format!("the response to {method} {id}");
        for attempt in 1.. {
            self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
            let response = self.response_by(id, deadline, &awaited).await;
            if !interrupted(&response) || attempt == RETRIES {
                return response;
            }
        }
        unreachable!("the attempts end at the last")
    }

    /// The response to a request that takes its results through `$/progress`
    /// (REQ-9827), and the value of each partial result received before it.
    /// A client stops listening to a token once it has the answer, so a
    /// later one is lost. Each attempt has its own token, because the results
    /// of an attempt a server change interrupted go with it.
    pub(crate) async fn streamed(
        &mut self,
        id: i64,
        method: &str,
        mut params: Value,
    ) -> (Value, Vec<Value>) {
        let deadline = deadline();
        let awaited = format!("the response to {method} {id}");
        for attempt in 1.. {
            let token = json!(format!("partial-{id}-{attempt}"));
            params["partialResultToken"] = token.clone();
            self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
            let response = self.response_by(id, deadline, &awaited).await;
            if !interrupted(&response) || attempt == RETRIES {
                let partial = self
                    .skipped
                    .extract_if(.., |m| {
                        m["method"] == "$/progress" && m["params"]["token"] == token
                    })
                    .map(|mut progress| progress["params"]["value"].take())
                    .collect();
                return (response, partial);
            }
        }
        unreachable!("the attempts end at the last")
    }

    /// The response to request `id`, which the test sent itself, skipping
    /// every other message.
    async fn response(&mut self, id: i64) -> Value {
        self.response_by(id, deadline(), &format!("the response to {id}"))
            .await
    }

    /// The response to request `id`, failing at `deadline` with `awaited`
    /// named.
    async fn response_by(&mut self, id: i64, deadline: Instant, awaited: &str) -> Value {
        let is = |m: &Value| m.get("id") == Some(&json!(id)) && m.get("method").is_none();
        if let Some(index) = self.skipped.iter().position(is) {
            return self.skipped.remove(index);
        }
        loop {
            let message = self.receive_by(deadline, awaited).await;
            if is(&message) {
                return message;
            }
            self.skipped.push(message);
        }
    }

    /// The next request the server sends with `method`, the earliest a
    /// wait skipped first, skipping every other message. `receive` has
    /// answered it unless the method is withheld.
    pub(crate) async fn server_request(&mut self, method: &str) -> Value {
        let is = |m: &Value| m.get("method") == Some(&json!(method)) && m.get("id").is_some();
        if let Some(index) = self.skipped.iter().position(is) {
            return self.skipped.remove(index);
        }
        let deadline = deadline();
        loop {
            let message = self.receive_by(deadline, method).await;
            if is(&message) {
                return message;
            }
            self.skipped.push(message);
        }
    }

    /// The next notification with `method`, the earliest a wait skipped
    /// first, skipping every other message.
    pub(crate) async fn notification(&mut self, method: &str) -> Value {
        self.notification_by(method, deadline()).await
    }

    /// The next notification with `method` as [`TestClient::notification`]
    /// finds it, failing at `deadline`, which a test waiting for several
    /// shares among them.
    pub(crate) async fn notification_by(&mut self, method: &str, deadline: Instant) -> Value {
        let is = |m: &Value| m.get("method") == Some(&json!(method)) && m.get("id").is_none();
        if let Some(index) = self.skipped.iter().position(is) {
            return self.skipped.remove(index);
        }
        loop {
            let message = self.receive_by(deadline, method).await;
            if is(&message) {
                return message;
            }
            self.skipped.push(message);
        }
    }

    pub(crate) async fn notify(&mut self, method: &str, params: Value) {
        self.send(&json!({"jsonrpc": "2.0", "method": method, "params": params}));
        if method == "initialized" && self.indexes {
            self.indexed().await;
        }
    }

    /// Wait until the server has indexed the workspace.
    pub(crate) async fn indexed(&mut self) {
        let deadline = deadline();
        loop {
            let message = self
                .receive_by(deadline, "the trace that indexing ended")
                .await;
            let ends = message.get("method") == Some(&json!("$/logTrace"))
                && message["params"]["message"]
                    .as_str()
                    .is_some_and(|m| m.starts_with("indexed"));
            self.skipped.push(message);
            if ends {
                return;
            }
        }
    }

    /// The next message, failing at `deadline` with `awaited` named.
    pub(crate) async fn receive_by(&mut self, deadline: Instant, awaited: &str) -> Value {
        match tokio::time::timeout_at(deadline, self.receive()).await {
            Ok(message) => message,
            // The last messages the server sent, its `$/logTrace` lines
            // among them, show where it stopped answering.
            Err(_) => {
                let last: Vec<String> = self
                    .skipped
                    .iter()
                    .rev()
                    .take(30)
                    .rev()
                    .map(|m| {
                        let text = m.to_string();
                        text.chars().take(300).collect()
                    })
                    .collect();
                panic!(
                    "no {awaited} within {PATIENCE:?}; the last {} message(s) the server sent:\n{}",
                    last.len(),
                    last.join("\n")
                )
            }
        }
    }

    /// The next message, with no deadline of its own. It is cancel-safe:
    /// a wait cancelled here loses no message.
    pub(crate) async fn receive(&mut self) -> Value {
        let message = self
            .incoming
            .recv()
            .await
            .unwrap_or_else(|| panic!("the server closed the connection"));
        // A real client answers the server's requests, such as a progress
        // token or a registration, and a server waiting on one would stall.
        let method = message.get("method").and_then(Value::as_str);
        if let Some(method) = method
            && message.get("id").is_some()
            && !self.withheld.iter().any(|m| m == method)
        {
            let result = self
                .answers
                .iter()
                .find(|(answered, _)| answered == method)
                .map_or(Value::Null, |(_, result)| result.clone());
            self.answer(&message, &result);
        }
        message
    }
}

/// Parse the server's frames from `reader` into `incoming` until the
/// server closes the pipe.
async fn read_frames(
    mut reader: BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>,
    incoming: UnboundedSender<Value>,
) {
    loop {
        let mut length = None;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).await.unwrap() == 0 {
                return;
            }
            if line == "\r\n" {
                break;
            }
            if let Some(value) = line.strip_prefix("Content-Length: ") {
                length = Some(value.trim().parse::<usize>().unwrap());
            }
        }
        let mut body = vec![0; length.expect("a frame with a Content-Length")];
        if reader.read_exact(&mut body).await.is_err() {
            return;
        }
        let message: Value = serde_json::from_slice(&body).unwrap();
        if incoming.send(message).is_err() {
            return;
        }
    }
}

/// Write each frame from `outgoing` to `writer` until the client is gone
/// or the server closes the pipe.
async fn write_frames(
    mut writer: tokio::io::WriteHalf<tokio::io::DuplexStream>,
    mut outgoing: UnboundedReceiver<Vec<u8>>,
) {
    while let Some(frame) = outgoing.recv().await {
        if writer.write_all(&frame).await.is_err() || writer.flush().await.is_err() {
            return;
        }
    }
}

pub(crate) fn start() -> (TestClient, tokio::task::JoinHandle<i32>) {
    start_with_trust_dir(None)
}

pub(crate) fn start_with_trust_dir(
    trust_dir: Option<std::path::PathBuf>,
) -> (TestClient, tokio::task::JoinHandle<i32>) {
    start_configured(trust_dir, |_| {})
}

/// [`start_with_trust_dir`] on a server `configure` changes first.
pub(crate) fn start_configured(
    trust_dir: Option<std::path::PathBuf>,
    configure: impl FnOnce(&mut vlie_lsp::server::ServerState) + Send + 'static,
) -> (TestClient, tokio::task::JoinHandle<i32>) {
    let cache = crate::workspace_cache_dir();
    let (client, server) = tokio::io::duplex(1 << 20);
    let (server_read, server_write) = tokio::io::split(server);
    // The server's main loop parses as edits arrive, so it runs on a thread
    // with the analysis stack, as `vlie lsp` runs it (REQ-9954).
    let server_thread = std::thread::Builder::new()
        .stack_size(vlie_runtime::depth::stack_size())
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(vlie_lsp::serve_with(
                    futures::io::BufReader::new(server_read.compat()),
                    server_write.compat_write(),
                    |state| {
                        crate::attach_daemon_session(state);
                        state.set_workspace_cache_dir(cache);
                        state.set_trust_config_dir(trust_dir);
                        configure(state);
                    },
                ))
                .unwrap()
        })
        .unwrap();
    // A detached thread joins the server and sends its exit code, so a test
    // that fails before the server exits drops this task when its runtime
    // shuts down. A blocking task would hold that shutdown until the server
    // ended, which a server still waiting for input never does.
    let (exited, exit_code) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        if let Ok(code) = server_thread.join() {
            let _ = exited.send(code);
        }
    });
    let handle = tokio::spawn(async move {
        exit_code
            .await
            .expect("the server thread panicked before it exited")
    });
    let (client_read, client_write) = tokio::io::split(client);
    let (outgoing, to_write) = unbounded_channel();
    let (parsed, incoming) = unbounded_channel();
    tokio::spawn(read_frames(BufReader::new(client_read), parsed));
    tokio::spawn(write_frames(client_write, to_write));
    (
        TestClient {
            outgoing,
            incoming,
            skipped: Vec::new(),
            indexes: false,
            answers: Vec::new(),
            withheld: Vec::new(),
        },
        handle,
    )
}

/// REQ-1296: a request before `initialize` is refused with
/// `-32002 ServerNotInitialized`.
#[tokio::test]
async fn a_request_before_initialize_is_refused() {
    let (mut client, server) = start();
    let response = client.request(1, "shutdown", Value::Null).await;
    assert_eq!(response["error"]["code"], -32002);
    client.notify("exit", Value::Null).await;
    assert_eq!(server.await.unwrap(), 1, "exit without shutdown exits 1");
}

/// A whole session: negotiation picks UTF-8 when offered (REQ-9911), a
/// document opens and takes an incremental edit, and `shutdown` then `exit`
/// exits 0.
#[tokio::test]
async fn a_session_negotiates_syncs_and_shuts_down() {
    let workspace = tempfile::tempdir().unwrap();
    let file = workspace.path().join("A.java");
    std::fs::write(&file, "class A {}\n").unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path());
    let document = vlie_lsp::uri::from_path(&file);

    let (mut client, server) = start();
    let initialized = client
        .request(
            1,
            "initialize",
            json!({
                "processId": null,
                "rootUri": root.0,
                "capabilities": {"general": {"positionEncodings": ["utf-16", "utf-8"]}}
            }),
        )
        .await;
    assert_eq!(
        initialized["result"]["capabilities"]["positionEncoding"],
        "utf-8"
    );
    assert_eq!(
        initialized["result"]["capabilities"]["textDocumentSync"]["change"],
        2
    );
    assert_eq!(
        initialized["result"]["capabilities"]["documentOnTypeFormattingProvider"],
        json!({"firstTriggerCharacter": "\n", "moreTriggerCharacter": ["}"]})
    );
    // REQ-9963: the version `vlie version` prints.
    assert_eq!(
        initialized["result"]["serverInfo"],
        json!({"name": "vlie", "version": env!("CARGO_PKG_VERSION")})
    );
    let again = client
        .request(
            2,
            "initialize",
            json!({"processId": null, "rootUri": null, "capabilities": {}}),
        )
        .await;
    assert_eq!(
        again["error"]["code"], -32600,
        "a second initialize is refused"
    );

    client.notify("initialized", json!({})).await;
    client
        .notify(
            "textDocument/didOpen",
            json!({"textDocument": {
                "uri": document.0, "languageId": "java", "version": 1,
                "text": "class A { void f() {} }\n"
            }}),
        )
        .await;
    client
        .notify(
            "textDocument/didChange",
            json!({
                "textDocument": {"uri": document.0, "version": 2},
                "contentChanges": [{
                    "range": {"start": {"line": 0, "character": 20}, "end": {"line": 0, "character": 20}},
                    "text": "int x = 1;"
                }]
            }),
        )
        .await;
    let unknown = client.request(3, "vlie/noSuchRequest", Value::Null).await;
    assert_eq!(unknown["error"]["code"], -32601);

    let shutdown = client.request(4, "shutdown", Value::Null).await;
    assert_eq!(shutdown["result"], Value::Null);
    assert!(shutdown.get("error").is_none());
    let after = client.request(5, "textDocument/hover", json!({})).await;
    assert_eq!(
        after["error"]["code"], -32600,
        "requests after shutdown are refused"
    );
    client.notify("exit", Value::Null).await;
    assert_eq!(server.await.unwrap(), 0);
}

/// A class with no closing brace, which the parser reports whatever the
/// classpath holds.
const BROKEN: &str = "class A {\n";

/// Start a session on a workspace holding one broken Java file, with the
/// client declaring `capabilities`, and open that file.
async fn open_broken(capabilities: Value) -> (TestClient, tempfile::TempDir, String) {
    let workspace = tempfile::tempdir().unwrap();
    let file = workspace.path().join("A.java");
    std::fs::write(&file, BROKEN).unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path());
    let document = vlie_lsp::uri::from_path(&file).0;
    let (mut client, _server) = start();
    client
        .request(
            1,
            "initialize",
            json!({"processId": null, "rootUri": root.0, "capabilities": capabilities}),
        )
        .await;
    client.notify("initialized", json!({})).await;
    client
        .notify(
            "textDocument/didOpen",
            json!({"textDocument": {
                "uri": document, "languageId": "java", "version": 1, "text": BROKEN
            }}),
        )
        .await;
    (client, workspace, document)
}

/// A push client gets the opened document's diagnostics published
/// (REQ-8797), with the document's version (REQ-1302).
#[tokio::test]
async fn a_push_client_gets_the_opened_documents_diagnostics() {
    for supports_version in [false, true] {
        let capabilities = json!({"textDocument": {"publishDiagnostics": {
            "versionSupport": supports_version
        }}});
        let (mut client, _workspace, document) = open_broken(capabilities).await;
        let published = client.notification("textDocument/publishDiagnostics").await;
        assert_eq!(published["params"]["uri"], json!(document));
        if supports_version {
            assert_eq!(published["params"]["version"], 1);
        } else {
            assert!(published["params"].get("version").is_none());
        }
        let diagnostics = published["params"]["diagnostics"].as_array().unwrap();
        assert!(!diagnostics.is_empty(), "the syntax error is reported");
        assert_eq!(diagnostics[0]["source"], "vlie");
    }
}

/// REQ-7514: a catch-all file has a configuration warning but no unresolved diagnostic.
#[tokio::test]
async fn incomplete_classpath_is_shown_without_a_descriptor() {
    let workspace = tempfile::tempdir().unwrap();
    let file = workspace.path().join("A.java");
    let source = "class A { Dependency a; }";
    std::fs::write(&file, source).unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path());
    let (mut client, _server) = start();
    client
        .request(
            1,
            "initialize",
            json!({"processId": null, "rootUri": root.0, "capabilities": {}}),
        )
        .await;
    client.notify("initialized", json!({})).await;
    let deadline = deadline();
    loop {
        let notice = client.notification_by("window/showMessage", deadline).await;
        if notice["params"]["message"]
            .as_str()
            .is_some_and(|text| text.contains("J33061"))
        {
            assert!(
                notice["params"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("affected file count 1")
            );
            break;
        }
    }
    client.notify("textDocument/didOpen", json!({"textDocument": {
        "uri": vlie_lsp::uri::from_path(&file).0, "languageId": "java", "version": 1, "text": source
    }})).await;
    let published = client
        .notification_by("textDocument/publishDiagnostics", deadline)
        .await;
    assert_eq!(published["params"]["diagnostics"], json!([]));
}

/// REQ-7514: a pull client receives the configuration notice once while active.
#[tokio::test]
async fn incomplete_classpath_notice_is_reannounced_only_after_clear_in_pull_mode() {
    async fn notices(client: &mut TestClient) -> usize {
        let finished = |message: &Value| {
            message["method"] == "$/logTrace"
                && message["params"]["message"] == "configuration diagnostics finished"
        };
        let until = deadline();
        loop {
            if let Some(index) = client.skipped.iter().position(finished) {
                return client
                    .skipped
                    .drain(..=index)
                    .filter(|message| {
                        message["method"] == "window/showMessage"
                            && message["params"]["message"]
                                .as_str()
                                .is_some_and(|text| text.contains("J33061"))
                    })
                    .count();
            }
            let message = client
                .receive_by(until, "configuration diagnostics job")
                .await;
            client.skipped.push(message);
        }
    }
    let workspace = tempfile::tempdir().unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path());
    std::fs::write(workspace.path().join("A.java"), "class A {}").unwrap();
    let (mut client, _server) = start();
    client.request(1, "initialize", json!({"processId": null, "rootUri": root.0, "capabilities": {"textDocument": {"diagnostic": {}}}})).await;
    client.notify("initialized", json!({})).await;
    assert_eq!(notices(&mut client).await, 1);
    let config = workspace.path().join(".vlie.toml");
    let uri = vlie_lsp::uri::from_path(&config).0;
    for (text, kind, expected) in [
        ("[lint.rules]\n\"J50001\" = \"off\"\n", 1, 0),
        ("[lint.rules]\n\"J33061\" = \"off\"\n", 2, 0),
        ("[lint.rules]\n\"J50001\" = \"off\"\n", 2, 1),
    ] {
        std::fs::write(&config, text).unwrap();
        client
            .notify(
                "workspace/didChangeWatchedFiles",
                json!({"changes": [{"uri": uri, "type": kind}]}),
            )
            .await;
        assert_eq!(notices(&mut client).await, expected);
    }
}

/// REQ-7514: a catch-all file in an unsynced build reports on its descriptor.
#[tokio::test]
async fn incomplete_classpath_is_published_on_an_unsynced_build_descriptor() {
    let workspace = tempfile::tempdir().unwrap();
    let descriptor = workspace.path().join("pom.xml");
    std::fs::write(&descriptor, "<project/>").unwrap();
    let file = workspace.path().join("A.java");
    let source = "class A { Dependency a; }";
    std::fs::write(&file, source).unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path());
    let (mut client, _server) = start();
    client
        .request(
            1,
            "initialize",
            json!({"processId": null, "rootUri": root.0, "capabilities": {}}),
        )
        .await;
    client.notify("initialized", json!({})).await;
    client.notify("textDocument/didOpen", json!({"textDocument": {
        "uri": vlie_lsp::uri::from_path(&file).0, "languageId": "java", "version": 1, "text": source
    }})).await;
    let deadline = deadline();
    loop {
        let published = client
            .notification_by("textDocument/publishDiagnostics", deadline)
            .await;
        if published["params"]["uri"]
            .as_str()
            .is_some_and(|uri| uri.ends_with("/pom.xml"))
        {
            let diagnostics = published["params"]["diagnostics"].as_array().unwrap();
            assert_eq!(diagnostics.len(), 1, "{published}");
            assert_eq!(diagnostics[0]["code"], "J33061");
            break;
        }
    }
}

/// REQ-7514: both delivery modes report the missing stdlib at the root descriptor,
/// independently of a clean source document's diagnostic report.
#[tokio::test]
async fn missing_platform_is_reported_on_the_build_descriptor() {
    for pull in [false, true] {
        let workspace = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(workspace.path().join(".vlie")).unwrap();
        let descriptor = workspace.path().join(".vlie/project.json");
        let model = json!({"version": 3,
            "model_features": vlie_sync_dispatch::MODEL_FEATURES,
            "build_files": {},
            "modules": [{
            "id": ":app", "path": ".",
            "source_roots": [{"path": ".", "kind": "source", "language": "kotlin"}],
            "compilations": [{"name": "commonMain", "target_platform": "common",
                "source_roots": ["."], "scopes": ["compile"], "classpath": []}]
        }]});
        std::fs::write(&descriptor, model.to_string()).unwrap();
        let file = workspace.path().join("A.kt");
        let text = "class A";
        std::fs::write(&file, text).unwrap();
        let root = vlie_lsp::uri::from_path(workspace.path()).0;
        let descriptor_uri = vlie_lsp::uri::from_path(&descriptor).0;
        let source_uri = vlie_lsp::uri::from_path(&file).0;
        let capabilities = if pull {
            json!({"textDocument": {"diagnostic": {}}})
        } else {
            json!({"textDocument": {"publishDiagnostics": {"versionSupport": true}}})
        };
        let (mut client, _server) = start();
        client
            .request(
                1,
                "initialize",
                json!({"processId": null, "rootUri": root, "capabilities": capabilities}),
            )
            .await;
        client.notify("initialized", json!({})).await;
        let diagnostics = if pull {
            let response = client
                .request(
                    2,
                    "textDocument/diagnostic",
                    json!({"textDocument": {"uri": descriptor_uri}}),
                )
                .await;
            response["result"]["items"].clone()
        } else {
            client
                .notify(
                    "textDocument/didOpen",
                    json!({"textDocument": {"uri": source_uri, "languageId": "kotlin",
                        "version": 1, "text": text}}),
                )
                .await;
            let until = deadline();
            let mut descriptor_items = None;
            let mut source_seen = false;
            while descriptor_items.is_none() || !source_seen {
                let report = client
                    .notification_by("textDocument/publishDiagnostics", until)
                    .await;
                let params = &report["params"];
                if params["uri"] == descriptor_uri {
                    assert!(params["version"].is_null(), "{report}");
                    assert!(
                        descriptor_items
                            .replace(params["diagnostics"].clone())
                            .is_none(),
                        "{report}"
                    );
                } else {
                    assert_eq!(params["uri"], source_uri, "{report}");
                    assert_eq!(params["version"], 1, "{report}");
                    assert_eq!(params["diagnostics"], json!([]), "{report}");
                    source_seen = true;
                }
            }
            descriptor_items.unwrap()
        };
        let diagnostics = diagnostics.as_array().unwrap();
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert_eq!(diagnostics[0]["code"], "J33062");
        assert_eq!(diagnostics[0]["severity"], 2);
        assert!(
            diagnostics[0]["message"]
                .as_str()
                .unwrap()
                .contains("Kotlin stdlib")
        );
        assert_eq!(
            diagnostics[0]["range"],
            json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}})
        );
    }
}

/// REQ-9997: a module whose model passes `-encoding` with a name the Java
/// platform doesn't know gets `J33001` published on its build descriptor,
/// which no client opened, with an empty range at the start.
#[tokio::test]
async fn a_compilation_diagnostic_is_published_on_the_build_descriptor() {
    let workspace = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(workspace.path().join(".vlie")).unwrap();
    let model = json!({"version": 2,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "modules": [{
        "id": ":app", "path": ".",
        "source_roots": [{"path": ".", "kind": "source", "language": "java"}],
        "dependencies": [],
        "compiler": {"java_compiler_args": ["-encoding", "UNSUPPORTED"]}
    }]});
    let descriptor = workspace.path().join(".vlie/project.json");
    std::fs::write(&descriptor, model.to_string()).unwrap();
    let file = workspace.path().join("A.java");
    std::fs::write(&file, "class A {}\n").unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path());
    let (mut client, _server) = start();
    client
        .request(
            1,
            "initialize",
            json!({"processId": null, "rootUri": root.0, "capabilities": {}}),
        )
        .await;
    client.notify("initialized", json!({})).await;
    client
        .notify(
            "textDocument/didOpen",
            json!({"textDocument": {
                "uri": vlie_lsp::uri::from_path(&file).0, "languageId": "java",
                "version": 1, "text": "class A {}\n"
            }}),
        )
        .await;
    // The server names the descriptor under the workspace root as it
    // resolved it, which may be the canonical form of the temporary path.
    let deadline = deadline();
    let published = loop {
        let pushed = client
            .notification_by("textDocument/publishDiagnostics", deadline)
            .await;
        let uri = pushed["params"]["uri"].as_str().unwrap_or_default();
        if uri.ends_with("/.vlie/project.json") {
            break pushed;
        }
    };
    let canonical = descriptor.canonicalize().unwrap();
    let published_at = vlie_lsp::uri::to_path(&gen_lsp_types::Uri(
        published["params"]["uri"].as_str().unwrap().to_owned(),
    ))
    .unwrap();
    assert_eq!(published_at.canonicalize().unwrap(), canonical);
    let diagnostics = published["params"]["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1, "{published}");
    assert_eq!(diagnostics[0]["code"], "J33001");
    assert_eq!(
        diagnostics[0]["range"],
        json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}})
    );
}

/// REQ-9855, REQ-9858: a pull client gets a full report with a `resultId`,
/// then `unchanged` for the same id, and never a publish.
#[tokio::test]
async fn a_pull_client_pulls_and_gets_unchanged_for_its_result() {
    let (mut client, _workspace, document) =
        open_broken(json!({"textDocument": {"diagnostic": {}}})).await;
    let full = client
        .request(
            2,
            "textDocument/diagnostic",
            json!({"textDocument": {"uri": document}}),
        )
        .await;
    assert_eq!(full["result"]["kind"], "full", "{full}");
    assert!(!full["result"]["items"].as_array().unwrap().is_empty());
    let result_id = full["result"]["resultId"].as_str().unwrap().to_owned();

    let again = client
        .request(
            3,
            "textDocument/diagnostic",
            json!({"textDocument": {"uri": document}, "previousResultId": result_id}),
        )
        .await;
    assert_eq!(again["result"]["kind"], "unchanged", "{again}");

    // The debounce has passed by now, and a pull client got no publish.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let shutdown = client.request(4, "shutdown", Value::Null).await;
    assert!(shutdown.get("error").is_none());
    assert!(
        !client
            .skipped
            .iter()
            .any(|m| m["method"] == "textDocument/publishDiagnostics"),
        "a pull client never gets a publish"
    );
}

/// Initialize on a one-file workspace with `params` merged into the
/// `initialize` parameters, and send `initialized`.
async fn initialized_with(params: Value) -> (TestClient, tempfile::TempDir) {
    let workspace = tempfile::tempdir().unwrap();
    std::fs::write(workspace.path().join("A.java"), "class A {}\n").unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path());
    let mut initialize = json!({"processId": null, "rootUri": root.0, "capabilities": {}});
    if let (Value::Object(base), Value::Object(extra)) = (&mut initialize, params) {
        base.extend(extra);
    }
    let (mut client, _server) = start();
    client.request(1, "initialize", initialize).await;
    client.notify("initialized", json!({})).await;
    (client, workspace)
}

/// Start a session on a workspace holding `files`, wait for indexing, and
/// open the first file, in the language its extension names. Returns the
/// client, the workspace and each file's URI, in order.
pub(crate) async fn session_on(
    files: &[(&str, &str)],
    capabilities: Value,
) -> (TestClient, tempfile::TempDir, Vec<String>) {
    session_in(tempfile::tempdir().unwrap(), files, capabilities).await
}

/// [`session_on`] in `workspace`, which may hold files already, such as a
/// project model.
pub(crate) async fn session_in(
    workspace: tempfile::TempDir,
    files: &[(&str, &str)],
    capabilities: Value,
) -> (TestClient, tempfile::TempDir, Vec<String>) {
    let mut uris = Vec::new();
    for (path, text) in files {
        let path = workspace.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        uris.push(vlie_lsp::uri::from_path(&path).0);
    }
    let root = vlie_lsp::uri::from_path(workspace.path());
    let (mut client, _server) = start();
    client
        .request(
            1,
            "initialize",
            json!({"processId": null, "rootUri": root.0, "capabilities": capabilities}),
        )
        .await;
    client.notify("initialized", json!({})).await;
    let (path, text) = files[0];
    let language = if path.ends_with(".kt") {
        "kotlin"
    } else {
        "java"
    };
    client
        .notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uris[0], "languageId": language, "version": 1, "text": text}}),
        )
        .await;
    (client, workspace, uris)
}

/// The position of the first `needle` in the ASCII `text`.
pub(crate) fn position(text: &str, needle: &str) -> Value {
    let offset = text
        .find(needle)
        .unwrap_or_else(|| panic!("no {needle:?} in {text:?}"));
    let line = text[..offset].matches('\n').count();
    let character = offset - text[..offset].rfind('\n').map_or(0, |n| n + 1);
    json!({"line": line, "character": character})
}

/// REQ-9930: the structure requests answer a Kotlin document as they do a
/// Java one.
#[tokio::test]
async fn kotlin_structure_requests_answer_an_open_document() {
    let text = "class A {\n  fun f() {\n    val x = 1\n  }\n}\n";
    let capabilities =
        json!({"textDocument": {"documentSymbol": {"hierarchicalDocumentSymbolSupport": true}}});
    let (mut client, _workspace, uris) = session_on(&[("A.kt", text)], capabilities).await;
    let document = json!({"uri": uris[0]});
    let symbols = client
        .request(
            2,
            "textDocument/documentSymbol",
            json!({"textDocument": document}),
        )
        .await;
    assert_eq!(symbols["result"][0]["name"], "A", "{symbols}");
    assert_eq!(
        symbols["result"][0]["children"][0]["name"], "f",
        "{symbols}"
    );
    let folds = client
        .request(
            3,
            "textDocument/foldingRange",
            json!({"textDocument": document}),
        )
        .await;
    let lines: Vec<(u64, u64)> = folds["result"]
        .as_array()
        .unwrap_or_else(|| panic!("{folds}"))
        .iter()
        .map(|f| {
            (
                f["startLine"].as_u64().unwrap(),
                f["endLine"].as_u64().unwrap(),
            )
        })
        .collect();
    assert!(
        lines.contains(&(1, 2)),
        "the function body folds: {lines:?}"
    );
    assert!(lines.contains(&(0, 3)), "the class body folds: {lines:?}");
}

#[tokio::test]
async fn folding_ranges_honor_the_clients_limit() {
    for (name, text) in [
        (
            "A.java",
            "/* comment\n continues */\nimport java.util.List;\nimport java.util.Map;\nclass A {\n void f() {\n  int x = 1;\n }\n}\n",
        ),
        (
            "A.kt",
            "/* comment\n continues */\nimport kotlin.collections.List\nimport kotlin.collections.Map\nclass A {\n fun f() {\n  val x = 1\n }\n}\n",
        ),
    ] {
        for limit in [0, 1, 2, 4] {
            let case = format!("{name}, limit {limit}");
            let refresh = limit == 4;
            let caps = json!({
                "textDocument": {"foldingRange": {
                    "rangeLimit": limit, "lineFoldingOnly": true,
                    "foldingRangeKind": {"valueSet": ["region"]}
                }},
                "workspace": {
                    "foldingRange": {"refreshSupport": refresh},
                    "inlineValue": {"refreshSupport": true}
                }
            });
            let (mut client, _workspace, uris) = session_on(&[(name, text)], caps).await;
            client.server_request(MARKER).await;
            if refresh {
                let request = client
                    .server_request("workspace/foldingRange/refresh")
                    .await;
                assert!(request["params"].is_null(), "{request}");
            }
            let response = client
                .request(
                    2,
                    "textDocument/foldingRange",
                    json!({"textDocument": {"uri": uris[0]}}),
                )
                .await;
            let folds = response["result"].as_array().unwrap();
            assert_eq!(folds.len(), limit, "{response}");
            assert!(
                folds
                    .iter()
                    .all(|fold| fold.get("startCharacter").is_none()),
                "{case}: {response}"
            );
            let kinds: Vec<_> = folds.iter().map(|fold| fold["kind"].as_str()).collect();
            assert_eq!(
                kinds,
                [Some("comment"), Some("imports"), None, None][..limit],
                "{case}: {response}"
            );
            if !refresh {
                assert!(
                    client
                        .skipped
                        .iter()
                        .all(|message| message["method"] != "workspace/foldingRange/refresh"),
                    "{case}"
                );
            }
            finish_session(&mut client, 3).await;
        }
    }
}

/// REQ-9930: definition crosses Kotlin files, to the declared name.
#[tokio::test]
async fn kotlin_definition_crosses_files() {
    let a_text = "class A { val field: B? = null }\n";
    let capabilities = json!({"textDocument": {"definition": {"linkSupport": true}}});
    let (mut client, _workspace, uris) =
        session_on(&[("A.kt", a_text), ("B.kt", "class B\n")], capabilities).await;
    let found = client
        .request(
            2,
            "textDocument/definition",
            json!({"textDocument": {"uri": uris[0]}, "position": position(a_text, "B?")}),
        )
        .await;
    let link = &found["result"][0];
    assert_eq!(link["targetUri"], json!(uris[1]), "{found}");
    assert_eq!(
        link["targetSelectionRange"]["start"],
        json!({"line": 0, "character": 6})
    );
}

/// REQ-9930: find references crosses Kotlin files.
#[tokio::test]
async fn kotlin_references_cross_files() {
    let a_text = "class A { val one: B? = null; val two: B? = null }\n";
    let b_text = "class B\n";
    let (mut client, _workspace, uris) =
        session_on(&[("B.kt", b_text), ("A.kt", a_text)], json!({})).await;
    let found = client
        .request(
            2,
            "textDocument/references",
            json!({
                "textDocument": {"uri": uris[0]},
                "position": position(b_text, "B"),
                "context": {"includeDeclaration": false}
            }),
        )
        .await;
    let starts: Vec<(&Value, &Value)> = found["result"]
        .as_array()
        .unwrap_or_else(|| panic!("{found}"))
        .iter()
        .map(|l| (&l["uri"], &l["range"]["start"]["character"]))
        .collect();
    let at: Vec<usize> = a_text.match_indices("B?").map(|(i, _)| i).collect();
    assert_eq!(
        starts,
        [
            (&json!(uris[1]), &json!(at[0])),
            (&json!(uris[1]), &json!(at[1]))
        ]
    );
}

/// REQ-9930: find references on a Kotlin operator function answers each
/// operator that calls it, in a file that never spells its name too.
#[tokio::test]
async fn kotlin_references_find_operator_calls() {
    let v_text = "package p\n\
                  class V(val x: Int)\n\
                  operator fun V.plus(o: V) = V(x + o.x)\n\
                  operator fun V.get(i: Int) = x + i\n\
                  operator fun V.contains(i: Int) = i == x\n\
                  operator fun V.unaryMinus() = V(-x)\n";
    let use_text = "package p\n\
                    fun use(a: V, b: V) {\n    \
                    val s = a + b\n    \
                    val g = a[1]\n    \
                    val c = 1 in a\n    \
                    val n = -a\n\
                    }\n";
    let (mut client, _workspace, uris) =
        session_on(&[("V.kt", v_text), ("Use.kt", use_text)], json!({})).await;
    for (id, (function, operator)) in [
        ("plus", "+ b"),
        ("get", "[1]"),
        ("contains", "in a"),
        ("unaryMinus", "-a"),
    ]
    .into_iter()
    .enumerate()
    {
        let found = client
            .request(
                id as i64 + 2,
                "textDocument/references",
                json!({
                    "textDocument": {"uri": uris[0]},
                    "position": position(v_text, function),
                    "context": {"includeDeclaration": false}
                }),
            )
            .await;
        let locations: Vec<(&Value, &Value)> = found["result"]
            .as_array()
            .unwrap_or_else(|| panic!("{function}: {found}"))
            .iter()
            .map(|l| (&l["uri"], &l["range"]["start"]))
            .collect();
        assert_eq!(
            locations,
            [(&json!(uris[1]), &position(use_text, operator))],
            "{function}"
        );
    }
}

/// REQ-9930: find references on a Kotlin convention function answers each
/// construct that calls it without writing its name, for a member and for an
/// imported extension.
#[tokio::test]
async fn kotlin_references_find_convention_calls() {
    let member_text = "package p\n\
        import kotlin.reflect.KProperty\n\
        class D {\n\
        operator fun provideDelegate(t: Any?, p: KProperty<*>) = this\n\
        operator fun getValue(t: Any?, p: KProperty<*>) = 1\n\
        operator fun setValue(t: Any?, p: KProperty<*>, v: Int) {}\n\
        }\n\
        class Acc { operator fun plusAssign(i: Int) {} }\n\
        class Sum { operator fun plus(i: Int) = this }\n\
        class Steps {\n\
        operator fun hasNext() = false\n\
        operator fun next() = 1\n\
        }\n\
        class Bag { operator fun iterator() = Steps() }\n\
        class Two {\n\
        operator fun component1() = 1\n\
        operator fun component2() = 2\n\
        }\n\
        class F { operator fun invoke() = 0 }\n\
        class ED\n\
        class EAcc\n\
        class ESum\n\
        class ESteps\n\
        class EBag\n\
        class ETwo\n\
        class EF\n";
    let extension_text = "package q\n\
        import kotlin.reflect.KProperty\n\
        import p.*\n\
        operator fun ED.provideDelegate(t: Any?, p: KProperty<*>) = this\n\
        operator fun ED.getValue(t: Any?, p: KProperty<*>) = 1\n\
        operator fun ED.setValue(t: Any?, p: KProperty<*>, v: Int) {}\n\
        operator fun EAcc.plusAssign(i: Int) {}\n\
        operator fun ESum.plus(i: Int) = this\n\
        operator fun ESteps.hasNext() = false\n\
        operator fun ESteps.next() = 1\n\
        operator fun EBag.iterator() = ESteps()\n\
        operator fun ETwo.component1() = 1\n\
        operator fun ETwo.component2() = 2\n\
        operator fun EF.invoke() = 0\n";
    let use_text = "package r\n\
        import p.*\n\
        import q.provideDelegate\n\
        import q.getValue\n\
        import q.setValue\n\
        import q.plusAssign\n\
        import q.plus\n\
        import q.hasNext\n\
        import q.next\n\
        import q.iterator\n\
        import q.component1\n\
        import q.component2\n\
        import q.invoke\n\
        val top /*top*/by D()\n\
        class Holder {\n\
        var held: Int /*held*/by D()\n\
        var other: Int /*other*/by ED()\n\
        }\n\
        fun members(acc: Acc, sum: Sum, bag: Bag, two: Two, f: F, all: Array<Two>) {\n\
        val x /*local*/by D()\n\
        acc /*acc*/+= 1\n\
        var s = sum\n\
        s /*sum*/+= 1\n\
        for (e in /*bag*/bag) {}\n\
        val (/*a*/a, /*b*/b) = two\n\
        for ((/*c*/c, /*d*/d) in all) {}\n\
        /*f*/f()\n\
        }\n\
        fun extensions(acc: EAcc, sum: ESum, bag: EBag, two: ETwo, f: EF) {\n\
        val x /*elocal*/by ED()\n\
        acc /*eacc*/+= 1\n\
        var s = sum\n\
        s /*esum*/+= 1\n\
        for (e in /*ebag*/bag) {}\n\
        val (/*ea*/a, /*eb*/b) = two\n\
        /*ef*/f()\n\
        }\n";
    let (mut client, _workspace, uris) = session_on(
        &[
            ("Members.kt", member_text),
            ("Extensions.kt", extension_text),
            ("Use.kt", use_text),
        ],
        json!({}),
    )
    .await;
    // Each function, and the markers in front of the code that calls it.
    let cases: &[(&str, &[&str], &[&str])] = &[
        (
            "provideDelegate",
            &["top", "held", "local"],
            &["other", "elocal"],
        ),
        ("getValue", &["top", "held", "local"], &["other", "elocal"]),
        ("setValue", &["held"], &["other"]),
        ("plusAssign", &["acc"], &["eacc"]),
        ("plus(", &["sum"], &["esum"]),
        ("iterator", &["bag"], &["ebag"]),
        ("hasNext", &["bag"], &["ebag"]),
        ("next", &["bag"], &["ebag"]),
        ("component1", &["a", "c"], &["ea"]),
        ("component2", &["b", "d"], &["eb"]),
        ("invoke", &["f"], &["ef"]),
    ];
    let mut id = 1;
    let mut wrong = Vec::new();
    for &(function, member_uses, extension_uses) in cases {
        for (declaring, uri, uses) in [
            (member_text, &uris[0], member_uses),
            (extension_text, &uris[1], extension_uses),
        ] {
            let needle = match function.strip_suffix('(') {
                Some(_) => function.to_owned(),
                None => format!("{function}("),
            };
            id += 1;
            let found = client
                .request(
                    id,
                    "textDocument/references",
                    json!({
                        "textDocument": {"uri": uri},
                        "position": position(declaring, &needle),
                        "context": {"includeDeclaration": false}
                    }),
                )
                .await;
            let found: Vec<Value> = found["result"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|l| l["uri"] == json!(uris[2]))
                .filter(|l| l["range"]["start"]["line"].as_u64() > Some(12))
                .map(|l| l["range"]["start"].clone())
                .collect();
            let expected: Vec<Value> = uses
                .iter()
                .map(|marker| {
                    let marker = format!("/*{marker}*/");
                    let mut at = position(use_text, &marker);
                    at["character"] =
                        json!(at["character"].as_u64().unwrap() + marker.len() as u64);
                    at
                })
                .collect();
            if found != expected {
                wrong.push(format!(
                    "{declaring:.9} {function}: {found:?} != {expected:?}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// REQ-9930: the `by` of a delegated property goes to the delegate's
/// `getValue`, a rename is refused for a function that a construct calls
/// without naming it, and an imported extension function resolves to its
/// declaration.
#[tokio::test]
async fn kotlin_convention_calls_navigate_and_keep_their_names() {
    let library_text = "package q\n\
        import kotlin.reflect.KProperty\n\
        class D\n\
        operator fun D.getValue(t: Any?, p: KProperty<*>) = 1\n\
        data class P(val first: Int, val second: Int)\n\
        class F { operator fun invoke() = 0 }\n\
        fun D.ping() = 0\n";
    let use_text = "package r\n\
        import q.*\n\
        import q.getValue\n\
        fun use(d: D, p: P, f: F) {\n\
        val x by d\n\
        val (a, b) = p\n\
        f()\n\
        d.ping()\n\
        p.first\n\
        }\n";
    let (mut client, _workspace, uris) =
        session_on(&[("Lib.kt", library_text), ("Use.kt", use_text)], json!({})).await;
    for (id, needle, declared) in [(2, "by d", "getValue("), (3, "ping()", "ping()")] {
        let found = client
            .request(
                id,
                "textDocument/definition",
                json!({
                    "textDocument": {"uri": uris[1]},
                    "position": position(use_text, needle)
                }),
            )
            .await;
        let target = &found["result"][0];
        assert_eq!(target["uri"], json!(uris[0]), "{needle}: {found}");
        assert_eq!(
            target["range"]["start"],
            position(library_text, declared),
            "{needle}: {found}"
        );
    }
    for (id, needle) in [(4, "getValue("), (5, "invoke()")] {
        let renamed = client
            .request(
                id,
                "textDocument/rename",
                json!({
                    "textDocument": {"uri": uris[0]},
                    "position": position(library_text, needle),
                    "newName": "renamed"
                }),
            )
            .await;
        let message = renamed["error"]["message"].as_str().unwrap_or_default();
        assert!(message.contains("operator"), "{needle}: {renamed}");
    }
    // A destructured data class property keeps its rename: its component
    // follows the property.
    let renamed = client
        .request(
            6,
            "textDocument/rename",
            json!({
                "textDocument": {"uri": uris[0]},
                "position": position(library_text, "first"),
                "newName": "renamed"
            }),
        )
        .await;
    assert!(renamed["error"].is_null(), "{renamed}");
}

/// REQ-9929: a rename is refused for a `componentN` that a destructuring
/// declaration calls, as a member and as an imported extension, and for the
/// `invoke` that a value named `invoke` calls.
#[tokio::test]
async fn kotlin_rename_keeps_the_names_that_constructs_call() {
    let library_text = "package q\n\
        class M { operator fun component1() = 1 }\n\
        class E\n\
        operator fun E.component2() = 2\n\
        class F { operator fun invoke() = 0 }\n";
    let use_text = "package r\n\
        import q.*\n\
        import q.component2\n\
        fun use(m: M, e: E, invoke: F) {\n\
        val (a) = m\n\
        val (_, b) = e\n\
        invoke()\n\
        }\n";
    let (mut client, _workspace, uris) =
        session_on(&[("Lib.kt", library_text), ("Use.kt", use_text)], json!({})).await;
    for (id, needle) in [(2, "component1("), (3, "component2("), (4, "invoke()")] {
        let renamed = client
            .request(
                id,
                "textDocument/rename",
                json!({
                    "textDocument": {"uri": uris[0]},
                    "position": position(library_text, needle),
                    "newName": "renamed"
                }),
            )
            .await;
        let message = renamed["error"]["message"].as_str().unwrap_or_default();
        assert!(message.contains("operator"), "{needle}: {renamed}");
    }
    let found = client
        .request(
            5,
            "textDocument/references",
            json!({
                "textDocument": {"uri": uris[0]},
                "position": position(library_text, "invoke()"),
                "context": {"includeDeclaration": false}
            }),
        )
        .await;
    assert_eq!(
        found["result"][0]["range"]["start"],
        position(use_text, "invoke()"),
        "{found}"
    );
    assert_eq!(found["result"].as_array().map(Vec::len), Some(1), "{found}");
}

/// REQ-9929, REQ-9930: document highlight and the call hierarchy show the
/// constructs that call a convention function, several of which can share a
/// range.
#[tokio::test]
async fn kotlin_highlights_and_call_hierarchy_show_convention_calls() {
    let text = "package p\n\
        class D { operator fun getValue(t: Any?, p: Any) = 1 }\n\
        class Steps {\n\
        operator fun hasNext() = false\n\
        operator fun next() = 1\n\
        }\n\
        class Bag { operator fun iterator() = Steps() }\n\
        class Two { operator fun component1() = 1 }\n\
        class F { operator fun invoke() = 0 }\n\
        fun use(bag: Bag, two: Two, f: F) {\n\
        val x by D()\n\
        for (e in /*bag*/bag) {}\n\
        val (/*a*/a) = two\n\
        /*f*/f()\n\
        }\n";
    let (mut client, _workspace, uris) = session_on(&[("A.kt", text)], json!({})).await;
    let after = |marker: &str| {
        let mut at = position(text, marker);
        at["character"] = json!(at["character"].as_u64().unwrap() + marker.len() as u64);
        at
    };
    let by = position(text, "by D");
    let cases = [
        ("getValue(", by.clone()),
        ("hasNext(", after("/*bag*/")),
        ("next(", after("/*bag*/")),
        ("iterator(", after("/*bag*/")),
        ("component1(", after("/*a*/")),
        ("invoke(", after("/*f*/")),
    ];
    let mut id = 1;
    for (function, call) in &cases {
        let at = json!({
            "textDocument": {"uri": uris[0]},
            "position": position(text, function)
        });
        id += 1;
        let highlights = client
            .request(id, "textDocument/documentHighlight", at.clone())
            .await;
        let starts: Vec<&Value> = highlights["result"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|h| &h["range"]["start"])
            .collect();
        assert_eq!(
            starts,
            [&position(text, function), call],
            "{function}: {highlights}"
        );
        id += 1;
        let prepared = client
            .request(id, "textDocument/prepareCallHierarchy", at)
            .await;
        id += 1;
        let incoming = client
            .request(
                id,
                "callHierarchy/incomingCalls",
                json!({"item": prepared["result"][0]}),
            )
            .await;
        assert_eq!(incoming["result"][0]["from"]["name"], "use", "{incoming}");
        assert_eq!(
            &incoming["result"][0]["fromRanges"][0]["start"], call,
            "{function}: {incoming}"
        );
    }
    // The `by` itself highlights with the function it reads the property with.
    let highlights = client
        .request(
            id + 1,
            "textDocument/documentHighlight",
            json!({"textDocument": {"uri": uris[0]}, "position": by}),
        )
        .await;
    assert_eq!(
        highlights["result"].as_array().map(Vec::len),
        Some(2),
        "{highlights}"
    );
    let prepared = client
        .request(
            id + 2,
            "textDocument/prepareCallHierarchy",
            json!({"textDocument": {"uri": uris[0]}, "position": position(text, "use(")}),
        )
        .await;
    let outgoing = client
        .request(
            id + 3,
            "callHierarchy/outgoingCalls",
            json!({"item": prepared["result"][0]}),
        )
        .await;
    let called: Vec<&str> = outgoing["result"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|call| call["to"]["name"].as_str())
        .collect();
    for function in [
        "getValue",
        "iterator",
        "hasNext",
        "next",
        "component1",
        "invoke",
    ] {
        assert!(called.contains(&function), "{function}: {outgoing}");
    }
}

/// REQ-9930: the type and call hierarchies round-trip their items on a
/// Kotlin document.
#[tokio::test]
async fn kotlin_hierarchy_items_round_trip() {
    let text = "open class A { fun run() {} }\nclass B : A() { fun go() { run() } }\n";
    let (mut client, _workspace, uris) = session_on(&[("A.kt", text)], json!({})).await;
    let at = |needle: &str| json!({"textDocument": {"uri": uris[0]}, "position": position(text, needle)});
    let prepared = client
        .request(2, "textDocument/prepareTypeHierarchy", at("A {"))
        .await;
    let item = prepared["result"][0].clone();
    assert_eq!(item["name"], json!("A"), "{prepared}");
    let subtypes = client
        .request(3, "typeHierarchy/subtypes", json!({"item": item}))
        .await;
    assert_eq!(subtypes["result"][0]["name"], json!("B"), "{subtypes}");
    let prepared = client
        .request(4, "textDocument/prepareCallHierarchy", at("run()"))
        .await;
    let item = prepared["result"][0].clone();
    assert_eq!(item["name"], json!("run"), "{prepared}");
    let incoming = client
        .request(5, "callHierarchy/incomingCalls", json!({"item": item}))
        .await;
    assert_eq!(
        incoming["result"][0]["from"]["name"],
        json!("go"),
        "{incoming}"
    );
    let call = text.rfind("run()").unwrap();
    let column = call - text[..call].rfind('\n').unwrap() - 1;
    assert_eq!(
        incoming["result"][0]["fromRanges"][0]["start"],
        json!({"line": 1, "character": column})
    );
    let caller = &incoming["result"][0]["from"];
    let outgoing = client
        .request(6, "callHierarchy/outgoingCalls", json!({"item": caller}))
        .await;
    assert_eq!(outgoing["result"][0]["to"]["name"], "run", "{outgoing}");
    let (answer, partial) = client
        .streamed(7, "callHierarchy/outgoingCalls", json!({"item": caller}))
        .await;
    assert_eq!(answer["result"], json!([]), "{answer}");
    assert_eq!(partial, [outgoing["result"].clone()]);
}

/// REQ-9878, REQ-9930: a Kotlin call past its last parameter marks none
/// active for a client that takes it, and leaves it out otherwise.
#[tokio::test]
async fn kotlin_signature_help_marks_no_parameter_past_the_end() {
    let text = "class A {\n  fun one(a: Int) = a\n  fun f() = one(1, 2)\n}\n";
    for per_signature in [false, true] {
        for (declares, expected) in [(true, Some(json!(null))), (false, None)] {
            let capabilities = json!({"textDocument": {"signatureHelp": {"signatureInformation": {
                "noActiveParameterSupport": declares, "activeParameterSupport": per_signature
            }}}});
            let (mut client, _workspace, uris) = session_on(&[("A.kt", text)], capabilities).await;
            let help = client
                .request(
                    2,
                    "textDocument/signatureHelp",
                    json!({"textDocument": {"uri": uris[0]}, "position": position(text, "2)")}),
                )
                .await;
            let signature = &help["result"]["signatures"][0];
            assert!(
                signature["label"]
                    .as_str()
                    .is_some_and(|l| l.contains("one")),
                "{help}"
            );
            let result = &help["result"];
            let (active, absent) = if per_signature {
                (signature, result)
            } else {
                (result, signature)
            };
            assert_eq!(active.get("activeParameter").cloned(), expected, "{help}");
            assert!(absent.get("activeParameter").is_none(), "{help}");
        }
    }
}

// Parser counters are process-wide. Run each restart scenario in isolation.
fn in_restart_child(test: &str) -> bool {
    const CHILD: &str = "VLIE_INDEX_RESTART_CHILD";
    if std::env::var_os(CHILD).is_some() {
        return true;
    }
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .arg(test)
        .arg("--nocapture")
        .env(CHILD, "1")
        .status()
        .unwrap();
    assert!(status.success());
    false
}

fn parses() -> u64 {
    vlie_parse_queries::counters::snapshot()
        .iter()
        .filter(|c| matches!(c.name, "diet_parses" | "full_parses"))
        .map(|c| c.value)
        .sum()
}

/// A disk event can be the last notification before shutdown. The next
/// scan must find the file under its canonical name, even through a link.
#[tokio::test]
async fn warm_restart_reuses_disk_creations_and_renames() {
    let Some((folder, phase)) = restart_phase() else {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("workspace");
        std::fs::create_dir(&root).unwrap();
        #[cfg(unix)]
        let folder = {
            let link = dir.path().join("link");
            std::os::unix::fs::symlink(&root, &link).unwrap();
            link
        };
        #[cfg(not(unix))]
        let folder = dir.path().join("workspace");
        for phase in 0..4 {
            run_restart_phase(
                "warm_restart_reuses_disk_creations_and_renames",
                &folder,
                phase,
            );
        }
        return;
    };
    let root = folder.canonicalize().unwrap();
    let indexes = vlie_ide_workspace_indexes::workspace_indexes();
    let store = vlie_item_tree::persist::open_workspace_store_in(
        &root,
        &crate::workspace_cache_dir(),
        &indexes,
    )
    .unwrap();
    let tables: Vec<_> = indexes.iter().map(|index| index.table()).collect();
    let mask = tables.iter().fold(0, |bits, table| bits | table.bit());
    let text = "class Disk {}";
    let created = folder.join("Created.java");
    let renamed = folder.join("Renamed.java");
    let opened = folder.join("Opened.java");
    let uri = vlie_lsp::uri::from_path(&created).0;
    let previous = [None, Some(&created), Some(&renamed), Some(&opened)][phase];
    let before = parses();
    let (mut client, server) = start();
    let params = json!({
        "processId": null, "rootUri": vlie_lsp::uri::from_path(&folder).0,
        "capabilities": {"workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}}
    });
    client.request(1, "initialize", params).await;
    client.notify("initialized", json!({})).await;
    usages_collected(&mut client).await;
    if let Some(path) = previous {
        assert_eq!(parses(), before, "reparsed {path:?} on restart");
    }
    let changed = if previous.is_none() {
        std::fs::write(&created, text).unwrap();
        client
            .notify("workspace/didCreateFiles", json!({"files": [{"uri": uri}]}))
            .await;
        Some(&created)
    } else if previous == Some(&created) {
        std::fs::rename(&created, &renamed).unwrap();
        let new_uri = vlie_lsp::uri::from_path(&renamed).0;
        client
            .notify(
                "workspace/didRenameFiles",
                json!({"files": [{"oldUri": uri, "newUri": new_uri}]}),
            )
            .await;
        Some(&renamed)
    } else if previous == Some(&renamed) {
        std::fs::remove_file(&renamed).unwrap();
        let old = vlie_lsp::uri::from_path(&renamed).0;
        client
            .notify("workspace/didDeleteFiles", json!({"files": [{"uri": old}]}))
            .await;
        // The editor can open a new file before a watcher sees it.
        let document = json!({
            "uri": vlie_lsp::uri::from_path(&opened).0, "languageId": "java",
            "version": 1, "text": text
        });
        client
            .notify("textDocument/didOpen", json!({"textDocument": document}))
            .await;
        std::fs::write(&opened, text).unwrap();
        Some(&opened)
    } else {
        None
    };
    let response = client.request(2, "shutdown", Value::Null).await;
    assert!(response.get("error").is_none(), "{response}");
    client.notify("exit", Value::Null).await;
    assert_eq!(server.await.unwrap(), 0);
    if let Some(path) = changed {
        let entry = store_entry(&root, &path.canonicalize().unwrap(), text);
        let expected = if path == &opened {
            mask
        } else {
            mask & !vlie_store::Table::Usage.bit()
        };
        assert_eq!(
            present_masks(&store, &[entry], &indexes),
            [expected],
            "{path:?}"
        );
    }
}

fn syntax_check_files() -> u64 {
    vlie_parse_queries::counters::snapshot()
        .iter()
        .filter(|c| c.name == "syntax_check_files")
        .map(|c| c.value)
        .sum()
}

/// REQ-1837, REQ-1838: indexing a workspace, and collecting its usages,
/// never runs the syntax validator on a file nobody opened; opening one
/// does.
#[tokio::test]
async fn background_indexing_never_runs_the_syntax_validator() {
    if !in_restart_child("background_indexing_never_runs_the_syntax_validator") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    // A varargs parameter that is not last, which the validator reports.
    let text = "class A { void f(int... a, int b) { } }\n";
    for name in ["A.java", "B.java", "C.java"] {
        std::fs::write(root.join(name), text).unwrap();
    }
    std::fs::write(root.join("K.kt"), "class K { fun f(x: String??) {} }\n").unwrap();
    assert_eq!(syntax_check_files(), 0);
    let (mut client, server) = start();
    let params = json!({
        "processId": null, "rootUri": vlie_lsp::uri::from_path(&root).0, "capabilities": {}
    });
    client.request(1, "initialize", params).await;
    client.notify("initialized", json!({})).await;
    usages_collected(&mut client).await;
    assert_eq!(
        syntax_check_files(),
        0,
        "indexing ran the validator on closed files"
    );

    let uri = vlie_lsp::uri::from_path(&root.join("A.java")).0;
    let document = json!({"uri": uri, "languageId": "java", "version": 1, "text": text});
    client
        .notify("textDocument/didOpen", json!({"textDocument": document}))
        .await;
    let published = client.notification("textDocument/publishDiagnostics").await;
    assert_eq!(published["params"]["uri"], json!(uri));
    assert_eq!(
        syntax_check_files(),
        1,
        "only the opened file runs the validator"
    );
    let response = client.request(2, "shutdown", Value::Null).await;
    assert!(response.get("error").is_none(), "{response}");
    client.notify("exit", Value::Null).await;
    assert_eq!(server.await.unwrap(), 0);
}

/// How the store of the workspace at `root` names the file at `path` holding
/// `text`. A path the scan doesn't admit is given the compilation of one it
/// does, as every file of these workspaces shares one.
fn store_entry(root: &std::path::Path, path: &std::path::Path, text: &str) -> StoreEntry {
    let reader = vlie_vfs::Vfs::new().disk_reader();
    let files = vlie_workspace::scan_workspace(root, &reader).read_files();
    let path = vlie_core::logical_path(path);
    let scanned = files.iter().find(|file| file.path == path);
    StoreEntry {
        compilation: scanned
            .or(files.first())
            .and_then(|file| file.compilation.clone()),
        language: path
            .rsplit('.')
            .next()
            .map_or_else(Default::default, vlie_core::Language::from_extension),
        path,
        content_hash: vlie_core::ContentHash::of(text),
    }
}

#[tokio::test]
async fn warm_restart_reuses_closed_files_and_flushes_saved_edits() {
    let phase = restart_phase();
    let fixture = phase.is_none().then(|| tempfile::tempdir().unwrap());
    let root = phase.as_ref().map_or_else(
        || fixture.as_ref().unwrap().path().canonicalize().unwrap(),
        |(root, _)| root.clone(),
    );
    let a = root.join("A.java");
    let b = root.join("B.java");
    let original = "class A {}";
    let edited = "class A { int n; }";
    let overlay = "class B { int unsaved; }";
    if phase.is_none() {
        std::fs::write(&a, original).unwrap();
        std::fs::write(&b, "class B {}").unwrap();
    }
    let indexes = vlie_ide_workspace_indexes::workspace_indexes();
    let store = vlie_item_tree::persist::open_workspace_store_in(
        &root,
        &crate::workspace_cache_dir(),
        &indexes,
    )
    .unwrap();
    let key = |path: &std::path::Path, text: &str| store_entry(&root, path, text);
    let keys = [key(&a, original), key(&b, "class B {}")];
    let tables: Vec<_> = indexes.iter().map(|index| index.table()).collect();
    let mask = tables.iter().fold(0, |bits, table| bits | table.bit());
    if let Some((_, phase)) = phase {
        let warm = phase == 1;
        let before = parses();
        let (mut client, server) = start();
        let params = json!({
            "processId": null, "rootUri": vlie_lsp::uri::from_path(&root).0, "capabilities": {}
        });
        client.request(1, "initialize", params).await;
        client.notify("initialized", json!({})).await;
        // The indexing trace precedes background work. Wait for the usage
        // pass too, so a late reparse cannot escape the warm assertion.
        usages_collected(&mut client).await;
        if warm {
            assert_eq!(parses(), before);
            assert_eq!(present_masks(&store, &keys, &indexes), [mask, mask]);
            let overlay_document = json!({
                "uri": vlie_lsp::uri::from_path(&b).0, "languageId": "java",
                "version": 1, "text": overlay
            });
            client
                .notify(
                    "textDocument/didOpen",
                    json!({"textDocument": overlay_document}),
                )
                .await;
            std::fs::write(&a, edited).unwrap();
            let uri = vlie_lsp::uri::from_path(&a).0;
            let document = json!({
                "uri": uri, "languageId": "java", "version": 1, "text": edited
            });
            client
                .notify("textDocument/didOpen", json!({"textDocument": document}))
                .await;
            client
                .notify("textDocument/didSave", json!({"textDocument":{"uri":uri}}))
                .await;
        } else {
            assert!(parses() > before, "cold indexing runs diet parses");
            assert_eq!(
                present_masks(&store, &keys, &indexes),
                [mask & !vlie_store::Table::Usage.bit(); 2]
            );
            // Opening saved sources makes them eligible for usage persistence.
            for (path, text) in [(&a, original), (&b, "class B {}")] {
                client.notify("textDocument/didOpen", json!({"textDocument": {
                    "uri": vlie_lsp::uri::from_path(path).0, "languageId": "java", "version": 1, "text": text
                }})).await;
                usages_collected(&mut client).await;
            }
            assert_eq!(present_masks(&store, &keys, &indexes), [mask, mask]);
        }
        let response = client.request(2, "shutdown", Value::Null).await;
        assert!(response.get("error").is_none(), "{response}");
        client.notify("exit", Value::Null).await;
        assert_eq!(server.await.unwrap(), 0);
        return;
    }
    for phase in 0..2 {
        run_restart_phase(
            "warm_restart_reuses_closed_files_and_flushes_saved_edits",
            &root,
            phase,
        );
    }
    // The old text of the saved file stays for other worktrees until a
    // reclaim finds that none holds it.
    store.reclaim(std::time::Duration::ZERO).unwrap();
    assert_eq!(present_masks(&store, &[key(&b, overlay)], &indexes), [0]);
    let masks = present_masks(
        &store,
        &[keys[0].clone(), keys[1].clone(), key(&a, edited)],
        &vlie_ide_workspace_indexes::content_indexes(),
    );
    assert_eq!(
        masks,
        [
            0,
            mask & !vlie_store::Table::Usage.bit(),
            mask & !vlie_store::Table::Usage.bit()
        ]
    );
}

/// A restart must cross a process boundary: the analysis pool is
/// process-wide and work from an exited in-memory server can still be
/// running, incrementing the parser counters of a later session.
fn restart_phase() -> Option<(std::path::PathBuf, usize)> {
    let root = std::env::var_os("VLIE_RESTART_ROOT")?;
    let phase = std::env::var("VLIE_RESTART_PHASE")
        .unwrap()
        .parse()
        .unwrap();
    Some((root.into(), phase))
}

/// Run one session in a fresh process, keeping the workspace on disk for
/// the next session. The parent owns the workspace and cache directories.
fn run_restart_phase(test: &str, root: &std::path::Path, phase: usize) {
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([&format!("session::{test}"), "--exact", "--nocapture"])
        .env("VLIE_RESTART_ROOT", root)
        .env("VLIE_RESTART_CACHE", crate::workspace_cache_dir())
        .env("VLIE_RESTART_PHASE", phase.to_string())
        .status()
        .unwrap();
    assert!(status.success(), "{test}: restart phase {phase} failed");
}

/// One server session on `root`: initialize, wait for the usage pass, run
/// `during`, then shut down. Returns how many files the session parsed
/// before `during` ran.
async fn restart_session(root: &std::path::Path, during: impl AsyncFnOnce(&mut TestClient)) -> u64 {
    let before = parses();
    let (mut client, server) = start();
    let params = json!({
        "processId": null, "rootUri": vlie_lsp::uri::from_path(root).0, "capabilities": {}
    });
    client.request(1, "initialize", params).await;
    client.notify("initialized", json!({})).await;
    usages_collected(&mut client).await;
    let parsed = parses() - before;
    during(&mut client).await;
    let response = client.request(2, "shutdown", Value::Null).await;
    assert!(response.get("error").is_none(), "{response}");
    client.notify("exit", Value::Null).await;
    assert_eq!(server.await.unwrap(), 0);
    parsed
}

/// Open `path` holding `text` as a Java or Kotlin document, then close it.
async fn open_and_close(client: &mut TestClient, path: &std::path::Path, text: &str) {
    let uri = vlie_lsp::uri::from_path(path).0;
    let language = if path.extension().is_some_and(|e| e == "java") {
        "java"
    } else {
        "kotlin"
    };
    let document = json!({"uri": uri, "languageId": language, "version": 1, "text": text});
    client
        .notify("textDocument/didOpen", json!({"textDocument": document}))
        .await;
    client
        .notify(
            "textDocument/didClose",
            json!({"textDocument": {"uri": uri}}),
        )
        .await;
}

/// REQ-9895, REQ-8540: a source the editor opens beside an indexed one
/// joins where the next scan lists it, so the next start finds the same
/// workspace order and parses no closed file. Build output and build
/// scripts the editor opens, which the scan skips, never join and never
/// reach the store.
#[tokio::test]
async fn opened_files_join_in_scan_order_and_excluded_ones_never_join() {
    if let Some((root, phase)) = restart_phase() {
        if phase == 0 {
            restart_session(&root, async |client| {
                let a = root.join("A.java");
                std::fs::write(&a, "class A { Z z; }").unwrap();
                open_and_close(client, &a, "class A { Z z; }").await;
                open_and_close(client, &root.join("build/Out.java"), "class Out {}").await;
                open_and_close(client, &root.join("build.gradle.kts"), "plugins { java }").await;
            })
            .await;
        } else {
            assert_eq!(restart_session(&root, async |_| {}).await, 0);
        }
        return;
    }
    let test = "opened_files_join_in_scan_order_and_excluded_ones_never_join";
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let z = root.join("Z.java");
    let a = root.join("A.java");
    let output = root.join("build").join("Out.java");
    let script = root.join("build.gradle.kts");
    std::fs::write(&z, "class Z { A a; }").unwrap();
    std::fs::create_dir(root.join("build")).unwrap();
    std::fs::write(&output, "class Out {}").unwrap();
    std::fs::write(&script, "plugins { java }").unwrap();
    let indexes = vlie_ide_workspace_indexes::workspace_indexes();
    let store = vlie_item_tree::persist::open_workspace_store_in(
        &root,
        &crate::workspace_cache_dir(),
        &indexes,
    )
    .unwrap();
    let tables: Vec<_> = indexes.iter().map(|index| index.table()).collect();
    let key = |path: &std::path::Path, text: &str| store_entry(&root, path, text);

    run_restart_phase(test, &root, 0);
    let masks = present_masks(
        &store,
        &[
            key(&a, "class A { Z z; }"),
            key(&z, "class Z { A a; }"),
            key(&output, "class Out {}"),
            key(&script, "plugins { java }"),
        ],
        &indexes,
    );
    let mask = tables.iter().fold(0, |bits, table| bits | table.bit());
    let content_mask = mask & !vlie_store::Table::Usage.bit();
    assert_eq!(
        masks[0] & content_mask,
        content_mask,
        "the opened source was not indexed"
    );
    assert_eq!(
        masks[1], content_mask,
        "the unopened source was not indexed"
    );
    assert_eq!(&masks[2..], [0, 0], "an excluded file reached the store");
    run_restart_phase(test, &root, 1);
}

/// REQ-9895: an unsaved declaration edit at shutdown leaves the stored
/// usage lists of the saved files as the saved workspace resolves them, so
/// the next start resolves no unchanged file again.
#[tokio::test]
async fn an_unsaved_declaration_edit_keeps_the_saved_usage_lists() {
    if let Some((root, phase)) = restart_phase() {
        match phase {
            0 => {
                restart_session(&root, async |client| {
                    client.notify("textDocument/didOpen", json!({"textDocument": {
                        "uri": vlie_lsp::uri::from_path(&root.join("A.java")).0,
                        "languageId": "java", "version": 1, "text": "class A { void f() { new B().g(); } }"
                    }})).await;
                    usages_collected(client).await;
                })
                .await;
            }
            1 => {
                restart_session(&root, async |client| {
                    let document = json!({
                        "uri": vlie_lsp::uri::from_path(&root.join("B.java")).0,
                        "languageId": "java",
                        "version": 1,
                        "text": "class B { void g() {} void unsaved() {} }"
                    });
                    client
                        .notify("textDocument/didOpen", json!({"textDocument": document}))
                        .await;
                })
                .await;
            }
            2 => assert_eq!(restart_session(&root, async |_| {}).await, 0),
            _ => panic!("unexpected restart phase {phase}"),
        }
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join("A.java"), "class A { void f() { new B().g(); } }").unwrap();
    std::fs::write(root.join("B.java"), "class B { void g() {} }").unwrap();
    for phase in 0..3 {
        run_restart_phase(
            "an_unsaved_declaration_edit_keeps_the_saved_usage_lists",
            &root,
            phase,
        );
    }
}

/// REQ-6049: while another process holds the library store's writer, as a
/// peer server or `vlie check` filing archives does, the indexing job waits
/// for it on its own thread and the main loop answers syntax requests.
#[tokio::test]
async fn syntax_requests_answer_while_a_peer_holds_the_library_writer() {
    const CHILD: &str = "VLIE_WRITER_CONTENTION_CHILD";
    let test = "syntax_requests_answer_while_a_peer_holds_the_library_writer";
    if std::env::var_os(CHILD).is_none() {
        // A cache of its own, so the scan has archives to file and the
        // writer it waits for is the one this test holds.
        let cache = tempfile::tempdir().unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([test, "--nocapture"])
            .env(CHILD, "1")
            .env("XDG_CACHE_HOME", cache.path())
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let workspace = tempfile::tempdir().unwrap();
    let path = workspace.path().join("A.java");
    let text = "class A {\n  void f() {\n  }\n}\n";
    std::fs::write(&path, text).unwrap();
    let store = vlie_store::Store::shared(&vlie_library_index::default_cache_dir(None)).unwrap();
    let (held, holding) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let holder = std::thread::spawn(move || {
        store.write(|_| {
            held.send(()).unwrap();
            let _ = released.recv();
            Ok(())
        })
    });
    holding.recv().unwrap();
    let (mut client, server) = start();
    let params = json!({
        "processId": null, "rootUri": vlie_lsp::uri::from_path(workspace.path()).0,
        "capabilities": {"window": {"workDoneProgress": true}}, "trace": "off"
    });
    client.request(1, "initialize", params).await;
    client.notify("initialized", json!({})).await;
    let uri = vlie_lsp::uri::from_path(&path).0;
    let document = json!({"uri": uri, "languageId": "java", "version": 1, "text": text});
    client
        .notify("textDocument/didOpen", json!({"textDocument": document}))
        .await;
    // The source scan's delivery starts classpath loading. Keep the peer's
    // write lock until a syntax request answers after that delivery.
    let deadline = deadline();
    loop {
        let progress = client.notification_by("$/progress", deadline).await;
        if progress["params"]["value"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("loading the classpath"))
        {
            break;
        }
    }
    let folds = client
        .request(
            2,
            "textDocument/foldingRange",
            json!({"textDocument": {"uri": uri}}),
        )
        .await;
    release.send(()).unwrap();
    holder.join().unwrap().unwrap();
    assert!(
        folds["result"].as_array().is_some_and(|f| !f.is_empty()),
        "{folds}"
    );
    let id = 3;
    let response = client.request(id, "shutdown", Value::Null).await;
    assert!(response.get("error").is_none(), "{response}");
    client.notify("exit", Value::Null).await;
    assert_eq!(server.await.unwrap(), 0);
}

/// REQ-9930: semantic tokens answer a delta for a Kotlin edit.
#[tokio::test]
async fn kotlin_semantic_tokens_answer_a_delta() {
    let text = "class A { val one = 1 }\n";
    let (mut client, _workspace, uris) = session_on(&[("A.kt", text)], json!({})).await;
    let document = json!({"uri": uris[0]});
    let full = client
        .request(
            2,
            "textDocument/semanticTokens/full",
            json!({"textDocument": document}),
        )
        .await;
    assert!(
        full["result"]["data"]
            .as_array()
            .is_some_and(|d| !d.is_empty() && d.len() % 5 == 0),
        "{full}"
    );
    let id = full["result"]["resultId"].clone();
    let end = position(text, " }");
    client
        .notify(
            "textDocument/didChange",
            json!({
                "textDocument": {"uri": uris[0], "version": 2},
                "contentChanges": [{"range": {"start": end, "end": end}, "text": " val two = 2"}]
            }),
        )
        .await;
    let delta = client
        .request(
            3,
            "textDocument/semanticTokens/full/delta",
            json!({"textDocument": document, "previousResultId": id}),
        )
        .await;
    let edits = delta["result"]["edits"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(edits.len(), 1, "{delta}");
    assert_eq!(edits[0]["deleteCount"], json!(0), "{delta}");
    assert!(
        edits[0]["data"]
            .as_array()
            .is_some_and(|d| !d.is_empty() && d.len() % 5 == 0),
        "{delta}"
    );
    let updated = client
        .request(
            4,
            "textDocument/semanticTokens/full",
            json!({"textDocument": document}),
        )
        .await;
    assert_semantic_delta(&full["result"], &delta["result"], &updated["result"]);
}

/// REQ-9930: renaming a Kotlin class edits every file and moves the
/// class's file.
#[tokio::test]
async fn kotlin_rename_edits_every_file_and_moves_the_class_file() {
    let a_text = "class A { val field: B? = null }\n";
    let capabilities = json!({"workspace": {"workspaceEdit": {"documentChanges": true, "resourceOperations": ["rename"]}}});
    let (mut client, _workspace, uris) =
        session_on(&[("A.kt", a_text), ("B.kt", "class B\n")], capabilities).await;
    let renamed = client
        .request(
            2,
            "textDocument/rename",
            json!({"textDocument": {"uri": uris[0]}, "position": position(a_text, "B?"), "newName": "Bee"}),
        )
        .await;
    let changes = renamed["result"]["documentChanges"]
        .as_array()
        .cloned()
        .unwrap_or_else(|| panic!("{renamed}"));
    let edit_of = |uri: &str| {
        changes
            .iter()
            .find(|c| c["textDocument"]["uri"] == json!(uri))
            .cloned()
    };
    let in_a = edit_of(&uris[0]).unwrap_or_else(|| panic!("{renamed}"));
    assert_eq!(in_a["edits"][0]["newText"], json!("Bee"));
    assert!(edit_of(&uris[1]).is_some(), "{renamed}");
    let moved = changes.iter().find(|c| c["kind"] == json!("rename"));
    assert_eq!(
        moved.map(|m| m["newUri"].clone()),
        Some(json!(uris[1].replace("B.kt", "Bee.kt"))),
        "{renamed}"
    );
}

/// REQ-1440: the LSP rename request uses the workspace's rename settings.
#[tokio::test]
async fn java_rename_uses_workspace_rename_options() {
    let java = "class Box { int count; int getCount() { return count; } String text = \"count\"; /* count */ }";
    let config =
        "[refactor.rename]\nrename_accessors = false\nrename_in_strings_and_comments = true\n";
    let (mut client, _workspace, uris) =
        session_on(&[("Box.java", java), (".vlie.toml", config)], json!({})).await;
    let renamed = client.request(2, "textDocument/rename", json!({
        "textDocument": {"uri": uris[0]}, "position": position(java, "count"), "newName": "total"
    })).await;
    assert_eq!(
        new_texts(&renamed["result"], &uris[0]),
        ["total", "total", "total", "total"],
        "{renamed}"
    );
}

/// The edits `edit` makes to the document `uri`, as `(newText)` in order.
fn new_texts(edit: &Value, uri: &str) -> Vec<String> {
    let in_changes = edit["changes"][uri].as_array().cloned();
    let in_documents = edit["documentChanges"].as_array().and_then(|changes| {
        changes
            .iter()
            .find(|c| c["textDocument"]["uri"] == json!(uri))
            .and_then(|c| c["edits"].as_array().cloned())
    });
    in_changes
        .or(in_documents)
        .unwrap_or_default()
        .iter()
        .filter_map(|e| e["newText"].as_str().map(str::to_owned))
        .collect()
}

/// REQ-9865, REQ-9866: renaming a Java file renames its class, and moving
/// a Kotlin directory changes its files' package and the imports of them.
#[tokio::test]
async fn will_rename_files_renames_the_type_and_moves_the_package() {
    let java = [
        ("p/A.java", "package p;\n\npublic class A {}\n"),
        ("p/U.java", "package p;\n\nclass U { A a; }\n"),
    ];
    let (mut client, workspace, uris) = session_on(&java, json!({})).await;
    let new_uri = uris[0].replace("A.java", "Bee.java");
    let edit = client
        .request(
            2,
            "workspace/willRenameFiles",
            json!({"files": [{"oldUri": uris[0], "newUri": new_uri}]}),
        )
        .await;
    assert_eq!(new_texts(&edit["result"], &uris[0]), ["Bee"], "{edit}");
    assert_eq!(new_texts(&edit["result"], &uris[1]), ["Bee"], "{edit}");
    let renamed = edit["result"]["documentChanges"]
        .as_array()
        .is_some_and(|c| c.iter().any(|c| c["kind"] == "rename"));
    assert!(!renamed, "the editor moves the file: {edit}");
    drop(workspace);

    let kotlin = [
        ("p/A.kt", "package p\n\nclass A\n"),
        (
            "q/User.kt",
            "package q\n\nimport p.A\n\nclass User(val a: A)\n",
        ),
    ];
    let (mut client, workspace, uris) = session_on(&kotlin, json!({})).await;
    let old_dir = vlie_lsp::uri::from_path(&workspace.path().join("p")).0;
    let new_dir = vlie_lsp::uri::from_path(&workspace.path().join("r")).0;
    let edit = client
        .request(
            2,
            "workspace/willRenameFiles",
            json!({"files": [{"oldUri": old_dir, "newUri": new_dir}]}),
        )
        .await;
    assert_eq!(new_texts(&edit["result"], &uris[0]), ["r"], "{edit}");
    let user = new_texts(&edit["result"], &uris[1]).concat();
    assert!(user.contains("import r.A"), "{edit}");
}

/// REQ-3313: the imports a move rewrites in a file follow the layout that
/// file's nearest `.vlie.toml` sets, so two files that import the moved type
/// get their blocks in two orders.
#[tokio::test]
async fn will_rename_files_orders_each_files_imports_by_its_own_layout() {
    let user = "package x;\n\nimport p.A;\n\nimport static s.S.s;\n\nclass U { A a; }\n";
    let files = [
        ("p/A.java", "package p;\n\npublic class A {}\n"),
        ("x/U.java", user),
        (
            "x/.vlie.toml",
            "[daemon]\nenabled = false\n[format.java]\nstatic_imports = \"first\"\n",
        ),
        ("y/U.java", &user.replace("package x", "package y")),
    ];
    let (mut client, workspace, uris) = session_on(&files, json!({})).await;
    let old_dir = vlie_lsp::uri::from_path(&workspace.path().join("p")).0;
    let new_dir = vlie_lsp::uri::from_path(&workspace.path().join("r")).0;
    let edit = client
        .request(
            2,
            "workspace/willRenameFiles",
            json!({"files": [{"oldUri": old_dir, "newUri": new_dir}]}),
        )
        .await;
    let ordered = |uri: &str| new_texts(&edit["result"], uri).concat();
    let first = ordered(&uris[1]);
    assert!(
        first.contains("import static s.S.s;\n\nimport r.A;"),
        "{edit}"
    );
    let default = ordered(&uris[3]);
    assert!(
        default.contains("import r.A;\n\nimport static s.S.s;"),
        "{edit}"
    );
    await_daemon_notices(&mut client, 1).await;
}

/// REQ-3313, REQ-9930: the Kotlin counterpart, where the layout places
/// aliased imports.
#[tokio::test]
async fn will_rename_files_orders_each_kotlin_files_imports_by_its_own_layout() {
    let user = "package x\n\nimport b.B as C\nimport p.A\n\nclass U(val a: A, val c: C)\n";
    let files = [
        ("p/A.kt", "package p\n\nclass A\n"),
        ("x/U.kt", user),
        (
            "x/.vlie.toml",
            "[daemon]\nenabled = false\n[format.kotlin]\nalias_imports = \"last\"\n",
        ),
        ("y/U.kt", &user.replace("package x", "package y")),
        ("b/B.kt", "package b\n\nclass B\n"),
    ];
    let (mut client, workspace, uris) = session_on(&files, json!({})).await;
    let old_dir = vlie_lsp::uri::from_path(&workspace.path().join("p")).0;
    let new_dir = vlie_lsp::uri::from_path(&workspace.path().join("r")).0;
    let edit = client
        .request(
            2,
            "workspace/willRenameFiles",
            json!({"files": [{"oldUri": old_dir, "newUri": new_dir}]}),
        )
        .await;
    let ordered = |uri: &str| new_texts(&edit["result"], uri).concat();
    let first = ordered(&uris[1]);
    assert!(first.contains("import r.A\n\nimport b.B as C"), "{edit}");
    let default = ordered(&uris[3]);
    assert!(default.contains("import b.B as C\nimport r.A"), "{edit}");
    await_daemon_notices(&mut client, 1).await;
}

/// Restart the session's server and hold the new index's progress token
/// before the scan begins. The caller decides when the scan may proceed.
async fn hold_reload(client: &mut TestClient) -> Value {
    let create = "window/workDoneProgress/create";
    // The first indexing's token, answered already, is no token to hold.
    client.skipped.retain(|m| m["method"] != create);
    client.withheld.push(create.to_owned());
    let restarted = client
        .request(
            2,
            "workspace/executeCommand",
            json!({"command": "vlie.restart"}),
        )
        .await;
    assert!(restarted.get("error").is_none(), "{restarted}");
    client.server_request(create).await
}

/// Send a rename while the rebuilt index is held back.
async fn rename_during_a_reload(client: &mut TestClient, params: Value) -> Value {
    let token = hold_reload(client).await;
    client.send(
        &json!({"jsonrpc": "2.0", "id": 3, "method": "workspace/willRenameFiles", "params": params}),
    );
    client.answer(&token, &Value::Null);
    client.response(3).await
}

/// REQ-9865, REQ-9866: a rename asked while a reload indexes the workspace
/// again, which gives every file a new id, waits for the rebuilt index and
/// answers the edit it gives, never the empty edit of the unindexed
/// workspace or one that names another file by an old id.
#[tokio::test]
async fn will_rename_files_during_a_reload_answers_on_the_rebuilt_workspace() {
    let progress = json!({"window": {"workDoneProgress": true}});
    let java = [
        ("p/A.java", "package p;\n\npublic class A {}\n"),
        ("p/U.java", "package p;\n\nclass U { A a; }\n"),
    ];
    let (mut client, workspace, uris) = session_on(&java, progress.clone()).await;
    let new_uri = uris[0].replace("A.java", "Bee.java");
    let params = json!({"files": [{"oldUri": uris[0], "newUri": new_uri}]});
    let edit = rename_during_a_reload(&mut client, params).await;
    assert_eq!(new_texts(&edit["result"], &uris[0]), ["Bee"], "{edit}");
    assert_eq!(new_texts(&edit["result"], &uris[1]), ["Bee"], "{edit}");
    drop(workspace);

    let kotlin = [
        ("p/A.kt", "package p\n\nclass A\n"),
        (
            "q/User.kt",
            "package q\n\nimport p.A\n\nclass User(val a: A)\n",
        ),
    ];
    let (mut client, workspace, uris) = session_on(&kotlin, progress).await;
    let old_dir = vlie_lsp::uri::from_path(&workspace.path().join("p")).0;
    let new_dir = vlie_lsp::uri::from_path(&workspace.path().join("r")).0;
    let params = json!({"files": [{"oldUri": old_dir, "newUri": new_dir}]});
    let edit = rename_during_a_reload(&mut client, params).await;
    assert_eq!(new_texts(&edit["result"], &uris[0]), ["r"], "{edit}");
    let user = new_texts(&edit["result"], &uris[1]).concat();
    assert!(user.contains("import r.A"), "{edit}");
}

/// REQ-9865, REQ-9866: cancelling a reload's indexing scan fails waiting
/// `workspace/willRenameFiles` requests explicitly instead of running them
/// against the empty database and returning a silent `null` edit for a closed
/// file.
#[tokio::test]
async fn will_rename_files_fails_when_reload_indexing_is_cancelled() {
    let progress = json!({"window": {"workDoneProgress": true}});
    // Open `U.java` first so `A.java` stays closed in the workspace.
    let java = [
        ("p/U.java", "package p;\n\nclass U { A a; }\n"),
        ("p/A.java", "package p;\n\npublic class A {}\n"),
    ];
    let (mut client, _workspace, uris) = session_on(&java, progress).await;
    let create = "window/workDoneProgress/create";
    client.skipped.retain(|m| m["method"] != create);
    client.withheld.push(create.to_owned());

    let restarted = client
        .request(
            2,
            "workspace/executeCommand",
            json!({"command": "vlie.restart"}),
        )
        .await;
    assert!(restarted.get("error").is_none(), "{restarted}");

    let token = client.server_request(create).await;
    let new_uri = uris[1].replace("A.java", "Bee.java");
    let params = json!({"files": [{"oldUri": uris[1], "newUri": new_uri}]});
    client.send(&json!({
        "jsonrpc": "2.0", "id": 3, "method": "workspace/willRenameFiles", "params": params
    }));
    // Cancel the reload scan before releasing its progress token so the scan
    // ends as `Cancelled` without installing an index.
    client
        .notify(
            "window/workDoneProgress/cancel",
            json!({"token": token["params"]["token"]}),
        )
        .await;
    client.answer(&token, &Value::Null);

    let failed = client.response(3).await;
    assert!(
        failed.get("result").is_none(),
        "cancelled reload must not return a silent null edit: {failed}"
    );
    assert_eq!(failed["error"]["code"], -32803, "{failed}");
}

/// REQ-9817: references asked for a closed file during reload wait for the
/// new file table and index, or report its cancellation explicitly.
#[tokio::test]
async fn references_during_reload_wait_for_the_rebuilt_index() {
    let files = [
        ("Anchor.java", "class Anchor {}"),
        ("Target.java", "class Target {}"),
        ("User.java", "class User { Target a; }"),
    ];
    for cancelled in [false, true] {
        let (mut client, workspace, uris) =
            session_on(&files, json!({"window": {"workDoneProgress": true}})).await;
        let token = hold_reload(&mut client).await;
        // This closed file changes before the withheld reload scan reads it.
        std::fs::write(
            workspace.path().join("User.java"),
            "class User { Target a; Target b; }",
        )
        .unwrap();
        client.send(
            &json!({"jsonrpc": "2.0", "id": 3, "method": "textDocument/references", "params": {
                "textDocument": {"uri": uris[1]}, "position": position(files[1].1, "Target"),
                "context": {"includeDeclaration": false}
            }}),
        );
        if cancelled {
            client
                .notify(
                    "window/workDoneProgress/cancel",
                    json!({"token": token["params"]["token"]}),
                )
                .await;
        }
        client.answer(&token, &Value::Null);
        // A raw request, rather than TestClient::request's client-driven retry.
        let answer = client.response(3).await;
        if cancelled {
            assert!(answer.get("result").is_none(), "{answer}");
            assert_eq!(answer["error"]["code"], -32803, "{answer}");
        } else {
            assert_eq!(
                answer["result"],
                json!([
                    {"uri": uris[2], "range": {"start": {"line": 0, "character": 13}, "end": {"line": 0, "character": 19}}},
                    {"uri": uris[2], "range": {"start": {"line": 0, "character": 23}, "end": {"line": 0, "character": 29}}}
                ]),
                "{answer}"
            );
        }
    }
}

/// REQ-1299: `$/cancelRequest` for a request still waiting on the main
/// loop for its snapshot, a rename waiting for the workspace index the
/// client holds back, drops it through the whole layer stack and answers
/// `RequestCancelled`; its turn, when the index lands, takes no snapshot,
/// and the server goes on answering.
#[tokio::test]
async fn a_request_cancelled_while_it_waits_for_its_snapshot_answers_request_cancelled() {
    let workspace = tempfile::tempdir().unwrap();
    let files = [
        ("p/A.java", "package p;\n\npublic class A {}\n"),
        ("p/U.java", "package p;\n\nclass U { A a; }\n"),
    ];
    let mut uris = Vec::new();
    for (path, text) in files {
        let path = workspace.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        uris.push(vlie_lsp::uri::from_path(&path).0);
    }
    let root = vlie_lsp::uri::from_path(workspace.path());
    let (mut client, _server) = start();
    client
        .withheld
        .push("window/workDoneProgress/create".to_owned());
    // An explicit trace keeps the client from waiting for the index.
    client
        .request(
            1,
            "initialize",
            json!({
                "processId": null, "rootUri": root.0, "trace": "messages",
                "capabilities": {"window": {"workDoneProgress": true}}
            }),
        )
        .await;
    client.notify("initialized", json!({})).await;
    let token = client
        .server_request("window/workDoneProgress/create")
        .await;
    let new_uri = uris[0].replace("A.java", "Bee.java");
    let params = json!({"files": [{"oldUri": uris[0], "newUri": new_uri}]});
    client.send(
        &json!({"jsonrpc": "2.0", "id": 2, "method": "workspace/willRenameFiles", "params": params}),
    );
    client.send(&json!({"jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": 2}}));
    let cancelled = client.response(2).await;
    assert_eq!(cancelled["error"]["code"], -32800, "{cancelled}");

    client.answer(&token, &Value::Null);
    client.indexed().await;
    let edit = client.request(3, "workspace/willRenameFiles", params).await;
    assert_eq!(new_texts(&edit["result"], &uris[0]), ["Bee"], "{edit}");
    assert!(
        !client
            .skipped
            .iter()
            .any(|m| m["id"] == 2 && m.get("method").is_none()),
        "the cancelled request answered twice"
    );
}

/// REQ-9889: a file nested deeper than the recursion budget gets its
/// answers and leaves the server running, in Java and Kotlin, because the
/// server's threads have the analysis stack the budget is sized against.
#[tokio::test]
async fn a_deeply_nested_file_leaves_the_server_running() {
    let depth = 6_000;
    let java = format!(
        "class Deep {{ int x = {}1{}; }}\n",
        "(".repeat(depth),
        ")".repeat(depth)
    );
    let kotlin = format!("val x = {}1{}\n", "(".repeat(depth), ")".repeat(depth));
    for (name, text) in [("Deep.java", java), ("Deep.kt", kotlin)] {
        let (mut client, _workspace, uris) = session_on(&[(name, &text)], json!({})).await;
        let symbols = client
            .request(
                2,
                "textDocument/documentSymbol",
                json!({"textDocument": {"uri": uris[0]}}),
            )
            .await;
        assert!(symbols.get("result").is_some(), "{name}: {symbols}");
        let diagnostics = client
            .request(
                3,
                "textDocument/diagnostic",
                json!({"textDocument": {"uri": uris[0]}}),
            )
            .await;
        assert!(diagnostics.get("result").is_some(), "{name}: {diagnostics}");
        let alive = client
            .request(4, "workspace/symbol", json!({"query": "Deep"}))
            .await;
        assert!(alive.get("result").is_some(), "{name}: {alive}");
    }
}

/// A static client gets syntax answers at once, while document symbols
/// and inferred locals wait for their own stages. Cached actions are inert
/// until semantic analysis is ready (REQ-8807, REQ-1227, REQ-9894).
///
/// Indexing starts once the client answers the server's request for a
/// progress token, so the client holds that answer back until the syntax
/// request is answered: the workspace is unindexed throughout, whatever the
/// machine's speed or load.
#[tokio::test]
async fn static_requests_degrade_before_the_workspace_is_indexed() {
    use vlie_ide_edit::code_action_api::CodeActionData;
    use vlie_lsp::resolve::{ResolveData, ResolveItem};

    for (name, text, language) in [
        (
            "Open.java",
            "class Open {\n    void f() { var value = 1; }\n}\n",
            "java",
        ),
        (
            "Open.kt",
            "class Open {\n    fun f() { val value = 1 }\n}\n",
            "kotlin",
        ),
    ] {
        let workspace = tempfile::tempdir().unwrap();
        let open = workspace.path().join(name);
        std::fs::write(&open, text).unwrap();
        let uri = vlie_lsp::uri::from_path(&open).0;
        let root = vlie_lsp::uri::from_path(workspace.path());
        let (mut client, _server) = start();
        client
            .withheld
            .push("window/workDoneProgress/create".to_owned());
        // An explicit trace keeps the client from waiting for the index.
        let initialized = client
            .request(
                1,
                "initialize",
                json!({
                    "processId": null, "rootUri": root.0, "trace": "messages",
                    "capabilities": {
                        "window": {"workDoneProgress": true},
                        "workspace": {"applyEdit": true},
                        "textDocument": {"codeAction": serde_json::from_str::<Value>(RESOLVING).unwrap()}
                    }
                }),
            )
            .await;
        let caps = &initialized["result"]["capabilities"];
        for provider in [
            "documentSymbolProvider",
            "hoverProvider",
            "referencesProvider",
            "signatureHelpProvider",
            "completionProvider",
        ] {
            assert!(!caps[provider].is_null(), "{provider}: {caps}");
        }
        client.notify("initialized", json!({})).await;
        let token = client
            .server_request("window/workDoneProgress/create")
            .await;
        client
            .notify(
                "textDocument/didOpen",
                json!({"textDocument": {"uri": uri, "languageId": language, "version": 1, "text": text}}),
            )
            .await;
        // A `Lexical` request answers from the document's own tree.
        let folding = client
            .request(
                11,
                "textDocument/foldingRange",
                json!({"textDocument": {"uri": uri}}),
            )
            .await;
        assert!(
            folding["result"].as_array().is_some_and(|f| !f.is_empty()),
            "{name}: {folding}"
        );
        let symbols = client
            .request(
                2,
                "textDocument/documentSymbol",
                json!({"textDocument": {"uri": uri}}),
            )
            .await;
        assert_eq!(symbols.get("result"), Some(&Value::Null), "{symbols}");
        let at = |name: &str| {
            let prefix = &text[..text.find(name).unwrap()];
            json!({"textDocument": {"uri": uri}, "position": {
                "line": prefix.matches('\n').count(),
                "character": prefix.rsplit('\n').next().unwrap().len()
            }})
        };
        let hover = client.request(3, "textDocument/hover", at("value")).await;
        assert_eq!(hover.get("result"), Some(&Value::Null), "{hover}");
        let mut refs = at("Open");
        refs["context"] = json!({"includeDeclaration": true});
        client.send(&json!({"jsonrpc": "2.0", "id": 4, "method": "textDocument/references", "params": refs}));
        let header = client.request(5, "textDocument/hover", at("Open")).await;
        assert!(
            header["result"]["contents"]
                .to_string()
                .contains("class Open"),
            "{header}"
        );
        // A cached action still names the open file while semantics are unavailable.
        let title = "Import 'p.Helper'";
        let data = ResolveData::new(
            &vlie_lsp::uri::from_path(&open),
            &vlie_core::ContentHash::of(text),
            ResolveItem::Action {
                title: title.to_owned(),
                code_action: CodeActionData::AddImport {
                    fqn: "p.Helper".into(),
                },
                anchor: None,
            },
        );
        let mut action = json!({"title": title, "kind": "quickfix", "data": data});
        let resolved = client
            .request(6, "codeAction/resolve", action.clone())
            .await;
        let applied = client
            .request(
                7,
                "workspace/executeCommand",
                json!({"command": "vlie.applyCodeAction", "arguments": [data]}),
            )
            .await;
        assert_eq!(resolved.get("result"), Some(&action), "{resolved}");
        assert_eq!(applied.get("result"), Some(&Value::Null), "{applied}");
        assert!(
            client
                .skipped
                .iter()
                .all(|m| m["method"] != "workspace/applyEdit")
        );

        // The held-back answer starts the indexing the request didn't wait
        // for.
        assert!(
            client
                .skipped
                .iter()
                .all(|message| message.get("method").is_some() || message["id"] != 4),
            "references must wait for the full index"
        );
        client.answer(&token, &Value::Null);
        client.indexed().await;
        let refs = client.response(4).await;
        assert_eq!(refs["result"].as_array().map(Vec::len), Some(1), "{refs}");
        let symbols = client
            .request(
                8,
                "textDocument/documentSymbol",
                json!({"textDocument":{"uri":uri}}),
            )
            .await;
        assert!(
            symbols["result"].as_array().is_some_and(|s| !s.is_empty()),
            "{symbols}"
        );

        // Once ready, the same requests still reject a genuinely missing file.
        let missing = workspace.path().join("missing").join(name);
        action["data"]["uri"] = json!(vlie_lsp::uri::from_path(&missing).0);
        let command = json!({"command": "vlie.applyCodeAction", "arguments": [action["data"]]});
        let resolved = client.request(9, "codeAction/resolve", action).await;
        assert_eq!(resolved["error"]["code"], -32602, "{resolved}");
        let applied = client
            .request(10, "workspace/executeCommand", command)
            .await;
        assert_eq!(applied["error"]["code"], -32602, "{applied}");
    }
}

/// Give `workspace` a project model with Java sources under `java`, Kotlin
/// ones under `kotlin`, and one dependency that is a FIFO: the classpath
/// scan blocks reading it until [`release_classpath`] writes, so the server
/// stays at `FullyParsed` however fast the machine is. Returns the FIFO.
#[cfg(unix)]
fn hold_classpath(workspace: &std::path::Path) -> std::path::PathBuf {
    let held = workspace.join("held.jar");
    let made = std::process::Command::new("mkfifo")
        .arg(&held)
        .status()
        .unwrap();
    assert!(made.success());
    let model = json!({"version": 2,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "modules": [{
        "id": ":app", "path": ".",
        "source_roots": [
            {"path": "java", "kind": "source", "language": "java"},
            {"path": "kotlin", "kind": "source", "language": "kotlin"}
        ],
        "dependencies": [{
            "id": "g:held:1", "group": "g", "artifact": "held", "version": "1",
            "path": held.to_string_lossy()
        }]
    }]});
    std::fs::create_dir_all(workspace.join(".vlie")).unwrap();
    std::fs::write(workspace.join(".vlie/project.json"), model.to_string()).unwrap();
    held
}

/// End the classpath scan's read of the dependency `held`, by writing
/// nothing and closing. Opening the FIFO to write returns once the scan
/// reads it, and an empty file then takes its place before the scan's read
/// ends, so the analysis that opens the dependency again doesn't block on a
/// FIFO nobody writes.
#[cfg(unix)]
async fn release_classpath(held: std::path::PathBuf) {
    tokio::task::spawn_blocking(move || {
        let writer = std::fs::OpenOptions::new().write(true).open(&held).unwrap();
        let empty = held.with_extension("empty");
        std::fs::write(&empty, "").unwrap();
        std::fs::rename(&empty, &held).unwrap();
        drop(writer);
    })
    .await
    .unwrap();
}

/// At `FullyParsed` the classpath isn't loaded yet, so a pulled report
/// holds no missing-target finding for a valid JDK or Kotlin stdlib import,
/// while an import error the sources prove is reported (REQ-1270).
#[cfg(unix)]
#[tokio::test]
async fn fully_parsed_reports_hold_back_classpath_imports() {
    let workspace = tempfile::tempdir().unwrap();
    let held = hold_classpath(workspace.path());
    let write = |relative: &str, text: &str| {
        let path = workspace.path().join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        vlie_lsp::uri::from_path(&path).0
    };
    write(
        "java/p/Service.java",
        "package p;\npublic class Service {}\n",
    );
    write(
        "java/q/Service.java",
        "package q;\npublic class Service {}\n",
    );
    let java_text = "import java.util.List;\n\
                     import java.util.*;\n\
                     import static java.util.Collections.emptyList;\n\
                     import p.Service;\n\
                     import q.Service;\n\
                     class App {}\n";
    let kotlin_text = "import kotlin.math.max\nimport java.util.UUID\n\nfun f() = max(1, 2)\n";
    let java = write("java/App.java", java_text);
    let kotlin = write("kotlin/main.kt", kotlin_text);
    let root = vlie_lsp::uri::from_path(workspace.path());
    let (mut client, _server) = start();
    // An explicit trace keeps the client from waiting for the index.
    client
        .request(
            1,
            "initialize",
            json!({
                "processId": null, "rootUri": root.0, "trace": "messages",
                "capabilities": {"textDocument": {"diagnostic": {}}}
            }),
        )
        .await;
    client.notify("initialized", json!({})).await;
    for (uri, language, text) in [(&java, "java", java_text), (&kotlin, "kotlin", kotlin_text)] {
        client
            .notify(
                "textDocument/didOpen",
                json!({"textDocument": {"uri": uri, "languageId": language, "version": 1, "text": text}}),
            )
            .await;
    }
    let mut id = 2;
    let wait_until = deadline();
    loop {
        id += 1;
        let metrics = client.request(id, "vlie/metrics", Value::Null).await;
        match metrics["result"]["availability"].as_str() {
            Some("FullyParsed") => break,
            Some("FullSemantic") => panic!("the held classpath loaded: {metrics}"),
            _ => {}
        }
        assert!(Instant::now() < wait_until, "{metrics}");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    for (uri, expected) in [(&java, &["J03003"][..]), (&kotlin, &[])] {
        id += 1;
        let report = client
            .request(
                id,
                "textDocument/diagnostic",
                json!({"textDocument": {"uri": uri}}),
            )
            .await;
        let codes: Vec<_> = report["result"]["items"]
            .as_array()
            .unwrap_or_else(|| panic!("{report}"))
            .iter()
            .map(|d| d["code"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(codes, expected, "{uri}: {report}");
    }
    release_classpath(held).await;
    client.indexed().await;
    id += 1;
    let metrics = client.request(id, "vlie/metrics", Value::Null).await;
    assert_eq!(
        metrics["result"]["availability"], "FullSemantic",
        "{metrics}"
    );
}

/// A push client gets no semantic finding before `FullSemantic`: the
/// classes a file declares aren't resolvable until the index and classpath
/// load, so a type stage run earlier would report them as unresolved. Java
/// and Kotlin get their type errors once the level is reached.
#[cfg(unix)]
#[tokio::test]
async fn pushed_diagnostics_hold_back_semantic_stages_until_full_semantics() {
    let workspace = tempfile::tempdir().unwrap();
    let held = hold_classpath(workspace.path());
    let documents = [
        (
            "java/App.java",
            "java",
            "class App {\n    App f() { return new Other(); }\n}\nclass Other {}\n",
            "J08001",
        ),
        (
            "kotlin/Main.kt",
            "kotlin",
            "class A\nclass B\nfun main() {\n    val n: A = B()\n}\n",
            "K08001",
        ),
    ]
    .map(|(relative, language, text, code)| {
        let path = workspace.path().join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        (vlie_lsp::uri::from_path(&path).0, language, text, code)
    });
    let root = vlie_lsp::uri::from_path(workspace.path());
    let (mut client, _server) = start();
    // An explicit trace keeps the client from waiting for the index.
    client
        .request(
            1,
            "initialize",
            json!({"processId": null, "rootUri": root.0, "trace": "messages", "capabilities": {}}),
        )
        .await;
    client.notify("initialized", json!({})).await;
    reach_level(&mut client, 1, "FullyParsed").await;
    for (uri, language, text, _) in &documents {
        client
            .notify(
                "textDocument/didOpen",
                json!({"textDocument": {"uri": uri, "languageId": language, "version": 1, "text": text}}),
            )
            .await;
    }
    let mut early = std::collections::BTreeMap::new();
    while early.len() < documents.len() {
        let published = client.notification("textDocument/publishDiagnostics").await;
        let uri = published["params"]["uri"].as_str().unwrap().to_owned();
        early.insert(uri, published["params"]["diagnostics"].clone());
    }
    for (uri, diagnostics) in &early {
        assert_eq!(diagnostics, &json!([]), "{uri} at FullyParsed");
    }
    release_classpath(held).await;
    let mut waiting: Vec<_> = documents
        .iter()
        .map(|(uri, _, _, code)| (uri, *code))
        .collect();
    while !waiting.is_empty() {
        let published = client.notification("textDocument/publishDiagnostics").await;
        let codes: Vec<_> = published["params"]["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["code"].as_str().unwrap().to_owned())
            .collect();
        waiting
            .retain(|(uri, code)| published["params"]["uri"] != uri.as_str() || codes != [*code]);
    }
}

/// Wait until the server reports `level`, asking with request ids from
/// `id` on; returns the next free id.
#[cfg(unix)]
async fn reach_level(client: &mut TestClient, mut id: i64, level: &str) -> i64 {
    let wait_until = deadline();
    loop {
        id += 1;
        let metrics = client.request(id, "vlie/metrics", Value::Null).await;
        if metrics["result"]["availability"] == level {
            return id + 1;
        }
        assert!(Instant::now() < wait_until, "{metrics}");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

/// REQ-9865, REQ-9866: a file rename or a package move during the
/// classpath load waits for `FullSemantic` and then answers its edit, since
/// the client applies the edit once, as the file moves, and an empty answer
/// would leave the type and the package behind, in Java and Kotlin.
#[cfg(unix)]
#[tokio::test]
async fn a_file_move_before_full_semantics_waits_for_its_edit() {
    let workspace = tempfile::tempdir().unwrap();
    let held = hold_classpath(workspace.path());
    let write = |relative: &str, text: &str| {
        let path = workspace.path().join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        vlie_lsp::uri::from_path(&path).0
    };
    let a = write("java/p/A.java", "package p;\n\npublic class A {}\n");
    let user = write("java/p/U.java", "package p;\n\nclass U { A a; }\n");
    let kotlin = write("kotlin/k/K.kt", "package k\n\nclass K\n");
    let kotlin_user = write(
        "kotlin/q/User.kt",
        "package q\n\nimport k.K\n\nclass User(val k: K)\n",
    );
    let root = vlie_lsp::uri::from_path(workspace.path());
    let (mut client, _server) = start();
    // An explicit trace keeps the client from waiting for the index.
    client
        .request(
            1,
            "initialize",
            json!({"processId": null, "rootUri": root.0, "trace": "messages", "capabilities": {}}),
        )
        .await;
    client.notify("initialized", json!({})).await;
    let id = reach_level(&mut client, 1, "FullyParsed").await;
    let old_dir = vlie_lsp::uri::from_path(&workspace.path().join("kotlin/k")).0;
    let new_dir = vlie_lsp::uri::from_path(&workspace.path().join("kotlin/r")).0;
    let moves = [
        json!({"files": [{"oldUri": a, "newUri": a.replace("A.java", "Bee.java")}]}),
        json!({"files": [{"oldUri": old_dir, "newUri": new_dir}]}),
    ];
    for (offset, params) in moves.iter().enumerate() {
        client.send(&json!({
            "jsonrpc": "2.0", "id": id + offset as i64,
            "method": "workspace/willRenameFiles", "params": params
        }));
    }
    // A request after the moves is answered while they wait.
    reach_level(&mut client, id + 2, "FullyParsed").await;
    let answered = |m: &Value| {
        m.get("method").is_none() && m["id"].as_i64().is_some_and(|n| (id..id + 2).contains(&n))
    };
    assert!(!client.skipped.iter().any(answered), "{:?}", client.skipped);
    release_classpath(held).await;
    let mut edits = [Value::Null, Value::Null];
    let wait_until = deadline();
    while edits.iter().any(Value::is_null) {
        let message = client.receive_by(wait_until, "the moves' edits").await;
        match message["id"].as_i64() {
            Some(n) if message.get("method").is_none() && (id..id + 2).contains(&n) => {
                edits[(n - id) as usize] = message["result"].clone();
            }
            _ => client.skipped.push(message),
        }
    }
    assert_eq!(new_texts(&edits[0], &a), ["Bee"], "{}", edits[0]);
    assert_eq!(new_texts(&edits[0], &user), ["Bee"], "{}", edits[0]);
    assert_eq!(new_texts(&edits[1], &kotlin), ["r"], "{}", edits[1]);
    let imports = new_texts(&edits[1], &kotlin_user).concat();
    assert!(imports.contains("import r.K"), "{}", edits[1]);
}

/// REQ-1012, REQ-1383, REQ-9857: folding and formatting requests succeed
/// at `Lexical` and return folds and edits once the documents are open.
/// Semantic tokens register at `OpenFilesParsed` and refresh alongside
/// pulled diagnostics as each stage adds detail in Java and Kotlin.
///
/// The client holds back its answer to the progress token, so the server
/// stays at `OpenFilesParsed` until the test answers, and the held
/// classpath keeps it at `FullyParsed` until the test releases it.
#[cfg(unix)]
#[tokio::test]
async fn each_availability_level_refreshes_tokens_and_pulled_diagnostics() {
    let workspace = tempfile::tempdir().unwrap();
    let held = hold_classpath(workspace.path());
    let documents = [
        (
            "java/Box.java",
            "java",
            "class Box{\n    int value;\n    int f() { return value; }\n}\n",
        ),
        (
            "kotlin/Crate.kt",
            "kotlin",
            "class Crate{\n    val value = 1\n    fun f() = value\n}\n",
        ),
    ]
    .map(|(relative, language, text)| {
        let path = workspace.path().join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        (vlie_lsp::uri::from_path(&path).0, language, text)
    });
    let root = vlie_lsp::uri::from_path(workspace.path());
    let (mut client, _server) = start();
    client
        .withheld
        .push("window/workDoneProgress/create".to_owned());
    // An explicit trace keeps the client from waiting for the index.
    let initialized = client
        .request(
            1,
            "initialize",
            json!({
                "processId": null, "rootUri": root.0, "trace": "messages",
                "capabilities": {
                    "window": {"workDoneProgress": true},
                    "textDocument": {
                        "diagnostic": {},
                        "semanticTokens": {
                            "dynamicRegistration": true,
                            "requests": {"full": {"delta": true}, "range": true},
                            "tokenTypes": vlie_ide_semantic_tokens::TOKEN_TYPES,
                            "tokenModifiers": vlie_ide_semantic_tokens::TOKEN_MODIFIERS,
                            "formats": ["relative"]
                        }
                    },
                    "workspace": {
                        "diagnostics": {"refreshSupport": true},
                        "semanticTokens": {"refreshSupport": true}
                    }
                }
            }),
        )
        .await;
    let caps = initialized["result"]["capabilities"]
        .as_object()
        .unwrap_or_else(|| panic!("{initialized}"));
    assert!(
        !caps.contains_key("semanticTokensProvider"),
        "{initialized}"
    );
    assert_eq!(caps["foldingRangeProvider"], true, "{initialized}");
    assert_eq!(caps["documentFormattingProvider"], true, "{initialized}");
    client.notify("initialized", json!({})).await;
    let token = client
        .server_request("window/workDoneProgress/create")
        .await;
    let mut id = 2;
    let metrics = client.request(id, "vlie/metrics", Value::Null).await;
    assert_eq!(metrics["result"]["availability"], "Lexical", "{metrics}");
    let early_requests = |uri: &str| {
        [
            (
                "textDocument/foldingRange",
                json!({"textDocument": {"uri": uri}}),
            ),
            (
                "textDocument/formatting",
                json!({"textDocument": {"uri": uri}, "options": {"tabSize": 4, "insertSpaces": true}}),
            ),
        ]
    };
    let uri = &documents[0].0;
    for (method, params) in early_requests(uri) {
        id += 1;
        let response = client.request(id, method, params).await;
        assert!(response.get("result").is_some(), "{method}: {response}");
    }
    for (uri, language, text) in &documents {
        client
            .notify(
                "textDocument/didOpen",
                json!({"textDocument": {"uri": uri, "languageId": language, "version": 1, "text": text}}),
            )
            .await;
    }
    for (uri, language, _) in &documents {
        for (method, params) in early_requests(uri) {
            id += 1;
            let response = client.request(id, method, params).await;
            assert!(
                response["result"]
                    .as_array()
                    .is_some_and(|items| !items.is_empty()),
                "{language} {method}: {response}"
            );
        }
    }
    let registration = client.server_request("client/registerCapability").await;
    let registrations = registration["params"]["registrations"].as_array().unwrap();
    assert_eq!(registrations.len(), 1, "{registration}");
    assert_eq!(registrations[0]["method"], "textDocument/semanticTokens");
    let options = &registrations[0]["registerOptions"];
    assert_eq!(options["full"]["delta"], true, "{options}");
    assert_eq!(options["range"], true, "{options}");
    let mut held = Some(held);
    // Each document's token count at each level.
    let mut counts = [Vec::new(), Vec::new()];
    for level in ["OpenFilesParsed", "FullyParsed", "FullSemantic"] {
        match level {
            // The held-back answer starts the indexing.
            "FullyParsed" => client.answer(&token, &Value::Null),
            "FullSemantic" => release_classpath(held.take().unwrap()).await,
            _ => {}
        }
        for refresh in [
            "workspace/diagnostic/refresh",
            "workspace/semanticTokens/refresh",
        ] {
            client.server_request(refresh).await;
        }
        id += 1;
        let metrics = client.request(id, "vlie/metrics", Value::Null).await;
        assert_eq!(metrics["result"]["availability"], level, "{metrics}");
        for ((uri, _, _), counts) in documents.iter().zip(&mut counts) {
            id += 1;
            let tokens = client
                .request(
                    id,
                    "textDocument/semanticTokens/full",
                    json!({"textDocument": {"uri": uri}}),
                )
                .await;
            let data = tokens["result"]["data"]
                .as_array()
                .unwrap_or_else(|| panic!("{level} {uri}: {tokens}"));
            counts.push(data.len() / 5);
        }
        // The level's refreshes left one collection window, so none is
        // taken for the next level's.
        let stray: Vec<_> = client
            .skipped
            .drain(..)
            .filter(|m| m.get("id").is_some())
            .filter_map(|m| m["method"].as_str().map(str::to_owned))
            .filter(|method| method.ends_with("/refresh") || method == "client/registerCapability")
            .collect();
        assert!(stray.is_empty(), "{level}: {stray:?}");
    }
    for ((uri, _, _), counts) in documents.iter().zip(&counts) {
        assert!(
            counts[0] > 0 && counts.is_sorted_by(|a, b| a < b),
            "{uri}: {counts:?}"
        );
    }
}

/// A document with a call to a sibling method and a local initialized with
/// a value of another platform type, which only the platform classpath lets
/// inference report, with the call and the code of that report.
const SOLO: [(&str, &str, &str, &str, &str); 2] = [
    (
        "Solo.java",
        "java",
        "class Solo {\n    void f() { String s = 1; g(); }\n    void g() {}\n}\n",
        "g();",
        "J08001",
    ),
    (
        "Solo.kt",
        "kotlin",
        "class Solo {\n    fun f() { val n: Int = \"text\"; g() }\n    fun g() {}\n}\n",
        "g() }",
        "K08001",
    ),
];

/// Whether this machine lacks the platform a `language` document resolves
/// against: the JDK, and for Kotlin its standard library too.
fn lacks_platform(language: &str) -> bool {
    lacks("a JDK", vlie_binary_archives::detect_jdk().path().is_some())
        || (language == "kotlin"
            && lacks(
                "the Kotlin standard library",
                vlie_binary_archives::detect_kotlin_stdlib().is_some(),
            ))
}

/// Assert that the server answers `uri`'s document at `FullSemantic`: its
/// outline, the definition of the sibling call, a rename of the sibling and
/// the published type error, using request ids `id` to `id + 3`.
async fn assert_fully_analyzed(client: &mut TestClient, id: i64, uri: &str, solo: usize) {
    let (_, _, text, call, code) = SOLO[solo];
    let metrics = client.request(id, "vlie/metrics", Value::Null).await;
    assert_eq!(
        metrics["result"]["availability"], "FullSemantic",
        "{metrics}"
    );
    let symbols = client
        .request(
            id + 1,
            "textDocument/documentSymbol",
            json!({"textDocument": {"uri": uri}}),
        )
        .await;
    assert!(
        symbols["result"].as_array().is_some_and(|s| !s.is_empty()),
        "{symbols}"
    );
    let found = client
        .request(
            id + 2,
            "textDocument/definition",
            json!({"textDocument": {"uri": uri}, "position": position(text, call)}),
        )
        .await;
    let link = &found["result"][0];
    assert_eq!(link["targetUri"], json!(uri), "{found}");
    assert_eq!(link["targetSelectionRange"]["start"]["line"], 2, "{found}");
    // The document is in no workspace, yet a rename of the sibling edits
    // its declaration and its call alike (REQ-6047).
    let renamed = client
        .request(
            id + 3,
            "textDocument/rename",
            json!({"textDocument": {"uri": uri}, "position": position(text, call), "newName": "h"}),
        )
        .await;
    assert_eq!(new_texts(&renamed["result"], uri), ["h", "h"], "{renamed}");
    // An earlier level's publish holds no finding of inference.
    let wait_until = deadline();
    loop {
        let published = client
            .notification_by("textDocument/publishDiagnostics", wait_until)
            .await;
        let codes: Vec<&str> = published["params"]["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|d| d["code"].as_str())
            .collect();
        if codes.contains(&code) {
            assert_eq!(published["params"]["uri"], json!(uri), "{published}");
            break;
        }
    }
}

/// REQ-9910, REQ-8807: a session without a workspace root, as an editor
/// opens a single file, indexes too: it reaches `FullSemantic` with the
/// platform classpath alone, so the open document's requests answer and
/// its diagnostics hold what inference finds, in Java and Kotlin.
#[tokio::test]
async fn a_session_without_a_root_reaches_full_semantics() {
    for (solo, (name, language, text, _, _)) in SOLO.into_iter().enumerate() {
        if lacks_platform(language) {
            continue;
        }
        let folder = tempfile::tempdir().unwrap();
        let uri = vlie_lsp::uri::from_path(&folder.path().join(name)).0;
        let (mut client, _server) = start();
        client
            .request(
                1,
                "initialize",
                json!({
                    "processId": null, "rootUri": null, "trace": "messages",
                    "capabilities": {"textDocument": {"definition": {"linkSupport": true}}}
                }),
            )
            .await;
        client.notify("initialized", json!({})).await;
        client
            .notify(
                "textDocument/didOpen",
                json!({"textDocument": {"uri": uri, "languageId": language, "version": 1, "text": text}}),
            )
            .await;
        client.indexed().await;
        assert_fully_analyzed(&mut client, 2, &uri, solo).await;
    }
}

/// REQ-9826, REQ-9910: a client that cancels `Indexing` stops the read of
/// the workspace, whose files the server then doesn't hold, and the server
/// goes on as a session without a root does: it still reaches
/// `FullSemantic` for the open document, in Java and Kotlin.
///
/// The client cancels the progress before it answers the request for its
/// token, so the scan is cancelled before it reads a file, whatever the
/// machine's speed.
#[tokio::test]
async fn cancelled_indexing_still_reaches_full_semantics() {
    for (solo, (name, language, text, _, _)) in SOLO.into_iter().enumerate() {
        if lacks_platform(language) {
            continue;
        }
        let workspace = tempfile::tempdir().unwrap();
        let unread = if language == "java" {
            ("Unread.java", "class Unread {}\n")
        } else {
            ("Unread.kt", "class Unread\n")
        };
        std::fs::write(workspace.path().join(unread.0), unread.1).unwrap();
        std::fs::write(workspace.path().join(name), text).unwrap();
        let uri = vlie_lsp::uri::from_path(&workspace.path().join(name)).0;
        let root = vlie_lsp::uri::from_path(workspace.path());
        let (mut client, _server) = start();
        client
            .withheld
            .push("window/workDoneProgress/create".to_owned());
        client
            .request(
                1,
                "initialize",
                json!({
                    "processId": null, "rootUri": root.0, "trace": "messages",
                    "capabilities": {
                        "window": {"workDoneProgress": true},
                        "textDocument": {"definition": {"linkSupport": true}}
                    }
                }),
            )
            .await;
        client.notify("initialized", json!({})).await;
        let create = client
            .server_request("window/workDoneProgress/create")
            .await;
        let token = create["params"]["token"].clone();
        client
            .notify("window/workDoneProgress/cancel", json!({"token": token}))
            .await;
        client.answer(&create, &Value::Null);
        client
            .notify(
                "textDocument/didOpen",
                json!({"textDocument": {"uri": uri, "languageId": language, "version": 1, "text": text}}),
            )
            .await;
        client.indexed().await;
        let ends: Vec<_> = client
            .skipped
            .iter()
            .filter(|m| m["method"] == "$/progress" && m["params"]["value"]["kind"] == "end")
            .map(|m| m["params"]["value"]["message"].clone())
            .collect();
        assert_eq!(ends, [json!("Cancelled")], "{name}");
        assert_fully_analyzed(&mut client, 2, &uri, solo).await;
        let unread = client
            .request(6, "workspace/symbol", json!({"query": "Unread"}))
            .await;
        assert_eq!(unread["result"], json!([]), "{name}: {unread}");
    }
}

/// A `.vlie.toml` that sets two-space indentation.
const TWO_SPACES: &str = "[format]\nindent_width = 2\n";

/// REQ-8770, REQ-9934, REQ-3313: a completion item for a type the file
/// doesn't import carries its import as an additional edit, computed on
/// resolve for a client that resolves additional edits and at once for any
/// other, in Java and Kotlin, with and without `[format]` settings.
#[tokio::test]
async fn a_completion_import_comes_on_resolve_when_the_client_resolves_it() {
    let cases = [
        (
            [("p/Helper.java", "package p;\npublic class Helper {}\n")],
            ("A.java", "class A { Helpe h; }\n"),
            "import p.Helper;",
        ),
        (
            [("p/Helper.kt", "package p\n\nclass Helper\n")],
            ("A.kt", "class A(val h: Helpe)\n"),
            "import p.Helper",
        ),
    ];
    for (files, user, import) in cases {
        for (lazy, format) in [
            (true, None),
            (false, None),
            (true, Some(TWO_SPACES)),
            (false, Some(TWO_SPACES)),
        ] {
            let mut all: Vec<(&str, &str)> = vec![user];
            all.extend(files);
            // The import is computed with the file's `[format]` settings.
            all.extend(format.map(|toml| (".vlie.toml", toml)));
            let capabilities = if lazy {
                json!({"textDocument": {"completion": {"completionItem": {
                    "resolveSupport": {"properties": ["documentation", "additionalTextEdits"]}
                }}}})
            } else {
                json!({})
            };
            let (mut client, _workspace, uris) = session_on(&all, capabilities).await;
            let at = position(user.1, "Helpe");
            let at =
                json!({"line": at["line"], "character": at["character"].as_u64().unwrap() + 5});
            let mut helper = Value::Null;
            for id in 2..60 {
                let found = client
                    .request(
                        id,
                        "textDocument/completion",
                        json!({"textDocument": {"uri": uris[0]}, "position": at}),
                    )
                    .await;
                if let Some(item) = found["result"]["items"]
                    .as_array()
                    .and_then(|items| items.iter().find(|i| i["label"] == "Helper"))
                {
                    helper = item.clone();
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            let edits = |item: &Value| -> String {
                item["additionalTextEdits"]
                    .as_array()
                    .map(|edits| edits.iter().filter_map(|e| e["newText"].as_str()).collect())
                    .unwrap_or_default()
            };
            if lazy {
                assert_eq!(
                    edits(&helper),
                    "",
                    "{}: listed with its import: {helper}",
                    user.0
                );
                let resolved = client
                    .request(70, "completionItem/resolve", helper.clone())
                    .await;
                assert!(
                    edits(&resolved["result"]).contains(import),
                    "{}: {resolved}",
                    user.0
                );
                helper["additionalTextEdits"] = json!([]);
                let resolved = client.request(71, "completionItem/resolve", helper).await;
                assert_eq!(
                    resolved["result"]["additionalTextEdits"],
                    json!([]),
                    "{resolved}"
                );
            } else {
                assert!(edits(&helper).contains(import), "{}: {helper}", user.0);
            }
        }
    }
}

/// A cached payload from another connection cannot request an import
/// property the receiving client did not declare it resolves.
#[tokio::test]
async fn completion_resolve_honors_the_import_capability() {
    let text = "class A { Helper h; }\n";
    let (mut client, _workspace, uris) = session_on(&[("A.java", text)], json!({})).await;
    let data = vlie_lsp::resolve::ResolveData::new(
        &gen_lsp_types::Uri::from(uris[0].as_str()),
        &vlie_core::ContentHash::of(text),
        vlie_lsp::resolve::ResolveItem::Completion {
            symbol: None,
            local: None,
            import: Some("p.Helper".to_owned()),
        },
    );
    let result = client
        .request(
            2,
            "completionItem/resolve",
            json!({"label": "Helper", "data": data}),
        )
        .await;
    assert!(result.get("error").is_none(), "{result}");
    assert!(
        result["result"].get("additionalTextEdits").is_none(),
        "{result}"
    );
}

/// A malformed lazy import must not resolve successfully without its edit.
/// No language can write the name `:`, and only Kotlin the name `(`, in
/// backticks.
#[tokio::test]
async fn completion_resolve_reports_a_refused_import() {
    for (name, text, import, added) in [
        ("A.java", "class A {}\n", "p.:", None),
        ("A.kt", "class A\n", "p.:", None),
        ("A.java", "class A {}\n", "p.(", None),
        ("A.kt", "class A\n", "p.(", Some("import p.`(`\n\n")),
    ] {
        let caps = json!({"textDocument": {"completion": {"completionItem": {
            "resolveSupport": {"properties": ["additionalTextEdits"]}
        }}}});
        let (mut client, _workspace, uris) = session_on(&[(name, text)], caps).await;
        let data = vlie_lsp::resolve::ResolveData::new(
            &gen_lsp_types::Uri::from(uris[0].as_str()),
            &vlie_core::ContentHash::of(text),
            vlie_lsp::resolve::ResolveItem::Completion {
                symbol: None,
                local: None,
                import: Some(import.to_owned()),
            },
        );
        let answer = client
            .request(
                2,
                "completionItem/resolve",
                json!({"label": "Helper", "data": data}),
            )
            .await;
        if let Some(added) = added {
            let edits = &answer["result"]["additionalTextEdits"];
            assert_eq!(edits[0]["newText"], added, "{name}: {answer}");
        } else {
            assert_eq!(answer["error"]["code"], -32803, "{name}: {answer}");
        }
    }
}

/// `text` after a client accepts the completion `item`: its edits applied,
/// continuation lines indented as `insertTextMode` asks, and a snippet's
/// tab stop reduced to its placeholder.
fn accepted(text: &str, item: &Value) -> String {
    let offset = |at: &Value| {
        let line = at["line"].as_u64().unwrap() as usize;
        let start: usize = text.split_inclusive('\n').take(line).map(str::len).sum();
        start + at["character"].as_u64().unwrap() as usize
    };
    let range = |edit: &Value| {
        (
            offset(&edit["range"]["start"]),
            offset(&edit["range"]["end"]),
        )
    };
    let main = &item["textEdit"];
    let (start, end) = range(main);
    let mut new_text = main["newText"].as_str().unwrap().to_owned();
    if item["insertTextFormat"] == 2 {
        // The placeholder ends at its first unescaped `}`.
        if let Some((before, rest)) = new_text.split_once("${0:") {
            let close = rest
                .char_indices()
                .find(|&(at, c)| c == '}' && !rest[..at].ends_with('\\'))
                .map(|(at, _)| at)
                .unwrap();
            let after = &rest[close + 1..];
            new_text = format!("{before}{}{after}", &rest[..close]);
        }
        new_text = new_text.replace("\\}", "}");
    }
    if item["insertTextMode"] == 2 {
        let line = &text[text[..start].rfind('\n').map_or(0, |at| at + 1)..start];
        let indent = &line[..line.len() - line.trim_start().len()];
        new_text = new_text.replace('\n', &format!("\n{indent}"));
    }
    let mut edits = vec![(start, end, new_text)];
    for edit in item["additionalTextEdits"].as_array().into_iter().flatten() {
        let (start, end) = range(edit);
        edits.push((start, end, edit["newText"].as_str().unwrap().to_owned()));
    }
    edits.sort_by_key(|(start, end, _)| std::cmp::Reverse((*start, *end)));
    let mut out = text.to_owned();
    for (start, end, new_text) in edits {
        out.replace_range(start..end, &new_text);
    }
    out
}

/// REQ-8774, REQ-9930: the edits an override stub and a named argument send
/// produce the declaration or argument, in Java and Kotlin, for plain and
/// snippet clients, under `[format]` settings.
#[tokio::test]
async fn completion_stubs_and_named_arguments_apply_as_written() {
    // Each file writes `|` where the completion is asked for.
    let cases = [
        (
            "A.java",
            "interface Job { void start(); }\nclass A implements Job {\n    public sta|\n}\n",
            "start",
            None,
            "interface Job { void start(); }\nclass A implements Job {\n    @Override\n    \
             public void start() {\n        throw new UnsupportedOperationException();\n    }\n}\n",
        ),
        (
            "A.java",
            "interface Job { void start(); }\nclass A implements Job {\n  sta|\n}\n",
            "start",
            Some(TWO_SPACES),
            "interface Job { void start(); }\nclass A implements Job {\n  @Override\n  \
             public void start() {\n    throw new UnsupportedOperationException();\n  }\n}\n",
        ),
        (
            "A.kt",
            "interface Job { fun start() }\nclass A : Job {\n    override sta|\n}\n",
            "start",
            None,
            "interface Job { fun start() }\nclass A : Job {\n    override fun start() {\n        \
             TODO(\"Not yet implemented\")\n    }\n}\n",
        ),
        (
            "A.kt",
            "fun move(x: Int, y: Int) {}\nfun f() { move(1, |) }\n",
            "y =",
            None,
            "fun move(x: Int, y: Int) {}\nfun f() { move(1, y = ) }\n",
        ),
    ];
    for (name, marked, label, format, expected) in cases {
        for (snippets, adjusts) in [(false, false), (true, false), (false, true), (true, true)] {
            let cursor = marked.find('|').unwrap();
            let text = marked.replace('|', "");
            let line = text[..cursor].matches('\n').count();
            let character = cursor - text[..cursor].rfind('\n').map_or(0, |at| at + 1);
            let mut files = vec![(name, text.as_str())];
            files.extend(format.map(|toml| (".vlie.toml", toml)));
            let mut capabilities = json!({"textDocument": {"completion": {"completionItem": {
                "snippetSupport": snippets
            }}}});
            if adjusts {
                capabilities["textDocument"]["completion"]["completionItem"]["insertTextModeSupport"] =
                    json!({"valueSet": [2]});
            }
            let (mut client, _workspace, uris) = session_on(&files, capabilities).await;
            let mut item = Value::Null;
            for id in 2..60 {
                let found = client
                    .request(
                        id,
                        "textDocument/completion",
                        json!({
                            "textDocument": {"uri": uris[0]},
                            "position": {"line": line, "character": character},
                        }),
                    )
                    .await;
                if let Some(found) = found["result"]["items"]
                    .as_array()
                    .and_then(|items| items.iter().find(|i| i["label"] == label))
                {
                    item = found.clone();
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            if label == "start" {
                if adjusts {
                    assert_eq!(item["insertTextMode"], 2, "{item}");
                } else {
                    assert!(item.get("insertTextMode").is_none(), "{item}");
                }
            }
            assert_eq!(
                accepted(&text, &item),
                expected,
                "{name} {snippets} {adjusts}: {item}"
            );
        }
    }
}

/// A range whose end comes before its start answers as the same range the
/// right way round, never with an internal error, in Java and Kotlin.
#[tokio::test]
async fn an_inverted_range_answers_without_an_error() {
    for (name, text) in [
        ("A.java", "class A { int x = 1; }\n"),
        ("A.kt", "class A { val x = 1 }\n"),
    ] {
        let (mut client, _workspace, uris) = session_on(&[(name, text)], json!({})).await;
        let inverted =
            json!({"start": {"line": 0, "character": 18}, "end": {"line": 0, "character": 2}});
        let colors = client
            .request(
                2,
                "textDocument/colorPresentation",
                json!({
                    "textDocument": {"uri": uris[0]},
                    "color": {"red": 1.0, "green": 0.0, "blue": 0.0, "alpha": 1.0},
                    "range": inverted
                }),
            )
            .await;
        assert!(colors.get("error").is_none(), "{name}: {colors}");
        let tokens = client
            .request(
                3,
                "textDocument/semanticTokens/range",
                json!({"textDocument": {"uri": uris[0]}, "range": inverted}),
            )
            .await;
        assert!(tokens.get("error").is_none(), "{name}: {tokens}");
    }
}

/// A document's name and text, a range's first and end line, and the pieces
/// of the token crossing it as (line, start, length).
type Case<'a> = (&'a str, &'a str, u64, u64, &'a [(u64, u64, u64)]);

#[tokio::test]
async fn semantic_range_includes_a_token_overlapping_a_character_boundary() {
    for (name, source) in [
        ("A.java", "// comment\nclass A {}\n"),
        ("A.kt", "// comment\nclass A\n"),
    ] {
        let (mut client, _workspace, uris) = session_on(&[(name, source)], json!({})).await;
        let result = client
            .request(
                2,
                "textDocument/semanticTokens/range",
                json!({
                    "textDocument": {"uri": uris[0]},
                    "range": { "start": {"line": 0, "character": 3},
                               "end": {"line": 0, "character": 5} }
                }),
            )
            .await;
        assert_eq!(
            result["result"]["data"],
            json!([0, 0, 10, 13, 0]),
            "{name}: {result}"
        );
        finish_session(&mut client, 3).await;
    }
}

/// REQ-8546: a range request returns every line piece inside the range of a
/// multi-line token that starts before it, ends after it or both: a block
/// comment, a Java text block and a Kotlin raw string.
#[tokio::test]
async fn a_range_keeps_the_lines_of_a_token_crossing_its_edges() {
    let comment = "/* one\n two\n three\n four */\nclass A { int x = 1; }\n";
    let block = "class A {\n  String s = \"\"\"\n    one\n    two\n    \"\"\";\n}\n";
    let raw = "class A {\n  val s = \"\"\"\n    one\n    two\n    \"\"\"\n}\n";
    // Each case: the range's first and end line, and the pieces of the
    // crossing token as (line, start, length).
    let cases: [Case; 6] = [
        ("A.java", comment, 1, 3, &[(1, 0, 4), (2, 0, 6)]),
        ("A.kt", comment, 1, 3, &[(1, 0, 4), (2, 0, 6)]),
        ("A.java", block, 2, 4, &[(2, 0, 7), (3, 0, 7)]),
        ("A.java", block, 0, 3, &[(1, 13, 3), (2, 0, 7)]),
        ("A.java", block, 3, 6, &[(3, 0, 7), (4, 0, 7)]),
        ("A.kt", raw, 2, 4, &[(2, 0, 7), (3, 0, 7)]),
    ];
    for (name, text, first, end, expected) in cases {
        let (mut client, _workspace, uris) = session_on(&[(name, text)], json!({})).await;
        let tokens = client
            .request(
                2,
                "textDocument/semanticTokens/range",
                json!({
                    "textDocument": {"uri": uris[0]},
                    "range": {
                        "start": {"line": first, "character": 0},
                        "end": {"line": end, "character": 0}
                    }
                }),
            )
            .await;
        let data: Vec<u64> = tokens["result"]["data"]
            .as_array()
            .unwrap_or_else(|| panic!("{tokens}"))
            .iter()
            .map(|n| n.as_u64().unwrap())
            .collect();
        let (mut line, mut start) = (0, 0);
        let mut strings_or_comments = Vec::new();
        for group in data.chunks(5) {
            if group[0] > 0 {
                start = 0;
            }
            line += group[0];
            start += group[1];
            // `comment` and `string` in the legend.
            if matches!(group[3], 13 | 14) {
                strings_or_comments.push((line, start, group[2]));
            }
        }
        assert_eq!(strings_or_comments, expected, "{name}: {tokens}");
    }
}

/// REQ-9836: inline completion suggests completion's first candidate as
/// inline text over the typed prefix, in Java and Kotlin.
#[tokio::test]
async fn inline_completion_suggests_the_first_candidate() {
    let cases = [
        (
            "A.java",
            "class A { int counter; void f() { int c = coun; } }\n",
        ),
        (
            "A.kt",
            "class A {\n    val counter = 1\n    fun f() { val c = coun }\n}\n",
        ),
    ];
    for (name, text) in cases {
        let (mut client, _workspace, uris) = session_on(&[(name, text)], json!({})).await;
        let at = position(text, "= coun");
        let at = json!({"line": at["line"], "character": at["character"].as_u64().unwrap() + 6});
        let mut suggested = Value::Null;
        for id in 2..60 {
            suggested = client
                .request(
                    id,
                    "textDocument/inlineCompletion",
                    json!({
                        "textDocument": {"uri": uris[0]},
                        "position": at,
                        "context": {"triggerKind": 2}
                    }),
                )
                .await;
            if suggested["result"]
                .as_array()
                .is_some_and(|s| !s.is_empty())
            {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        let item = &suggested["result"][0];
        assert_eq!(item["insertText"], "counter", "{name}: {suggested}");
        assert_eq!(
            item["range"]["end"]["character"], at["character"],
            "{name}: {suggested}"
        );
        let other_range = json!({"start": at, "end": at});
        for (index, ((selected, range), allowed)) in [
            (("count", item["range"].clone()), true),
            (("country", item["range"].clone()), false),
            (("counter", item["range"].clone()), false),
            (("count", other_range), false),
        ]
        .into_iter()
        .enumerate()
        {
            let result = client
                .request(
                    100 + index as i64,
                    "textDocument/inlineCompletion",
                    json!({
                        "textDocument": {"uri": uris[0]},
                        "position": at,
                        "context": {"triggerKind": 2, "selectedCompletionInfo": {
                            "range": range, "text": selected
                        }}
                    }),
                )
                .await;
            if allowed {
                assert_eq!(result["result"][0], *item, "{name}: {result}");
            } else {
                assert!(result["result"].is_null(), "{name}: {result}");
            }
        }
    }
}

/// REQ-8775: a plain name ranks a keyword, a local, a member and a type of
/// the file's package before a type that needs an import, and the labels
/// carry that order as zero-padded sort text. Inline completion suggests the
/// nearest candidate, not a remote type that would need an import.
#[tokio::test]
async fn completion_ranks_nearby_names_before_types_that_need_an_import() {
    let java = (
        [
            (
                "q/Edit.java",
                "package q;\nclass Edit {\n  int thinField;\n  void f(int thickLocal) { thi }\n}\n\
                 class Third {}\n",
            ),
            (
                "p/util/ThisHelper.java",
                "package p.util;\npublic class ThisHelper {}\n",
            ),
            (
                "p/util/ThreadPool.java",
                "package p.util;\npublic class ThreadPool {}\n",
            ),
        ],
        "{ thi",
    );
    let kotlin = (
        [
            (
                "q/Edit.kt",
                "package q\nclass Edit {\n  val thinField = 0\n  fun f(thickLocal: Int) { thi }\n}\n\
                 class Third\n",
            ),
            ("p/util/ThisHelper.kt", "package p.util\nclass ThisHelper\n"),
            ("p/util/ThreadPool.kt", "package p.util\nclass ThreadPool\n"),
        ],
        "{ thi",
    );
    for (files, needle) in [java, kotlin] {
        let edit = files[0].1;
        let (mut client, _workspace, uris) = session_on(&files, json!({})).await;
        let at = position(edit, needle);
        let at = json!({"line": at["line"], "character": at["character"].as_u64().unwrap() + 5});
        let mut items = Vec::new();
        for id in 2..60 {
            let found = client
                .request(
                    id,
                    "textDocument/completion",
                    json!({"textDocument": {"uri": uris[0]}, "position": at}),
                )
                .await;
            items = found["result"]["items"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            if items.iter().any(|i| i["label"] == "ThisHelper") {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        let labels: Vec<&str> = items.iter().filter_map(|i| i["label"].as_str()).collect();
        let rank = |name: &str| {
            labels
                .iter()
                .position(|l| *l == name)
                .unwrap_or_else(|| panic!("{name} missing from {labels:?}"))
        };
        assert!(rank("this") < rank("ThisHelper"), "{labels:?}");
        assert!(rank("thickLocal") < rank("ThisHelper"), "{labels:?}");
        assert!(rank("thinField") < rank("ThisHelper"), "{labels:?}");
        assert!(rank("thickLocal") < rank("thinField"), "{labels:?}");
        assert!(rank("this") < rank("thinField"), "{labels:?}");
        assert!(rank("thinField") < rank("Third"), "{labels:?}");
        assert!(rank("Third") < rank("ThisHelper"), "{labels:?}");
        let sort: Vec<&str> = items
            .iter()
            .filter_map(|i| i["sortText"].as_str())
            .collect();
        let expected: Vec<String> = (0..items.len()).map(|n| format!("{n:04}")).collect();
        assert_eq!(sort, expected);
        let inline = client
            .request(
                100,
                "textDocument/inlineCompletion",
                json!({
                    "textDocument": {"uri": uris[0]},
                    "position": at,
                    "context": {"triggerKind": 2}
                }),
            )
            .await;
        assert_eq!(inline["result"][0]["insertText"], "thickLocal", "{inline}");
    }
}

/// REQ-9930: completion ranks a Kotlin member by its uses once the
/// background collection has counted them.
#[tokio::test]
async fn kotlin_completion_ranks_by_usage_after_the_background_collection() {
    let edit_text = "class Edit {\n  fun g(a: Api) { a. }\n}\n";
    let files = [
        ("Edit.kt", edit_text),
        ("Api.kt", "class Api { fun alpha() {} fun beta() {} }\n"),
        (
            "User.kt",
            "class User { fun f(a: Api) { a.beta(); a.beta(); a.beta() } }\n",
        ),
    ];
    let (mut client, _workspace, uris) = session_on(&files, json!({})).await;
    client.notify("textDocument/didOpen", json!({"textDocument": {"uri": uris[2], "languageId": "kotlin", "version": 1, "text": files[2].1}})).await;
    let mut ranked = Vec::new();
    for id in 2..60 {
        let found = client
            .request(
                id,
                "textDocument/completion",
                json!({"textDocument": {"uri": uris[0]}, "position": {"line": 1, "character": 20}}),
            )
            .await;
        ranked = found["result"]["items"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter_map(|i| i["label"].as_str().map(str::to_owned))
            .filter(|l| l == "alpha" || l == "beta")
            .collect();
        if ranked.first().map(String::as_str) == Some("beta") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(ranked, ["beta", "alpha"]);
}

/// REQ-9867, REQ-9930: a new Kotlin file in a package starts with its
/// package line, and the workspace reports it at once.
#[tokio::test]
async fn kotlin_file_operations_reach_the_workspace_at_once() {
    let capabilities = json!({
        "textDocument": {"diagnostic": {}},
        "workspace": {"workspaceEdit": {"documentChanges": true, "resourceOperations": ["create"]}}
    });
    let (mut client, workspace, _) =
        session_on(&[("p/A.kt", "package p\n\nclass A\n")], capabilities).await;
    let created = workspace.path().join("p/B.kt");
    let created_uri = vlie_lsp::uri::from_path(&created).0;
    let will = client
        .request(
            2,
            "workspace/willCreateFiles",
            json!({"files": [{"uri": created_uri}]}),
        )
        .await;
    let changes = will["result"]["documentChanges"]
        .as_array()
        .unwrap_or_else(|| panic!("{will}"));
    assert_eq!(changes[0]["kind"], "create");
    assert!(
        changes[1]["edits"][0]["newText"]
            .as_str()
            .is_some_and(|t| t.contains("package p")),
        "{will}"
    );
    std::fs::write(&created, "package p\n\nclass B {\n").unwrap();
    client
        .notify(
            "workspace/didCreateFiles",
            json!({"files": [{"uri": created_uri}]}),
        )
        .await;
    let pulled = client
        .request(3, "workspace/diagnostic", json!({"previousResultIds": []}))
        .await;
    let reported: Vec<&str> = pulled["result"]["items"]
        .as_array()
        .unwrap_or_else(|| panic!("{pulled}"))
        .iter()
        .filter_map(|item| item["uri"].as_str())
        .collect();
    assert!(reported.contains(&created_uri.as_str()), "{pulled}");
}

/// REQ-9826: indexing reports work-done progress, from the token the
/// server asks for to its end.
#[tokio::test]
async fn indexing_reports_work_done_progress() {
    let (mut client, _workspace) = initialized_with(json!({
        "capabilities": {"window": {"workDoneProgress": true}}
    }))
    .await;
    let mut kinds = Vec::new();
    let deadline = deadline();
    while kinds.last().map(String::as_str) != Some("end") {
        let progress = client.notification_by("$/progress", deadline).await;
        kinds.push(
            progress["params"]["value"]["kind"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    assert_eq!(kinds.first().map(String::as_str), Some("begin"));
    assert!(
        client
            .skipped
            .iter()
            .any(|m| m["method"] == "window/workDoneProgress/create"),
        "the token is created before it is used"
    );
}

/// REQ-9821: `$/logTrace` follows the client's trace level.
#[tokio::test]
async fn trace_follows_the_client_level() {
    let (mut traced, _a) = initialized_with(json!({"trace": "messages"})).await;
    let logged = traced.notification("$/logTrace").await;
    assert!(
        logged["params"]["message"]
            .as_str()
            .unwrap()
            .starts_with("indexed")
    );
    assert!(
        logged["params"].get("verbose").is_none(),
        "messages carries no detail"
    );

    let (mut silent, _b) = silent_session().await;
    silent.request(2, "shutdown", Value::Null).await;
    assert!(
        !silent.skipped.iter().any(|m| m["method"] == "$/logTrace"),
        "nothing is traced at off"
    );
}

/// A session that traces at `off`, once indexing has ended. The progress
/// end is sent just before the trace that indexing ended, so a check for
/// no trace that runs after it has passed the point where the trace would
/// be.
async fn silent_session() -> (TestClient, tempfile::TempDir) {
    let (mut client, workspace) = initialized_with(json!({
        "trace": "off",
        "capabilities": {"window": {"workDoneProgress": true}}
    }))
    .await;
    let deadline = deadline();
    loop {
        let progress = client.notification_by("$/progress", deadline).await;
        if progress["params"]["value"]["kind"] == "end" {
            return (client, workspace);
        }
    }
}

/// REQ-9868: a file the editor creates is in the workspace at once, before
/// any watcher reports it; REQ-9867: `willCreateFiles` gives a new Java
/// file its class.
#[tokio::test]
async fn file_operations_reach_the_workspace_at_once() {
    let (mut client, workspace) = initialized_with(json!({
        "capabilities": {
            "textDocument": {"diagnostic": {}},
            "workspace": {"workspaceEdit": {"documentChanges": true, "resourceOperations": ["create"]}}
        }
    }))
    .await;
    let created = workspace.path().join("B.java");
    let created_uri = vlie_lsp::uri::from_path(&created).0;
    let will = client
        .request(
            2,
            "workspace/willCreateFiles",
            json!({"files": [{"uri": created_uri}]}),
        )
        .await;
    let changes = will["result"]["documentChanges"]
        .as_array()
        .expect("an edit");
    assert_eq!(changes[0]["kind"], "create");
    assert!(
        changes[1]["edits"][0]["newText"]
            .as_str()
            .unwrap()
            .contains("public class B")
    );

    std::fs::write(&created, "class B {\n").unwrap();
    client
        .notify(
            "workspace/didCreateFiles",
            json!({"files": [{"uri": created_uri}]}),
        )
        .await;
    let pulled = client
        .request(3, "workspace/diagnostic", json!({"previousResultIds": []}))
        .await;
    let reported: Vec<&str> = pulled["result"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["uri"].as_str())
        .collect();
    assert!(reported.contains(&created_uri.as_str()), "{pulled}");
}

/// A client can either refuse registration or stop answering. Both cases
/// leave the writer responsive and report the native fallback.
#[tokio::test]
async fn watch_coverage_failed_registration_is_reported() {
    for refuse in [true, false] {
        let workspace = tempfile::tempdir().unwrap();
        let (mut client, _server) = start();
        client.withheld.push("client/registerCapability".to_owned());
        client.request(1, "initialize", json!({
            "processId": null,
            "trace": "messages",
            "rootUri": vlie_lsp::uri::from_path(workspace.path()).0,
            "capabilities": {"workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}}
        })).await;
        client.notify("initialized", json!({})).await;
        let registration = client.server_request("client/registerCapability").await;
        if refuse {
            client.fail(&registration);
        }
        let response = client.request(2, "vlie/metrics", Value::Null).await;
        assert!(response.get("error").is_none(), "{response}");
        let deadline = deadline();
        loop {
            let logged = client.notification_by("window/logMessage", deadline).await;
            if logged["params"]["message"].as_str().is_some_and(|message| {
                message.contains("could not register file watchers")
                    && message.contains("using native watchers")
            }) {
                assert_eq!(
                    logged.to_string().contains("client did not answer"),
                    !refuse
                );
                break;
            }
        }
    }
}

/// REQ-9868: both halves of a directory rename, and a directory creation,
/// reach the next request without waiting for a file watcher.
#[tokio::test]
async fn directory_file_operations_settle_before_the_next_request() {
    // Workspace pulls omit clean files when there is no previous
    // result ID. Give each moved and added file its own syntax finding.
    let (mut client, workspace, _) = session_on(
        &[
            ("Use.java", "package p; class Use { A a; B b; }"),
            ("old/A.java", "package p; class A { int n = ; }"),
            ("old/B.kt", "package p\nclass B { val n = }"),
        ],
        json!({
            "textDocument": {"diagnostic": {}},
            "workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}
        }),
    )
    .await;
    let old = workspace.path().join("old");
    let new = workspace.path().join("new");
    let uri = |path: &std::path::Path| vlie_lsp::uri::from_path(path).0;
    std::fs::rename(&old, &new).unwrap();
    client
        .notify(
            "workspace/didRenameFiles",
            json!({
                "files": [{"oldUri": uri(&old), "newUri": uri(&new)}]
            }),
        )
        .await;
    let pulled = client
        .request(2, "workspace/diagnostic", json!({"previousResultIds": []}))
        .await;
    let items = pulled["result"]["items"]
        .as_array()
        .unwrap_or_else(|| panic!("{pulled}"));
    for file in ["A.java", "B.kt"] {
        assert!(
            items.iter().any(|item| item["uri"] == uri(&new.join(file))),
            "{pulled}"
        );
        assert!(
            !items.iter().any(|item| item["uri"] == uri(&old.join(file))),
            "{pulled}"
        );
    }

    let added = workspace.path().join("added");
    std::fs::create_dir(&added).unwrap();
    std::fs::write(added.join("C.java"), "package p; class C { int n = ; }").unwrap();
    std::fs::write(added.join("D.kt"), "package p\nclass D { val n = }").unwrap();
    client
        .notify(
            "workspace/didCreateFiles",
            json!({"files": [{"uri": uri(&added)}]}),
        )
        .await;
    let pulled = client
        .request(3, "workspace/diagnostic", json!({"previousResultIds": []}))
        .await;
    let items = pulled["result"]["items"]
        .as_array()
        .unwrap_or_else(|| panic!("{pulled}"));
    for file in ["C.java", "D.kt"] {
        assert!(
            items
                .iter()
                .any(|item| item["uri"] == uri(&added.join(file))),
            "{pulled}"
        );
    }
}

/// REQ-9867: `initialize` advertises `willCreate` only when the client lacks
/// `workspace.applyEdit` and declares the `create` resource operation.
#[tokio::test]
async fn initialize_advertises_will_create_only_without_apply_edit() {
    for (name, capabilities, expected) in [
        (
            "applyEdit and create",
            json!({
                "workspace": {
                    "applyEdit": true,
                    "workspaceEdit": {"documentChanges": true, "resourceOperations": ["create"]}
                }
            }),
            false,
        ),
        (
            "create without applyEdit",
            json!({
                "workspace": {
                    "workspaceEdit": {"documentChanges": true, "resourceOperations": ["create"]}
                }
            }),
            true,
        ),
        ("neither applyEdit nor create", json!({}), false),
    ] {
        let (mut client, _server) = start();
        let response = client
            .request(
                1,
                "initialize",
                json!({"processId": null, "rootUri": null, "capabilities": capabilities}),
            )
            .await;
        let file_ops = &response["result"]["capabilities"]["workspace"]["fileOperations"];
        assert!(file_ops.get("didCreate").is_some(), "{name}: {response}");
        assert_eq!(
            file_ops.get("willCreate").is_some(),
            expected,
            "{name}: {response}"
        );
    }
}

/// REQ-9867: a duplicate `didCreateFiles` while the first `workspace/applyEdit`
/// is still pending does not send a second edit, and an open buffer with typed
/// text over an empty file on disk is left untouched.
#[tokio::test]
async fn did_create_files_guards_in_flight_and_non_empty_open_buffers() {
    let capabilities = json!({
        "workspace": {
            "applyEdit": true,
            "workspaceEdit": {"documentChanges": true}
        }
    });
    let (mut client, workspace, _) = session_on(
        &[("p/Existing.java", "package p;\n\nclass Existing {}\n")],
        capabilities,
    )
    .await;
    client.withheld.push("workspace/applyEdit".to_owned());

    // Duplicate `didCreateFiles` while the first `applyEdit` is pending.
    let pending = workspace.path().join("p/Pending.java");
    let pending_uri = vlie_lsp::uri::from_path(&pending).0;
    std::fs::write(&pending, "").unwrap();
    client
        .notify(
            "workspace/didCreateFiles",
            json!({"files": [{"uri": pending_uri}]}),
        )
        .await;
    let first_edit = client.server_request("workspace/applyEdit").await;
    // Send a duplicate notification before answering the first edit.
    client
        .notify(
            "workspace/didCreateFiles",
            json!({"files": [{"uri": pending_uri}]}),
        )
        .await;

    // An open buffer with typed text over an empty file on disk must not be seeded.
    let typed = workspace.path().join("p/Typed.java");
    let typed_uri = vlie_lsp::uri::from_path(&typed).0;
    std::fs::write(&typed, "").unwrap();
    client
        .notify(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": typed_uri,
                    "languageId": "java",
                    "version": 1,
                    "text": "// user already typed here\n"
                }
            }),
        )
        .await;
    client
        .notify(
            "workspace/didCreateFiles",
            json!({"files": [{"uri": typed_uri}]}),
        )
        .await;

    // Answer the first edit, then synchronize via `shutdown` and verify no
    // second `workspace/applyEdit` was sent for either Pending.java or Typed.java.
    client.answer(&first_edit, &json!({"applied": true}));
    let shutdown = client.request(99, "shutdown", Value::Null).await;
    assert!(shutdown.get("error").is_none(), "{shutdown}");
    assert!(
        client
            .skipped
            .iter()
            .all(|m| m["method"] != "workspace/applyEdit"),
        "unexpected extra workspace/applyEdit: {:?}",
        client.skipped
    );
}

/// REQ-9867: clients declaring `workspace.applyEdit` (VS Code, Neovim,
/// coc.nvim) receive starting text for empty new Java and Kotlin files via
/// `workspace/didCreateFiles` + `workspace/applyEdit` with plain text edits
/// (no `CreateFile` resource operation), and `willCreate` is not advertised.
#[tokio::test]
async fn did_create_files_seeds_java_and_kotlin_via_apply_edit() {
    let capabilities = json!({
        "workspace": {
            "applyEdit": true,
            "workspaceEdit": {"documentChanges": true, "resourceOperations": ["create"]}
        }
    });
    let (mut client, workspace, _) = session_on(
        &[("p/Existing.java", "package p;\n\nclass Existing {}\n")],
        capabilities,
    )
    .await;

    let created_java = workspace.path().join("p/Created.java");
    let created_kt = workspace.path().join("p/Created.kt");
    let java_uri = vlie_lsp::uri::from_path(&created_java).0;
    let kt_uri = vlie_lsp::uri::from_path(&created_kt).0;

    // A client with `applyEdit` gets no `willCreateFiles` edit even if it asks.
    let will = client
        .request(
            2,
            "workspace/willCreateFiles",
            json!({"files": [{"uri": java_uri}]}),
        )
        .await;
    assert_eq!(will["result"], Value::Null, "{will}");

    // Empty files created on disk receive starting text via `workspace/applyEdit`.
    std::fs::write(&created_java, "").unwrap();
    std::fs::write(&created_kt, "").unwrap();
    client
        .notify(
            "workspace/didCreateFiles",
            json!({"files": [{"uri": java_uri}, {"uri": kt_uri}]}),
        )
        .await;
    let applied = client.server_request("workspace/applyEdit").await;
    let changes = applied["params"]["edit"]["documentChanges"]
        .as_array()
        .unwrap_or_else(|| panic!("{applied}"));
    assert!(
        changes.iter().all(|c| c.get("kind").is_none()),
        "must not include resource operations: {applied}"
    );
    assert_eq!(changes.len(), 2, "{applied}");
    assert_eq!(changes[0]["textDocument"]["uri"], java_uri);
    assert_eq!(
        changes[0]["edits"][0]["newText"],
        "package p;\n\npublic class Created {\n}\n"
    );
    assert_eq!(changes[1]["textDocument"]["uri"], kt_uri);
    assert_eq!(changes[1]["edits"][0]["newText"], "package p\n");

    // A non-empty file is left untouched.
    let non_empty = workspace.path().join("p/NonEmpty.java");
    let non_empty_uri = vlie_lsp::uri::from_path(&non_empty).0;
    std::fs::write(&non_empty, "package p;\nclass NonEmpty {}\n").unwrap();
    client
        .notify(
            "workspace/didCreateFiles",
            json!({"files": [{"uri": non_empty_uri}]}),
        )
        .await;

    // Deleting and recreating an empty file seeds it again.
    std::fs::remove_file(&created_java).unwrap();
    client
        .notify(
            "workspace/didDeleteFiles",
            json!({"files": [{"uri": java_uri}]}),
        )
        .await;
    std::fs::write(&created_java, "").unwrap();
    client
        .notify(
            "workspace/didCreateFiles",
            json!({"files": [{"uri": java_uri}]}),
        )
        .await;
    let reseeded = client.server_request("workspace/applyEdit").await;
    let reseeded_changes = reseeded["params"]["edit"]["documentChanges"]
        .as_array()
        .unwrap_or_else(|| panic!("{reseeded}"));
    assert_eq!(reseeded_changes.len(), 1, "{reseeded}");
    assert_eq!(reseeded_changes[0]["textDocument"]["uri"], java_uri);

    // Clients without `documentChanges` still receive starting text via `changes`.
    let legacy_caps = json!({"workspace": {"applyEdit": true}});
    let (mut legacy, legacy_ws, _) = session_on(
        &[("p/Existing.java", "package p;\n\nclass Existing {}\n")],
        legacy_caps,
    )
    .await;
    let legacy_file = legacy_ws.path().join("p/Legacy.kt");
    let legacy_uri = vlie_lsp::uri::from_path(&legacy_file).0;
    std::fs::write(&legacy_file, "").unwrap();
    legacy
        .notify(
            "workspace/didCreateFiles",
            json!({"files": [{"uri": legacy_uri}]}),
        )
        .await;
    let legacy_edit = legacy.server_request("workspace/applyEdit").await;
    assert_eq!(
        legacy_edit["params"]["edit"]["changes"][&legacy_uri][0]["newText"], "package p\n",
        "{legacy_edit}"
    );
}

/// REQ-9867: seeding an empty open document names the editor's
/// version, so an edit typed while the request travels cannot be overwritten.
#[tokio::test]
async fn did_create_files_versions_open_empty_buffers() {
    let (mut client, workspace, _) = session_on(
        &[("p/Existing.java", "package p; class Existing {}")],
        json!({"workspace": {"applyEdit": true, "workspaceEdit": {"documentChanges": true}}}),
    )
    .await;
    for (name, language) in [("New.java", "java"), ("New.kt", "kotlin")] {
        let path = workspace.path().join("p").join(name);
        let uri = vlie_lsp::uri::from_path(&path).0;
        std::fs::write(&path, "").unwrap();
        client
            .notify(
                "textDocument/didOpen",
                json!({
                    "textDocument": {"uri": uri, "languageId": language, "version": 7, "text": ""}
                }),
            )
            .await;
        client
            .notify("workspace/didCreateFiles", json!({"files": [{"uri": uri}]}))
            .await;
        let request = client.server_request("workspace/applyEdit").await;
        let document = &request["params"]["edit"]["documentChanges"][0]["textDocument"];
        assert_eq!(document["uri"], uri);
        assert_eq!(document["version"], 7);
    }
}

/// REQ-9867: a client without `applyEdit` that raises `willCreateFiles` for
/// its own `CreateFile` edit cannot draw the server into an endless loop.
#[tokio::test]
async fn will_create_files_cannot_loop_when_client_reenters() {
    let capabilities = json!({
        "workspace": {
            "workspaceEdit": {"documentChanges": true, "resourceOperations": ["create"]}
        }
    });
    let (mut client, workspace, _) =
        session_on(&[("p/A.kt", "package p\n\nclass A\n")], capabilities).await;
    let created = workspace.path().join("p/Loop.kt");
    let created_uri = vlie_lsp::uri::from_path(&created).0;

    let first = client
        .request(
            2,
            "workspace/willCreateFiles",
            json!({"files": [{"uri": created_uri}]}),
        )
        .await;
    assert!(first["result"]["documentChanges"].is_array(), "{first}");

    // Re-entering `willCreateFiles` before the file exists returns null.
    let second = client
        .request(
            3,
            "workspace/willCreateFiles",
            json!({"files": [{"uri": created_uri}]}),
        )
        .await;
    assert_eq!(second["result"], Value::Null, "{second}");

    // Clearing via `didDeleteFiles` allows a later creation of the same path.
    client
        .notify(
            "workspace/didDeleteFiles",
            json!({"files": [{"uri": created_uri}]}),
        )
        .await;
    let third = client
        .request(
            4,
            "workspace/willCreateFiles",
            json!({"files": [{"uri": created_uri}]}),
        )
        .await;
    assert!(third["result"]["documentChanges"].is_array(), "{third}");
}

/// REQ-9865, REQ-9866: `willRenameFiles` returns only text edits and never
/// resource operations (`rename`/`create`/`delete`), so applying it cannot
/// trigger a rename loop.
#[tokio::test]
async fn will_rename_files_emits_only_text_edits() {
    let capabilities = json!({
        "workspace": {
            "workspaceEdit": {
                "documentChanges": true,
                "resourceOperations": ["create", "rename", "delete"]
            }
        }
    });
    let (mut client, workspace, _) = session_on(
        &[
            ("p/OldName.java", "package p;\n\npublic class OldName {}\n"),
            ("p/Use.java", "package p;\n\nclass Use { OldName o; }\n"),
        ],
        capabilities,
    )
    .await;
    let old_uri = vlie_lsp::uri::from_path(&workspace.path().join("p/OldName.java")).0;
    let new_uri = vlie_lsp::uri::from_path(&workspace.path().join("p/NewName.java")).0;
    let renamed = client
        .request(
            2,
            "workspace/willRenameFiles",
            json!({"files": [{"oldUri": old_uri, "newUri": new_uri}]}),
        )
        .await;
    let changes = renamed["result"]["documentChanges"]
        .as_array()
        .unwrap_or_else(|| panic!("{renamed}"));
    assert!(!changes.is_empty(), "{renamed}");
    assert!(
        changes.iter().all(|c| c.get("kind").is_none()),
        "willRenameFiles must not emit resource operations: {renamed}"
    );
}

/// The structure requests answer an open document: a hierarchical outline
/// for a client that takes one, and folding that keeps the closing brace
/// in view.
#[tokio::test]
async fn structure_requests_answer_an_open_document() {
    let text = "class A {\n  void f() {\n    int x;\n  }\n}\n";
    let capabilities =
        json!({"textDocument": {"documentSymbol": {"hierarchicalDocumentSymbolSupport": true}}});
    let (mut client, _workspace, uris) = session_on(&[("A.java", text)], capabilities).await;
    let document = &uris[0];
    let symbols = client
        .request(
            2,
            "textDocument/documentSymbol",
            json!({"textDocument": {"uri": document}}),
        )
        .await;
    let class = &symbols["result"][0];
    assert_eq!(class["name"], "A");
    assert_eq!(class["children"][0]["name"], "f");
    assert_eq!(
        class["selectionRange"]["start"],
        json!({"line": 0, "character": 6})
    );

    let folds = client
        .request(
            3,
            "textDocument/foldingRange",
            json!({"textDocument": {"uri": document}}),
        )
        .await;
    let lines: Vec<(u64, u64)> = folds["result"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["startLine"].as_u64().unwrap(),
                f["endLine"].as_u64().unwrap(),
            )
        })
        .collect();
    assert!(
        lines.contains(&(1, 2)),
        "the method body folds to line 2: {lines:?}"
    );
    assert!(
        lines.contains(&(0, 3)),
        "the class body folds to line 3: {lines:?}"
    );
}

#[tokio::test]
async fn documentation_links_resolve_across_files_and_ignore_stale_text() {
    for (names, a, b) in [
        (
            ["A.java", "B.java"],
            "/** {@link B} http://x */ class A {}",
            "class B {}",
        ),
        (["A.kt", "B.kt"], "/** [B] http://x */ class A", "class B"),
    ] {
        let files = [(names[0], a), (names[1], b)];
        let (mut client, _workspace, uris) = session_on(&files, json!({})).await;
        let links = client
            .request(
                2,
                "textDocument/documentLink",
                json!({"textDocument": {"uri": uris[0]}}),
            )
            .await;
        let lazy = &links["result"][0];
        assert!(
            lazy["target"].is_null() && lazy["data"].is_object(),
            "{links}"
        );
        assert_eq!(links["result"][1]["target"], "http://x");
        assert_eq!(wire_ascii_text(a, &lazy["range"]), "B");
        assert_eq!(wire_ascii_text(a, &links["result"][1]["range"]), "http://x");
        assert!(lazy.get("tooltip").is_none());
        let resolved = client
            .request(3, "documentLink/resolve", lazy.clone())
            .await;
        assert_eq!(resolved["result"]["target"], format!("{}#L1,7", uris[1]));
        assert_eq!(resolved["result"]["range"], lazy["range"]);
        assert_eq!(resolved["result"]["data"], lazy["data"]);
        let mut stale = lazy.clone();
        stale["data"]["hash"] = json!("stale");
        let answer = client
            .request(4, "documentLink/resolve", stale.clone())
            .await;
        assert!(answer["result"]["target"].is_null(), "{answer}");
        assert_eq!(answer["result"]["data"], stale["data"]);
    }
}

/// Definition leads to a declaration in another, unopened file, under the
/// URI the client names that file by.
#[tokio::test]
async fn definition_crosses_files() {
    let files = [
        ("A.java", "class A { B field; }\n"),
        ("B.java", "class B {}\n"),
    ];
    let capabilities = json!({"textDocument": {"definition": {"linkSupport": true}}});
    let (mut client, _workspace, uris) = session_on(&files, capabilities).await;
    let (a_uri, b_uri) = (&uris[0], &uris[1]);
    let found = client
        .request(
            2,
            "textDocument/definition",
            json!({"textDocument": {"uri": a_uri}, "position": {"line": 0, "character": 10}}),
        )
        .await;
    let link = &found["result"][0];
    assert_eq!(link["targetUri"], json!(b_uri), "{found}");
    assert_eq!(
        link["targetSelectionRange"]["start"],
        json!({"line": 0, "character": 6})
    );
}

/// REQ-9819, REQ-9834: declaration chooses the requested link form,
/// including the selection of the name in the requesting document.
#[tokio::test]
async fn declaration_honors_link_support() {
    let java = [
        ("A.java", "class A { Target field; }\n"),
        ("Target.java", "class Target {}\n"),
    ];
    let kotlin = [
        ("A.kt", "class A(val field: Target)\n"),
        ("Target.kt", "class Target\n"),
    ];
    for files in [java, kotlin] {
        for links in [false, true] {
            let case = format!("{}, linkSupport {links}", files[0].0);
            let capabilities = json!({
                "textDocument": {"declaration": {"linkSupport": links}}
            });
            let (mut client, _workspace, uris) = session_on(&files, capabilities).await;
            let found = client
                .request(
                    2,
                    "textDocument/declaration",
                    json!({"textDocument": {"uri": uris[0]}, "position": position(files[0].1, "Target")}),
                )
                .await;
            let item = &found["result"][0];
            if links {
                assert_eq!(item["targetUri"], json!(uris[1]), "{found}");
                assert_eq!(
                    item["targetSelectionRange"]["start"],
                    json!({"line": 0, "character": 6}),
                    "{case}: {found}"
                );
                assert_eq!(
                    item["originSelectionRange"]["start"],
                    position(files[0].1, "Target"),
                    "{case}: {found}"
                );
            } else {
                assert_eq!(item["uri"], json!(uris[1]), "{found}");
                assert_eq!(
                    item["range"]["start"],
                    json!({"line": 0, "character": 6}),
                    "{case}: {found}"
                );
            }
        }
    }
}

/// REQ-7421, REQ-7028: definition reaches a class under each conventional
/// generated-source directory, with no project model.
#[tokio::test]
async fn definition_reaches_generated_sources_in_an_unsynced_workspace() {
    let java = [
        ("src/A.java", "class A { Maven m; Gradle g; }\n"),
        (
            "target/generated-sources/annotations/Maven.java",
            "class Maven {}\n",
        ),
        (
            "build/generated/sources/annotationProcessor/Gradle.java",
            "class Gradle {}\n",
        ),
    ];
    let kotlin = [
        ("src/A.kt", "class A(val m: Maven, val g: Gradle)\n"),
        (
            "target/generated-sources/annotations/Maven.kt",
            "class Maven\n",
        ),
        (
            "build/generated/sources/annotationProcessor/Gradle.kt",
            "class Gradle\n",
        ),
    ];
    for files in [java, kotlin] {
        let capabilities = json!({"textDocument": {"definition": {"linkSupport": true}}});
        let a_text = files[0].1;
        let (mut client, _workspace, uris) = session_on(&files, capabilities).await;
        for (id, needle, target) in [(2, "Maven", &uris[1]), (3, "Gradle", &uris[2])] {
            let found = client
                .request(
                    id,
                    "textDocument/definition",
                    json!({"textDocument": {"uri": uris[0]}, "position": position(a_text, needle)}),
                )
                .await;
            assert_eq!(found["result"][0]["targetUri"], json!(target), "{found}");
        }
    }
}

/// REQ-7421, REQ-7028: definition reaches a class under a source root the
/// project model declares generated, wherever the root lies.
#[tokio::test]
async fn definition_reaches_a_declared_generated_root_in_a_synced_workspace() {
    for (language, a, a_text, emitted, emitted_text) in [
        (
            "java",
            "java/A.java",
            "class A { Emitted e; }\n",
            "emitted/Emitted.java",
            "class Emitted {}\n",
        ),
        (
            "kotlin",
            "kotlin/A.kt",
            "class A(val e: Emitted)\n",
            "emitted/Emitted.kt",
            "class Emitted\n",
        ),
    ] {
        let workspace = tempfile::tempdir().unwrap();
        let model = json!({"version": 2,
            "model_features": vlie_sync_dispatch::MODEL_FEATURES,
            "build_files": {},
            "modules": [{
            "id": ":app", "path": ".",
            "source_roots": [
                {"path": language, "kind": "source", "language": language},
                {"path": "emitted", "kind": "source", "language": language, "generated": true}
            ]
        }]});
        std::fs::create_dir_all(workspace.path().join(".vlie")).unwrap();
        std::fs::write(
            workspace.path().join(".vlie/project.json"),
            model.to_string(),
        )
        .unwrap();
        let files = [(a, a_text), (emitted, emitted_text)];
        let capabilities = json!({"textDocument": {"definition": {"linkSupport": true}}});
        let (mut client, _workspace, uris) = session_in(workspace, &files, capabilities).await;
        let found = client
            .request(
                2,
                "textDocument/definition",
                json!({"textDocument": {"uri": uris[0]}, "position": position(a_text, "Emitted")}),
            )
            .await;
        assert_eq!(found["result"][0]["targetUri"], json!(uris[1]), "{found}");
    }
}

/// REQ-9928, ADR-0462: definition, workspace symbols and document symbols
/// name one declaration by one selection, its name, and a definition link
/// starts from the name the request was made on.
async fn one_declaration_one_selection(file: &str, text: &str, call: (u32, u32)) {
    let capabilities = json!({"textDocument": {
        "definition": {"linkSupport": true},
        "documentSymbol": {"hierarchicalDocumentSymbolSupport": true}
    }});
    let (mut client, _workspace, uris) = session_on(&[(file, text)], capabilities).await;
    let a_uri = &uris[0];
    let (line, character) = call;
    let found = client
        .request(
            2,
            "textDocument/definition",
            json!({"textDocument": {"uri": a_uri}, "position": {"line": line, "character": character + 1}}),
        )
        .await;
    let link = &found["result"][0];
    assert_eq!(
        link["originSelectionRange"],
        json!({"start": {"line": line, "character": character},
               "end": {"line": line, "character": character + 5}}),
        "{found}"
    );
    let selection = link["targetSelectionRange"].clone();
    let outline = client
        .request(
            3,
            "textDocument/documentSymbol",
            json!({"textDocument": {"uri": a_uri}}),
        )
        .await;
    let member = outline["result"][0]["children"]
        .as_array()
        .and_then(|children| children.iter().find(|c| c["name"] == "count"))
        .cloned()
        .unwrap_or_else(|| panic!("{outline}"));
    assert_eq!(member["selectionRange"], selection, "{outline}");
    let symbols = client
        .request(4, "workspace/symbol", json!({"query": "count"}))
        .await;
    let symbol = symbols["result"]
        .as_array()
        .and_then(|found| found.iter().find(|s| s["name"] == "count"))
        .cloned()
        .unwrap_or_else(|| panic!("{symbols}"));
    assert_eq!(symbol["location"]["range"], selection, "{symbols}");
}

#[tokio::test]
async fn a_java_declaration_has_one_selection() {
    one_declaration_one_selection(
        "A.java",
        "class A {\n  int count() { return 0; }\n  int f() { return count(); }\n}\n",
        (2, 19),
    )
    .await;
}

#[tokio::test]
async fn a_kotlin_declaration_has_one_selection() {
    one_declaration_one_selection(
        "A.kt",
        "class A {\n  fun count() = 0\n  fun f() = count()\n}\n",
        (2, 12),
    )
    .await;
}

/// REQ-9924, ADR-0458: every document request answers on a library
/// document, by its `vlie-lib` URI or by its extracted copy, which a client
/// opens without the copy becoming workspace source. `user` names a library
/// type at `type_name`, and `declared` is how its document declares it.
async fn every_request_answers_on_a_library_document(
    language: &str,
    user: (&str, &str),
    type_name: &str,
    declared: &str,
    content: bool,
) {
    let workspace = tempfile::tempdir().unwrap();
    // The extracted copies go under the test's own directory, never the
    // user's cache. The server reads the directory from the environment
    // alone, so the test sets the process's.
    // SAFETY: the test needs nextest's process per test: no other test's
    // thread runs in this process to read or write the environment, and
    // this one sets the variable before the server starts any thread that
    // reads it. Under `cargo test`, which runs tests as threads of one
    // process, the write would race the others and leak into them.
    unsafe { std::env::set_var("XDG_CACHE_HOME", workspace.path().join("cache")) };
    let a = workspace.path().join(user.0);
    std::fs::write(&a, user.1).unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path());
    let a_uri = vlie_lsp::uri::from_path(&a).0;
    let (mut client, _server) = start();
    let mut capabilities = json!({"textDocument": {
        "documentSymbol": {"hierarchicalDocumentSymbolSupport": true},
        "codeAction": {"codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["quickfix"]}}}
    }});
    if content {
        capabilities["workspace"] = json!({"textDocumentContent": {}});
    }
    client
        .request(
            1,
            "initialize",
            json!({"processId": null, "rootUri": root.0, "capabilities": capabilities}),
        )
        .await;
    client.notify("initialized", json!({})).await;
    client
        .notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": a_uri, "languageId": language, "version": 1, "text": user.1}}),
        )
        .await;
    let at = user.1.find(type_name).unwrap();
    let found = client
        .request(
            2,
            "textDocument/definition",
            json!({"textDocument": {"uri": a_uri}, "position": {"line": 0, "character": at}}),
        )
        .await;
    let target = found["result"][0]["uri"]
        .as_str()
        .unwrap_or_else(|| panic!("{found}"))
        .to_owned();
    let text = if content {
        assert!(target.starts_with("vlie-lib:///"), "{target}");
        let fetched = client
            .request(3, "workspace/textDocumentContent", json!({"uri": target}))
            .await;
        fetched["result"]["text"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    } else {
        assert!(target.starts_with("file://"), "{target}");
        let path = vlie_lsp::uri::to_path(&gen_lsp_types::Uri(target.clone())).unwrap();
        let text = std::fs::read_to_string(path).unwrap();
        // An editor opens the copy it was sent; the server keeps it out
        // of the workspace.
        client
            .notify(
                "textDocument/didOpen",
                json!({"textDocument": {"uri": target, "languageId": language, "version": 1, "text": text}}),
            )
            .await;
        text
    };
    let offset =
        text.find(declared).unwrap_or_else(|| panic!("{text}")) + declared.len() - type_name.len();
    let line = text[..offset].matches('\n').count();
    let character = offset - text[..offset].rfind('\n').map_or(0, |n| n + 1);
    let document = json!({"uri": target});
    let position = json!({"line": line, "character": character});
    let at = json!({"textDocument": document, "position": position});
    let requests = [
        (
            "textDocument/documentSymbol",
            json!({"textDocument": document}),
            true,
        ),
        (
            "textDocument/foldingRange",
            json!({"textDocument": document}),
            true,
        ),
        (
            "textDocument/selectionRange",
            json!({"textDocument": document, "positions": [position]}),
            true,
        ),
        ("textDocument/documentHighlight", at.clone(), true),
        (
            "textDocument/documentLink",
            json!({"textDocument": document}),
            false,
        ),
        ("textDocument/linkedEditingRange", at.clone(), false),
        (
            "textDocument/semanticTokens/full",
            json!({"textDocument": document}),
            true,
        ),
        ("textDocument/hover", at.clone(), true),
        ("textDocument/definition", at.clone(), true),
        (
            "textDocument/references",
            json!({"textDocument": document, "position": position, "context": {"includeDeclaration": true}}),
            true,
        ),
        ("textDocument/moniker", at.clone(), true),
        ("textDocument/prepareTypeHierarchy", at.clone(), true),
        ("textDocument/completion", at.clone(), false),
        ("textDocument/signatureHelp", at.clone(), false),
        (
            "textDocument/codeAction",
            json!({"textDocument": document, "range": {"start": position, "end": position}, "context": {"diagnostics": []}}),
            false,
        ),
    ];
    for (id, (method, params, answers)) in requests.into_iter().enumerate() {
        let response = client.request(10 + id as i64, method, params).await;
        assert!(response.get("error").is_none(), "{method}: {response}");
        if answers {
            let result = &response["result"];
            assert!(
                !result.is_null() && result.as_array().is_none_or(|a| !a.is_empty()),
                "{method} answers nothing: {response}"
            );
        }
    }
    let renamed = client
        .request(
            40,
            "textDocument/rename",
            json!({"textDocument": document, "position": position, "newName": "Other"}),
        )
        .await;
    assert!(renamed.get("error").is_some(), "{renamed}");
}

#[tokio::test]
async fn every_request_answers_on_a_jdk_document() {
    if lacks("a JDK", vlie_binary_archives::detect_jdk().path().is_some()) {
        return;
    }
    let user = ("A.java", "class A { String s; }\n");
    every_request_answers_on_a_library_document("java", user, "String", "class String", true).await;
}

#[tokio::test]
async fn every_request_answers_on_an_extracted_jdk_copy() {
    if lacks("a JDK", vlie_binary_archives::detect_jdk().path().is_some()) {
        return;
    }
    let user = ("A.java", "class A { String s; }\n");
    every_request_answers_on_a_library_document("java", user, "String", "class String", false)
        .await;
}

#[tokio::test]
async fn every_request_answers_on_a_kotlin_library_document() {
    if lacks(
        "the Kotlin standard library",
        vlie_binary_archives::detect_kotlin_stdlib().is_some(),
    ) {
        return;
    }
    let user = ("A.kt", "class A { val p: Pair<Int, Int>? = null }\n");
    every_request_answers_on_a_library_document("kotlin", user, "Pair", "class Pair", true).await;
}

/// ADR-0448: definition on `String.format`, in a client that fetches
/// content, returns a `vlie-lib` URI whose content holds the declaration at
/// the returned range. A machine without a JDK has no `String` to go to.
#[tokio::test]
async fn definition_into_the_jdk_opens_library_content() {
    if lacks("a JDK", vlie_binary_archives::detect_jdk().path().is_some()) {
        return;
    }
    let workspace = tempfile::tempdir().unwrap();
    let a = workspace.path().join("A.java");
    let a_text = "class A { String f() { return String.format(\"%d\", 1); } }\n";
    std::fs::write(&a, a_text).unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path());
    let a_uri = vlie_lsp::uri::from_path(&a).0;
    let (mut client, _server) = start();
    let initialized = client
        .request(
            1,
            "initialize",
            json!({"processId": null, "rootUri": root.0, "capabilities": {
                "workspace": {"textDocumentContent": {}},
                "textDocument": {"definition": {"linkSupport": true}}
            }}),
        )
        .await;
    assert_eq!(
        initialized["result"]["capabilities"]["workspace"]["textDocumentContent"]["schemes"],
        json!(["vlie-lib"]),
        "{initialized}"
    );
    client.notify("initialized", json!({})).await;
    client
        .notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": a_uri, "languageId": "java", "version": 1, "text": a_text}}),
        )
        .await;

    let at = a_text.find("format").unwrap();
    let found = client
        .request(
            2,
            "textDocument/definition",
            json!({"textDocument": {"uri": a_uri}, "position": {"line": 0, "character": at}}),
        )
        .await;
    let link = &found["result"][0];
    let target = link["targetUri"].as_str().unwrap_or_default().to_owned();
    assert!(
        target.starts_with("vlie-lib:///") && target.ends_with("/java/lang/String.java"),
        "{found}"
    );
    let content = client
        .request(3, "workspace/textDocumentContent", json!({"uri": target}))
        .await;
    let text = content["result"]["text"].as_str().unwrap_or_default();
    let range = &link["targetSelectionRange"];
    let line = text
        .lines()
        .nth(range["start"]["line"].as_u64().unwrap() as usize)
        .unwrap_or_else(|| panic!("{content}"));
    let start = range["start"]["character"].as_u64().unwrap() as usize;
    let end = range["end"]["character"].as_u64().unwrap() as usize;
    // The selection is the declared name; the line is ASCII in both the
    // source and a rendered stub, so UTF-16 columns are byte columns.
    assert_eq!(&line[start..end], "format", "{line}");

    // A client may omit the empty authority; the server reads the same
    // document, and an invalid address is still invalid params.
    let omitted = target.replacen("vlie-lib:///", "vlie-lib:/", 1);
    let again = client
        .request(30, "workspace/textDocumentContent", json!({"uri": omitted}))
        .await;
    assert_eq!(again["result"]["text"].as_str(), Some(text), "{again}");
    let hover_omitted = client
        .request(
            31,
            "textDocument/hover",
            json!({"textDocument": {"uri": omitted}, "position": range["start"]}),
        )
        .await;
    assert!(hover_omitted["result"].is_object(), "{hover_omitted}");
    let host = target.replacen("vlie-lib:///", "vlie-lib://host/", 1);
    let refused = client
        .request(32, "workspace/textDocumentContent", json!({"uri": host}))
        .await;
    assert_eq!(refused["error"]["code"], -32602, "{refused}");

    // SPC-0280: requests on the library document answer from the library.
    let hover = client
        .request(
            4,
            "textDocument/hover",
            json!({"textDocument": {"uri": target}, "position": range["start"]}),
        )
        .await;
    let shown = hover["result"]["contents"]["value"]
        .as_str()
        .unwrap_or_default();
    assert!(shown.contains("format"), "{hover}");
    let lenses = lenses_of(&mut client, 33, &target).await;
    let lens = lenses
        .iter()
        .find(|lens| lens["range"]["start"] == range["start"])
        .unwrap_or_else(|| panic!("missing library lens at {range}"));
    assert_eq!(lens["command"]["title"], "1 reference", "{lens}");
    assert_eq!(lens["command"]["arguments"][2][0]["uri"], a_uri);
    let resolved = client.request(36, "codeLens/resolve", lens.clone()).await;
    assert_eq!(resolved["result"]["command"], lens["command"], "{resolved}");
    let prepared = client
        .request(
            34,
            "textDocument/prepareCallHierarchy",
            json!({
                "textDocument": {"uri": target}, "position": range["start"]
            }),
        )
        .await;
    let item = &prepared["result"][0];
    assert_eq!(item["name"], "format", "{prepared}");
    let incoming = client
        .request(35, "callHierarchy/incomingCalls", json!({"item": item}))
        .await;
    let calls = incoming["result"]
        .as_array()
        .unwrap_or_else(|| panic!("{incoming}"));
    assert_eq!(calls.len(), 1, "{incoming}");
    assert_eq!(calls[0]["from"]["name"], "f");
    assert_eq!(calls[0]["from"]["uri"], a_uri);

    let header = text.find("class String").unwrap();
    let comparable = header + text[header..].find("Comparable").unwrap();
    let line = text[..comparable].matches('\n').count();
    let character = comparable - text[..comparable].rfind('\n').map_or(0, |n| n + 1);
    let onward = client
        .request(
            5,
            "textDocument/definition",
            json!({"textDocument": {"uri": target}, "position": {"line": line, "character": character}}),
        )
        .await;
    assert!(
        onward["result"][0]["targetUri"]
            .as_str()
            .is_some_and(|u| u.ends_with("/java/lang/Comparable.java")),
        "{onward}"
    );

    let missing = client
        .request(
            6,
            "workspace/textDocumentContent",
            json!({"uri": "vlie-lib:///00/../../etc/passwd.java"}),
        )
        .await;
    assert_eq!(missing["error"]["code"], -32602, "{missing}");

    // A well-formed address of a class the archive lacks is invalid params
    // in either spelling.
    let absent = omitted.replace("/java/lang/String.java", "/java/lang/NoSuchClassHere.java");
    let absent = client
        .request(7, "workspace/textDocumentContent", json!({"uri": absent}))
        .await;
    assert_eq!(absent["error"]["code"], -32602, "{absent}");
}

/// ADR-0448: a reload that finds the source archive the model names for a
/// dependency sends one refresh for the stub document the client was
/// served, whose content is then the source (REQ-9875).
#[tokio::test]
async fn a_new_source_archive_refreshes_a_served_stub() {
    source_archive_refreshes_a_stub("java", "A.java", "class A { com.example.Dog dog; }\n").await;
}

/// REQ-9930: the same for a stub a Kotlin file led to.
#[tokio::test]
async fn a_new_source_archive_refreshes_a_stub_a_kotlin_file_led_to() {
    source_archive_refreshes_a_stub(
        "kotlin",
        "A.kt",
        "class A { val dog: com.example.Dog? = null }\n",
    )
    .await;
}

/// Lead from `a_text`, a `language` file named `file`, to a library stub,
/// then sync a source archive that replaces it, and expect its refresh.
async fn source_archive_refreshes_a_stub(language: &str, file: &str, a_text: &str) {
    let workspace = tempfile::tempdir().unwrap();
    let libs = workspace.path().join("libs");
    std::fs::create_dir_all(&libs).unwrap();
    let jar = libs.join("fixtures.jar");
    std::fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../vlie-binary-library-tests/tests/fixtures/java-fixtures.jar"
        ),
        &jar,
    )
    .unwrap();
    // Gradle keeps a sources jar in another directory than its binary.
    let sources = workspace.path().join("elsewhere").join("fixtures-src.jar");
    let model = json!({"version": 2,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "modules": [{
        "id": ":app",
        "path": ".",
        "source_roots": [{"path": "src", "kind": "source", "language": language}],
        "dependencies": [{
            "id": "g:fixtures:1", "group": "g", "artifact": "fixtures", "version": "1",
            "path": jar.to_string_lossy(), "source_path": sources.to_string_lossy()
        }]
    }]});
    std::fs::create_dir_all(workspace.path().join(".vlie")).unwrap();
    std::fs::write(
        workspace.path().join(".vlie/project.json"),
        model.to_string(),
    )
    .unwrap();
    let src = workspace.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    let a = src.join(file);
    std::fs::write(&a, a_text).unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path());
    let a_uri = vlie_lsp::uri::from_path(&a).0;
    let (mut client, _server) = start();
    client
        .request(
            1,
            "initialize",
            json!({"processId": null, "rootUri": root.0, "capabilities": {
                "workspace": {"textDocumentContent": {}}
            }}),
        )
        .await;
    client.notify("initialized", json!({})).await;
    client
        .notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": a_uri, "languageId": language, "version": 1, "text": a_text}}),
        )
        .await;
    let at = a_text.find("Dog").unwrap();
    let found = client
        .request(
            2,
            "textDocument/definition",
            json!({"textDocument": {"uri": a_uri}, "position": {"line": 0, "character": at}}),
        )
        .await;
    let target = found["result"][0]["uri"]
        .as_str()
        .unwrap_or_else(|| panic!("{found}"))
        .to_owned();
    assert!(target.ends_with("/com/example/Dog.java"), "{found}");
    // The client may omit the empty authority; the refresh still names the
    // canonical address.
    let omitted = target.replacen("vlie-lib:///", "vlie-lib:/", 1);
    assert_ne!(omitted, target, "{found}");
    let stub = client
        .request(3, "workspace/textDocumentContent", json!({"uri": omitted}))
        .await;
    assert!(
        stub["result"]["text"]
            .as_str()
            .is_some_and(|t| t.contains("generated by Vlie")),
        "{stub}"
    );

    std::fs::create_dir_all(sources.parent().unwrap()).unwrap();
    let mut archive = zip::ZipWriter::new(std::fs::File::create(&sources).unwrap());
    archive
        .start_file("module-info.java", zip::write::SimpleFileOptions::default())
        .unwrap();
    std::io::Write::write_all(&mut archive, b"/** A dog. */").unwrap();
    archive
        .start_file(
            "com/example/Dog.java",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
    std::io::Write::write_all(
        &mut archive,
        b"package com.example;\n\n/** A dog. */\npublic class Dog extends Animal {}\n",
    )
    .unwrap();
    archive.finish().unwrap();
    // A folder change reindexes the workspace, as a finished sync does.
    // A refusal, or an acknowledgement without a new fetch, does not
    // establish that the client now has the new library text.
    client
        .withheld
        .push("workspace/textDocumentContent/refresh".into());
    for attempt in 0..3 {
        client
            .notify(
                "workspace/didChangeWorkspaceFolders",
                json!({"event": {"added": [], "removed": []}}),
            )
            .await;
        let refresh = client
            .server_request("workspace/textDocumentContent/refresh")
            .await;
        assert_eq!(refresh["params"]["uri"], json!(target), "{refresh}");
        if attempt == 0 {
            client.fail(&refresh);
        } else {
            client.answer(&refresh, &Value::Null);
        }
    }
    let source = client
        .request(4, "workspace/textDocumentContent", json!({"uri": target}))
        .await;
    assert!(
        source["result"]["text"]
            .as_str()
            .is_some_and(|t| t.contains("/** A dog. */")),
        "{source}"
    );
    let hits = client
        .request(
            5,
            "vlie/textSearch",
            json!({
                "pattern":"A dog[.]|class Dog", "scope":"workspaceAndDeps", "limit":2
            }),
        )
        .await;
    assert_eq!(
        hits["result"],
        json!([{"uri":target, "range":{
            "start":{"line":2,"character":4}, "end":{"line":2,"character":10}
        }}, {"uri":target, "range":{
            "start":{"line":3,"character":7}, "end":{"line":3,"character":16}
        }}]),
        "{hits}"
    );
}

/// SPC-0370, REQ-8756, REQ-8770, ADR-0454: an unresolved Java type offers
/// its import as a `quickfix` with no edit, and resolving the action gives
/// the transaction's edit.
#[tokio::test]
async fn an_unresolved_java_type_offers_an_import_action() {
    let text = import_action_round_trip(
        "java",
        ("p/Helper.java", "package p;\npublic class Helper {}\n"),
        ("A.java", "class A { Helper h; }\n"),
        11,
    )
    .await;
    assert_eq!(text, "import p.Helper;\n\n");
}

/// REQ-9930: the same for an unresolved Kotlin type, whose import has no
/// semicolon.
#[tokio::test]
async fn an_unresolved_kotlin_type_offers_an_import_action() {
    let text = import_action_round_trip(
        "kotlin",
        ("p/Helper.kt", "package p\n\nclass Helper\n"),
        ("A.kt", "class A { val h: Helper? = null }\n"),
        18,
    )
    .await;
    assert!(
        text.contains("import p.Helper") && !text.contains(';'),
        "{text:?}"
    );
}

/// List the code actions at `character` of the user file's first line,
/// expect one import action with no edit, resolve it and return the text it
/// inserts.
async fn import_action_round_trip(
    language: &str,
    helper: (&str, &str),
    user: (&str, &str),
    character: u32,
) -> String {
    let (action, resolved) = action_round_trip(
        language,
        helper,
        user,
        character,
        "Import 'p.Helper'",
        RESOLVING,
        None,
    )
    .await;
    assert!(action.get("edit").is_none(), "{action}");
    first_new_text(&resolved)
}

/// The text the first edit of a resolved action's `WorkspaceEdit` inserts.
fn first_new_text(resolved: &serde_json::Value) -> String {
    resolved["result"]["edit"]["changes"]
        .as_object()
        .and_then(|changes| changes.values().next())
        .and_then(|edits| edits[0]["newText"].as_str())
        .unwrap_or_else(|| panic!("{resolved}"))
        .to_owned()
}

/// A client that keeps an action's data and resolves its edit.
const RESOLVING: &str = r#"{
    "dataSupport": true,
    "resolveSupport": {"properties": ["edit"]},
    "codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["quickfix"]}}
}"#;

/// Open the user file, list the code actions at `character` of its first
/// line for a client with the code action capabilities `caps`, and take the
/// one titled `title`. When `edited` is given, replace the file's text with
/// it before resolving, as an editor does when the user types between the
/// two requests. Returns the listed action and the resolve response.
async fn action_round_trip(
    language: &str,
    helper: (&str, &str),
    user: (&str, &str),
    character: u32,
    title: &str,
    caps: &str,
    edited: Option<&str>,
) -> (serde_json::Value, serde_json::Value) {
    let caps = serde_json::from_str::<serde_json::Value>(caps).unwrap();
    // An editor asks for actions once the diagnostic is shown.
    let mut session = ActionSession::open(language, &[helper], user, caps).await;
    let at = json!({"line": 0, "character": character});
    let listed = session.list(2, at, None).await;
    let action = listed["result"]
        .as_array()
        .and_then(|actions| actions.iter().find(|a| a["title"] == title))
        .cloned()
        .unwrap_or_else(|| panic!("no action {title:?} in {listed}"));
    assert_eq!(action["kind"], "quickfix");
    if let Some(edited) = edited {
        session
            .client
            .notify(
                "textDocument/didChange",
                json!({
                    "textDocument": {"uri": session.uri, "version": 2},
                    "contentChanges": [{"text": edited}]
                }),
            )
            .await;
    }
    let resolved = session
        .client
        .request(3, "codeAction/resolve", action.clone())
        .await;
    (action, resolved)
}

/// Open `user` beside `files` in a workspace with a project model, wait
/// for its diagnostics, and list the code actions at `character` of its
/// first line. Returns the diagnostics the client was sent and the actions.
async fn shown_and_listed(
    language: &str,
    files: &[(&str, &str)],
    user: (&str, &str),
    character: u32,
) -> (serde_json::Value, serde_json::Value) {
    let caps = serde_json::from_str::<serde_json::Value>(RESOLVING).unwrap();
    let mut session = ActionSession::open(language, files, user, caps).await;
    let at = json!({"line": 0, "character": character});
    let listed = session.list(2, at, None).await;
    (session.shown.clone(), listed)
}

/// A session with one user file open and its diagnostics shown, for code
/// action requests.
struct ActionSession {
    client: TestClient,
    _server: tokio::task::JoinHandle<i32>,
    _workspace: tempfile::TempDir,
    uri: String,
    text: String,
    shown: Value,
}

impl ActionSession {
    /// Open `user` beside `files` in a workspace with a project model, for
    /// a client with the code action capabilities `caps`, and wait for its
    /// diagnostics.
    async fn open(
        language: &str,
        files: &[(&str, &str)],
        user: (&str, &str),
        caps: Value,
    ) -> ActionSession {
        let capabilities = json!({"textDocument": {"codeAction": caps}});
        ActionSession::open_as(language, files, user, capabilities).await
    }

    /// Open as [`ActionSession::open`] does, for a client with the whole
    /// set of capabilities `capabilities`.
    async fn open_as(
        language: &str,
        files: &[(&str, &str)],
        user: (&str, &str),
        capabilities: Value,
    ) -> ActionSession {
        let workspace = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(workspace.path().join(".vlie")).unwrap();
        let model = json!({"version": 2,
            "model_features": vlie_sync_dispatch::MODEL_FEATURES,
            "build_files": {},
            "modules": [{
            "id": ":app", "path": ".",
            "source_roots": [{"path": ".", "kind": "source", "language": language}],
            "dependencies": []
        }]});
        std::fs::write(
            workspace.path().join(".vlie/project.json"),
            model.to_string(),
        )
        .unwrap();
        for (path, text) in files {
            let path = workspace.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let a = workspace.path().join(user.0);
        std::fs::write(&a, user.1).unwrap();
        let root = vlie_lsp::uri::from_path(workspace.path());
        let a_uri = vlie_lsp::uri::from_path(&a).0;
        let (mut client, server) = start();
        client
            .request(
                1,
                "initialize",
                json!({"processId": null, "rootUri": root.0, "capabilities": capabilities}),
            )
            .await;
        client.notify("initialized", json!({})).await;
        client
            .notify(
                "textDocument/didOpen",
                json!({"textDocument": {"uri": a_uri, "languageId": language, "version": 1, "text": user.1}}),
            )
            .await;
        let deadline = deadline();
        let shown = loop {
            let pushed = client
                .notification_by("textDocument/publishDiagnostics", deadline)
                .await;
            if pushed["params"]["uri"] == json!(a_uri)
                && pushed["params"]["diagnostics"]
                    .as_array()
                    .is_some_and(|d| !d.is_empty())
            {
                break pushed["params"]["diagnostics"].clone();
            }
        };
        ActionSession {
            client,
            _server: server,
            _workspace: workspace,
            uri: a_uri.to_string(),
            text: user.1.to_owned(),
            shown,
        }
    }

    /// The code actions at `at` of the kinds `only`, every kind when it's
    /// `None`.
    async fn list(&mut self, id: i64, at: Value, only: Option<&[&str]>) -> Value {
        self.list_triggered(id, at, only, None).await
    }

    /// The code actions at `at` of the kinds `only`, for a request with
    /// trigger kind `trigger`: 1 when the user asked, 2 when the editor did.
    async fn list_triggered(
        &mut self,
        id: i64,
        at: Value,
        only: Option<&[&str]>,
        trigger: Option<u32>,
    ) -> Value {
        let mut context = json!({"diagnostics": []});
        if let Some(only) = only {
            context["only"] = json!(only);
        }
        if let Some(trigger) = trigger {
            context["triggerKind"] = json!(trigger);
        }
        self.client
            .request(
                id,
                "textDocument/codeAction",
                json!({
                    "textDocument": {"uri": self.uri},
                    "range": {"start": at, "end": at},
                    "context": context
                }),
            )
            .await
    }

    /// The user file's text once `action`, resolved, is applied to it.
    async fn applied(&mut self, id: i64, action: &Value) -> String {
        let resolved = self
            .client
            .request(id, "codeAction/resolve", action.clone())
            .await;
        let edits = resolved["result"]["edit"]["changes"][&self.uri]
            .as_array()
            .cloned()
            .unwrap_or_else(|| panic!("{resolved}"));
        let offset = |position: &Value| {
            let line = position["line"].as_u64().unwrap() as usize;
            let character = position["character"].as_u64().unwrap() as usize;
            let start: usize = self
                .text
                .split_inclusive('\n')
                .take(line)
                .map(str::len)
                .sum();
            start + character
        };
        let mut ranged: Vec<(usize, usize, String)> = edits
            .iter()
            .map(|edit| {
                (
                    offset(&edit["range"]["start"]),
                    offset(&edit["range"]["end"]),
                    edit["newText"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        ranged.sort_by_key(|(start, end, _)| std::cmp::Reverse((*start, *end)));
        let mut text = self.text.clone();
        for (start, end, new_text) in ranged {
            text.replace_range(start..end, &new_text);
        }
        text
    }
}

/// The action titled `title` in a code action response.
fn action_titled(listed: &Value, title: &str) -> Value {
    listed["result"]
        .as_array()
        .and_then(|actions| actions.iter().find(|a| a["title"] == title))
        .cloned()
        .unwrap_or_else(|| panic!("no action {title:?} in {listed}"))
}

mod diagnostic_code_actions;

/// A client cannot move a published fix or invent a trigger (REQ-1462,
/// REQ-1467), in Java and Kotlin.
#[tokio::test]
async fn a_stale_client_diagnostic_offers_no_code_action() {
    for (language, unused, unresolved, user, helper) in [
        (
            "java",
            "J50001",
            "J06007",
            ("A.java", "import p.Helper;\nclass A {}\n"),
            ("p/Helper.java", "package p; public class Helper {}"),
        ),
        (
            "kotlin",
            "K50001",
            "K06001",
            ("A.kt", "import p.Helper\nclass A {}\n"),
            ("p/Helper.kt", "package p\n\nclass Helper\n"),
        ),
    ] {
        let caps = serde_json::from_str(RESOLVING).unwrap();
        let mut session = ActionSession::open(language, &[helper], user, caps).await;
        assert_eq!(session.shown.as_array().unwrap().len(), 1, "{language}");
        assert_eq!(session.shown[0]["code"], unused);
        let at = position(user.1, "A {}");
        let range = json!({"start": at, "end": {"line": 1, "character": 7}});
        let mut moved = session.shown[0].clone();
        moved["range"] = range.clone();
        let stale =
            json!({"code": unresolved, "message": "Unresolved type 'Helper'", "range": range});
        let listed = session
            .client
            .request(
                2,
                "textDocument/codeAction",
                json!({
                    "textDocument": {"uri": session.uri},
                    "range": range,
                    "context": {"diagnostics": [stale, moved], "only": ["quickfix"]}
                }),
            )
            .await;
        assert_eq!(listed["result"], json!([]), "{language}: {listed}");
        let real = session
            .list(3, position(user.1, "Helper"), Some(&["quickfix"]))
            .await;
        assert_eq!(real["result"].as_array().unwrap().len(), 1, "{language}");
        let action = action_titled(&real, "Remove unused import 'p.Helper'");
        assert_eq!(action["diagnostics"], session.shown);
        assert_eq!(session.applied(4, &action).await, "class A {}\n");
    }
}

/// REQ-9931, REQ-9932: organize imports and fix-all are source actions an
/// `only` request gets alone, and each edits the file as one transaction,
/// in Java and Kotlin.
#[tokio::test]
async fn organize_imports_and_fix_all_are_source_actions() {
    let java = [
        (
            "p/one/Helper.java",
            "package p.one;\npublic class Helper {}\n",
        ),
        (
            "p/two/Helper.java",
            "package p.two;\npublic class Helper {}\n",
        ),
        (
            "p/one/Single.java",
            "package p.one;\npublic class Single {}\n",
        ),
        ("q/Y.java", "package q;\npublic class Y {}\n"),
        ("q/Z.java", "package q;\npublic class Z {}\n"),
    ];
    let java_user =
        "import q.Z;\nimport q.Y;\nimport q.Z;\nclass A { Y y; Z z; Helper h; Single s; }\n";
    let kotlin = [
        ("p/one/Helper.kt", "package p.one\n\nclass Helper\n"),
        ("p/two/Helper.kt", "package p.two\n\nclass Helper\n"),
        ("p/one/Single.kt", "package p.one\n\nclass Single\n"),
        ("q/Y.kt", "package q\n\nclass Y\n"),
        ("q/Z.kt", "package q\n\nclass Z\n"),
    ];
    let kotlin_user = "import q.Z\nimport q.Y\nimport q.Z\nclass A(val y: Y, val z: Z, val h: Helper, val s: Single)\n";
    let cases = [
        (
            "java",
            java,
            ("A.java", java_user),
            // Java also adds the one missing import that has a single candidate.
            "import p.one.Single;\nimport q.Y;\nimport q.Z;\nclass A { Y y; Z z; Helper h; Single s; }\n",
            "import p.one.Single;\nimport q.Z;\nimport q.Y;\nimport q.Z;\nclass A { Y y; Z z; Helper h; Single s; }\n",
        ),
        (
            "kotlin",
            kotlin,
            ("A.kt", kotlin_user),
            "import q.Y\nimport q.Z\nclass A(val y: Y, val z: Z, val h: Helper, val s: Single)\n",
            "import p.one.Single\nimport q.Z\nimport q.Y\nimport q.Z\nclass A(val y: Y, val z: Z, val h: Helper, val s: Single)\n",
        ),
    ];
    for (language, files, user, organized, fixed) in cases {
        let caps = serde_json::from_str::<Value>(RESOLVING).unwrap();
        let mut session = ActionSession::open(language, &files, user, caps).await;
        let at = json!({"line": 0, "character": 0});
        let listed = session.list(2, at.clone(), Some(&["source"])).await;
        let kinds: Vec<&Value> = listed["result"]
            .as_array()
            .unwrap_or_else(|| panic!("{language}: {listed}"))
            .iter()
            .map(|a| &a["kind"])
            .collect();
        assert_eq!(
            kinds,
            [&json!("source.organizeImports"), &json!("source.fixAll")],
            "{language}: {listed}"
        );
        let organize = action_titled(&listed, "Organize imports");
        assert_eq!(session.applied(3, &organize).await, organized, "{language}");
        let fix_all = action_titled(&listed, "Fix all");
        assert_eq!(session.applied(4, &fix_all).await, fixed, "{language}");
        let listed = session.list(5, at.clone(), Some(&["source.fixAll"])).await;
        assert_eq!(
            listed["result"].as_array().map(Vec::len),
            Some(1),
            "{language}: {listed}"
        );
        let absent = session.list(6, at.clone(), Some(&[])).await;
        assert_eq!(absent["result"], json!([]), "{language}: {absent}");
        let unrelated = session.list(7, at, Some(&["source.fix"])).await;
        assert_eq!(unrelated["result"], json!([]), "{language}: {unrelated}");
        for action in [&organize, &fix_all] {
            assert!(action["title"].is_string());
            assert!(action["data"].is_object());
            assert!(action.get("edit").is_none());
            assert!(action.get("disabled").is_none());
            assert!(action.get("tags").is_none());
        }
        let mut malformed = organize;
        malformed["data"] = json!({"v": 0});
        let resolved = session
            .client
            .request(8, "codeAction/resolve", malformed.clone())
            .await;
        assert_eq!(resolved["result"], malformed);
    }
}

/// REQ-9930, REQ-9931, REQ-9932: organize imports and fix-all remove the
/// unused imports, in Java and Kotlin.
#[tokio::test]
async fn organize_imports_and_fix_all_remove_unused_imports() {
    for (language, helper, user, expected) in [
        (
            "java",
            ("p/Helper.java", "package p;\npublic class Helper {}\n"),
            ("A.java", "import p.Helper;\nclass A {}\n"),
            "class A {}\n",
        ),
        (
            "kotlin",
            ("p/Helper.kt", "package p\n\nclass Helper\n"),
            ("A.kt", "import p.Helper\nclass A {}\n"),
            "class A {}\n",
        ),
    ] {
        let caps = serde_json::from_str(RESOLVING).unwrap();
        let mut session = ActionSession::open(language, &[helper], user, caps).await;
        let at = json!({"line": 0, "character": 0});
        let listed = session.list(2, at, Some(&["source"])).await;
        for (id, title) in [(3, "Organize imports"), (4, "Fix all")] {
            let action = action_titled(&listed, title);
            assert_eq!(
                session.applied(id, &action).await,
                expected,
                "{language}: {title}"
            );
        }
    }
}

/// REQ-9940: a request the editor sends on its own with no `only` gets
/// quickfix code actions and no source action, and one naming a source kind gets
/// it, in Java and Kotlin.
#[tokio::test]
async fn an_automatic_request_gets_no_source_action() {
    let cases = [
        (
            "java",
            [("q/Y.java", "package q;\npublic class Y {}\n")],
            (
                "A.java",
                "import q.Y;\nimport q.Y;\nclass A { Y y; Helper h; }\n",
            ),
        ),
        (
            "kotlin",
            [("q/Y.kt", "package q\n\nclass Y\n")],
            (
                "A.kt",
                "import q.Y\nimport q.Y\nclass A(val y: Y, val h: Helper)\n",
            ),
        ),
    ];
    for (language, files, user) in cases {
        let caps = serde_json::from_str::<Value>(RESOLVING).unwrap();
        let mut session = ActionSession::open(language, &files, user, caps).await;
        let at = json!({"line": 0, "character": 0});
        let kinds = |listed: &Value| -> Vec<String> {
            listed["result"]
                .as_array()
                .unwrap_or_else(|| panic!("{listed}"))
                .iter()
                .map(|a| a["kind"].as_str().unwrap().to_owned())
                .collect()
        };
        let invoked = session.list_triggered(2, at.clone(), None, Some(1)).await;
        assert!(
            kinds(&invoked).contains(&"source.organizeImports".to_owned()),
            "{language}: {invoked}"
        );
        let automatic = session.list_triggered(3, at.clone(), None, Some(2)).await;
        assert!(
            kinds(&automatic).iter().all(|k| !k.starts_with("source")),
            "{language}: {automatic}"
        );
        let on_save = session
            .list_triggered(4, at, Some(&["source.organizeImports"]), Some(2))
            .await;
        assert_eq!(kinds(&on_save), ["source.organizeImports"], "{language}");
    }
}

/// REQ-9941, REQ-9871: a client that can't resolve an edit but applies
/// one gets each action as a command, which sends the edit through
/// `workspace/applyEdit`, and the user is told when the client rejects it,
/// in Java and Kotlin.
#[tokio::test]
async fn an_action_without_resolve_runs_as_a_command_that_applies_its_edit() {
    let cases = [
        (
            "java",
            [("p/Single.java", "package p;\npublic class Single {}\n")],
            ("A.java", "class A { Single s; }\n"),
            "import p.Single;\n\n",
        ),
        (
            "kotlin",
            [("p/Single.kt", "package p\n\nclass Single\n")],
            ("A.kt", "class A(val s: Single)\n"),
            "import p.Single\n\n",
        ),
    ];
    for (language, files, user, import) in cases {
        let capabilities = json!({
            "workspace": {"applyEdit": true},
            "textDocument": {"codeAction": {"codeActionLiteralSupport": {
                "codeActionKind": {"valueSet": ["quickfix", "source"]}
            }}}
        });
        let mut session = ActionSession::open_as(language, &files, user, capabilities).await;
        let listed = session.list(2, position(user.1, "Single"), None).await;
        let action = action_titled(&listed, "Import 'p.Single'");
        assert!(action.get("edit").is_none(), "{language}: {action}");
        let command = &action["command"];
        assert_eq!(
            command["command"], "vlie.applyCodeAction",
            "{language}: {action}"
        );
        session.client.answers.push((
            "workspace/applyEdit".to_owned(),
            json!({"applied": false, "failureReason": "the file is read-only"}),
        ));
        let ran = session
            .client
            .request(
                3,
                "workspace/executeCommand",
                json!({"command": command["command"], "arguments": command["arguments"]}),
            )
            .await;
        assert_eq!(ran["result"], Value::Null, "{language}: {ran}");
        let applied = session
            .client
            .skipped
            .iter()
            .find(|m| m["method"] == "workspace/applyEdit")
            .cloned()
            .unwrap_or_else(|| panic!("{language}: no workspace/applyEdit"));
        assert_eq!(
            applied["params"]["label"], "Import 'p.Single'",
            "{language}"
        );
        let edits = &applied["params"]["edit"]["changes"][&session.uri];
        assert_eq!(edits[0]["newText"], import, "{language}: {applied}");
        let told = session.client.notification("window/showMessage").await;
        let message = told["params"]["message"].as_str().unwrap();
        assert!(
            message.contains("the file is read-only"),
            "{language}: {told}"
        );
    }
}

/// REQ-3313: an import quickfix code action resolves in a project whose `[format]`
/// settings set two-space indentation, in Java and Kotlin. An import has no
/// indentation, so its text is the same as without settings; the test
/// drives the resolved settings through the whole resolve path.
#[tokio::test]
async fn a_code_action_resolves_in_a_two_space_project() {
    let cases = [
        (
            "java",
            "p/Single.java",
            "package p;\npublic class Single {}\n",
            ("A.java", "class A { Single s; }\n"),
            "import p.Single;\n\n",
        ),
        (
            "kotlin",
            "p/Single.kt",
            "package p\n\nclass Single\n",
            ("A.kt", "class A(val s: Single)\n"),
            "import p.Single\n\n",
        ),
    ];
    for (language, path, helper, user, import) in cases {
        let files = [
            (path, helper),
            (".vlie.toml", "[format]\nindent_width = 2\n"),
        ];
        let caps = serde_json::from_str::<Value>(RESOLVING).unwrap();
        let mut session = ActionSession::open(language, &files, user, caps).await;
        let listed = session.list(2, position(user.1, "Single"), None).await;
        let action = action_titled(&listed, "Import 'p.Single'");
        let resolved = session
            .client
            .request(3, "codeAction/resolve", action.clone())
            .await;
        assert_eq!(first_new_text(&resolved), import, "{language}: {resolved}");
    }
}

/// REQ-3313: organize imports orders the block by the `static_imports` and
/// `alias_imports` settings of the file's language table, and a block it
/// organized is offered no more.
#[tokio::test]
async fn organize_imports_follows_the_import_settings_of_the_project() {
    let cases = [
        (
            "java",
            vec![
                (
                    "q/Y.java",
                    "package q;\npublic class Y { public static int y = 1; }\n",
                ),
                ("q/Z.java", "package q;\npublic class Z {}\n"),
                (".vlie.toml", "[format.java]\nstatic_imports = \"first\"\n"),
            ],
            (
                "A.java",
                "import q.Z;\n\nimport static q.Y.y;\nclass A { Z z; int v = y; Helper h; }\n",
            ),
            "import static q.Y.y;\n\nimport q.Z;\nclass A { Z z; int v = y; Helper h; }\n",
        ),
        // The thresholds collapse both groups. The unused import gives the
        // file the diagnostic the session waits for.
        (
            "java",
            vec![
                (
                    "q/Y.java",
                    "package q;\npublic class Y { public static int y = 1; }\n",
                ),
                ("q/Z.java", "package q;\npublic class Z {}\n"),
                ("q/W.java", "package q;\npublic class W {}\n"),
                (
                    ".vlie.toml",
                    "[format.java]\non_demand_threshold = 2\nstatic_on_demand_threshold = 1\n",
                ),
            ],
            (
                "A.java",
                "import q.W;\nimport q.Y;\nimport q.Z;\n\nimport static q.Y.y;\nclass A { Y a; Z z; int v = y; }\n",
            ),
            "import q.*;\n\nimport static q.Y.*;\nclass A { Y a; Z z; int v = y; }\n",
        ),
        (
            "kotlin",
            vec![
                ("q/Y.kt", "package q\n\nclass Y\n"),
                ("q/Z.kt", "package q\n\nclass Z\n"),
                (".vlie.toml", "[format.kotlin]\nalias_imports = \"last\"\n"),
            ],
            (
                "A.kt",
                "import q.Y\nimport q.Z as Zed\nimport q.W\nclass A(val y: Y, val z: Zed, val h: Helper)\n",
            ),
            "import q.W\nimport q.Y\n\nimport q.Z as Zed\nclass A(val y: Y, val z: Zed, val h: Helper)\n",
        ),
    ];
    for (language, files, user, organized) in cases {
        let caps = serde_json::from_str::<Value>(RESOLVING).unwrap();
        let mut session = ActionSession::open(language, &files, user, caps).await;
        let at = json!({"line": 0, "character": 0});
        let listed = session.list(2, at, Some(&["source.organizeImports"])).await;
        let organize = action_titled(&listed, "Organize imports");
        assert_eq!(session.applied(3, &organize).await, organized, "{language}");
    }
}

/// REQ-9933: a lone import candidate is `isPreferred` and one of two isn't,
/// and a client without `isPreferredSupport` gets no flag, in Java and
/// Kotlin.
#[tokio::test]
async fn a_sole_fix_is_preferred_for_a_client_that_supports_it() {
    let java = [
        (
            "p/one/Helper.java",
            "package p.one;\npublic class Helper {}\n",
        ),
        (
            "p/two/Helper.java",
            "package p.two;\npublic class Helper {}\n",
        ),
        (
            "p/one/Single.java",
            "package p.one;\npublic class Single {}\n",
        ),
    ];
    let kotlin = [
        ("p/one/Helper.kt", "package p.one\n\nclass Helper\n"),
        ("p/two/Helper.kt", "package p.two\n\nclass Helper\n"),
        ("p/one/Single.kt", "package p.one\n\nclass Single\n"),
    ];
    let cases = [
        (
            "java",
            java,
            ("A.java", "class A { Helper h; Single s; }\n"),
        ),
        (
            "kotlin",
            kotlin,
            ("A.kt", "class A(val h: Helper, val s: Single)\n"),
        ),
    ];
    for (language, files, user) in cases {
        for supported in [true, false] {
            let mut caps = serde_json::from_str::<Value>(RESOLVING).unwrap();
            caps["isPreferredSupport"] = json!(supported);
            let mut session = ActionSession::open(language, &files, user, caps).await;
            let single = session.list(2, position(user.1, "Single"), None).await;
            let sole = action_titled(&single, "Import 'p.one.Single'");
            assert_eq!(
                sole.get("isPreferred").cloned(),
                supported.then_some(json!(true)),
                "{language}: {sole}"
            );
            let helper = session.list(3, position(user.1, "Helper"), None).await;
            for title in ["Import 'p.one.Helper'", "Import 'p.two.Helper'"] {
                let action = action_titled(&helper, title);
                assert!(action.get("isPreferred").is_none(), "{language}: {action}");
            }
        }
    }
}

/// The refresh every edit sends, which marks where the refreshes an edit
/// causes end: the dispatcher sends an edit's inline value refresh in the
/// same collection window as the refreshes its declaration change causes.
const MARKER: &str = "workspace/inlineValue/refresh";

/// Open `file` holding `texts[0]`, wait for the refreshes `indexed` that
/// the client declares and indexing therefore sends, change its
/// declarations to `texts[1]` and then `texts[2]` in a row, and return the
/// methods of the refresh requests the server sends for the edits.
///
/// The client also declares the inline value refresh, the [`MARKER`]. Once
/// the server has answered a request after both edits, every refresh they
/// cause is sent or waits in one open collection window. A no-op change
/// then joins that window or opens a later one, so the first marker after
/// that answer comes no earlier than the edits' last refresh, and a second
/// request's answer lets the rest of its window arrive. No wait is a fixed
/// time, so a loaded machine only slows the test.
async fn refreshes_after_a_declaration_change(
    mut capabilities: Value,
    file: &str,
    texts: [&str; 3],
    indexed: &[&str],
) -> Vec<String> {
    capabilities["workspace"]["inlineValue"] = json!({"refreshSupport": true});
    let (mut client, _workspace, uris) = session_on(&[(file, texts[0])], capabilities).await;
    let uri = &uris[0];
    for method in indexed.iter().chain([&MARKER]) {
        client.server_request(method).await;
    }
    client
        .request(2, "workspace/symbol", json!({"query": ""}))
        .await;
    client.skipped.clear();
    let change = |version: i32, text: &str| {
        json!({
            "textDocument": {"uri": uri, "version": version},
            "contentChanges": [{"text": text}]
        })
    };
    for (version, text) in [(2, texts[1]), (3, texts[2])] {
        client
            .notify("textDocument/didChange", change(version, text))
            .await;
    }
    client
        .request(3, "workspace/symbol", json!({"query": ""}))
        .await;
    let mut seen = std::mem::take(&mut client.skipped);
    client
        .notify("textDocument/didChange", change(4, texts[2]))
        .await;
    client.server_request(MARKER).await;
    client
        .request(4, "workspace/symbol", json!({"query": ""}))
        .await;
    seen.append(&mut client.skipped);
    finish_session(&mut client, 5).await;
    seen.iter()
        .filter(|m| m.get("id").is_some())
        .filter_map(|m| m["method"].as_str())
        .filter(|method| method.ends_with("/refresh") && *method != MARKER)
        .map(str::to_owned)
        .collect()
}

/// REQ-9927: two declaration changes in a row send one diagnostics,
/// inlay hint, and semantic tokens refresh to a client that declares
/// them, and none to one that doesn't.
#[tokio::test]
async fn a_declaration_change_sends_one_refresh_per_stale_feature() {
    let java = [
        "class A { void f() {} }\n",
        "class A { void f() {} void g() {} }\n",
        "class A { void f() {} void g() {} void h() {} }\n",
    ];
    let kotlin = [
        "class A { fun f() {} }\n",
        "class A { fun f() {} fun g() {} }\n",
        "class A { fun f() {} fun g() {} fun h() {} }\n",
    ];
    let declaring = json!({
        "textDocument": {"diagnostic": {}},
        "workspace": {
            "diagnostics": {"refreshSupport": true},
            "inlayHint": {"refreshSupport": true},
            "semanticTokens": {"refreshSupport": true}
        }
    });
    let expected = [
        "workspace/diagnostic/refresh",
        "workspace/inlayHint/refresh",
        "workspace/semanticTokens/refresh",
    ];
    for (file, texts) in [("A.java", java), ("A.kt", kotlin)] {
        let mut sent =
            refreshes_after_a_declaration_change(declaring.clone(), file, texts, &expected).await;
        sent.sort();
        assert_eq!(sent, expected, "{file}");
        let silent = refreshes_after_a_declaration_change(
            json!({"textDocument": {"diagnostic": {}}}),
            file,
            texts,
            &[],
        )
        .await;
        assert!(silent.is_empty(), "{file}: {silent:?}");
    }
}

/// REQ-9927: edits inside a body change no declaration another file reads,
/// so they send no declaration-related refreshes, though they move every
/// declaration after them, in Java and Kotlin.
#[tokio::test]
async fn a_body_edit_sends_no_declaration_refresh() {
    let java = [
        "class A { void f() { int a = 1; } int x = 1; }\n",
        "class A { void f() { int a = 1; int b = 2; } int x = 1; }\n",
        "class A { void f() { int a = 1; int b = 2; int c = 3; } int x = 1; }\n",
    ];
    let kotlin = [
        "class A { fun f() { val a = 1 }\n val x = 1 }\n",
        "class A { fun f() { val a = 1; val b = 2 }\n val x = 1 }\n",
        "class A { fun f() { val a = 1; val b = 2; val c = 3 }\n val x = 1 }\n",
    ];
    let declaring = json!({
        "textDocument": {"diagnostic": {}},
        "workspace": {
            "diagnostics": {"refreshSupport": true},
            "inlayHint": {"refreshSupport": true},
            "semanticTokens": {"refreshSupport": true}
        }
    });
    let indexed = [
        "workspace/diagnostic/refresh",
        "workspace/inlayHint/refresh",
        "workspace/semanticTokens/refresh",
    ];
    for (file, texts) in [("A.java", java), ("A.kt", kotlin)] {
        let sent =
            refreshes_after_a_declaration_change(declaring.clone(), file, texts, &indexed).await;
        assert!(sent.is_empty(), "{file}: {sent:?}");
    }
}

/// REQ-9925: an offered action carries its diagnostic exactly as the
/// client was sent it, code, severity and message, in Java and Kotlin.
#[tokio::test]
async fn an_action_carries_the_diagnostic_the_client_was_sent() {
    for (language, helper, user, character) in [
        (
            "java",
            ("p/Helper.java", "package p;\npublic class Helper {}\n"),
            ("A.java", "class A { Helper h; }\n"),
            11,
        ),
        (
            "kotlin",
            ("p/Helper.kt", "package p\n\nclass Helper\n"),
            ("A.kt", "class A { val h: Helper? = null }\n"),
            18,
        ),
    ] {
        let (shown, listed) = shown_and_listed(language, &[helper], user, character).await;
        let action = listed["result"]
            .as_array()
            .and_then(|actions| actions.iter().find(|a| a["title"] == "Import 'p.Helper'"))
            .cloned()
            .unwrap_or_else(|| panic!("{language}: {listed}"));
        let sent = &action["diagnostics"][0];
        assert!(
            shown.as_array().is_some_and(|all| all.contains(sent)),
            "{language}: {sent} isn't among {shown}"
        );
    }
}

/// REQ-9925, REQ-9930: a code the configuration turns off offers no fix,
/// J50001 in Java and K50001 in Kotlin.
#[tokio::test]
async fn a_disabled_code_offers_no_fix() {
    for (language, code, helper, user) in [
        (
            "java",
            "J50001",
            ("p/Helper.java", "package p;\npublic class Helper {}\n"),
            ("A.java", "import p.Helper;\nclass A { Missing m; }\n"),
        ),
        (
            "kotlin",
            "K50001",
            ("p/Helper.kt", "package p\n\nclass Helper\n"),
            (
                "A.kt",
                "import p.Helper\nclass A { val m: Missing? = null }\n",
            ),
        ),
    ] {
        let off = format!("[lint.rules]\n\"{code}\" = \"off\"\n");
        let config = (".vlie.toml", off.as_str());
        // The unresolved name keeps a diagnostic shown once the code is off.
        let (shown, listed) = shown_and_listed(language, &[helper, config], user, 8).await;
        assert!(
            shown
                .as_array()
                .is_some_and(|all| all.iter().all(|d| d["code"] != code)),
            "{shown}"
        );
        assert!(
            listed["result"].as_array().is_none_or(|actions| actions
                .iter()
                .all(|a| a["title"] != "Remove unused import 'p.Helper'")),
            "{listed}"
        );
        // With the default configuration the same import offers its removal.
        let (_, listed) = shown_and_listed(language, &[helper], user, 8).await;
        assert!(
            listed["result"].as_array().is_some_and(|actions| actions
                .iter()
                .any(|a| a["title"] == "Remove unused import 'p.Helper'")),
            "{language}: {listed}"
        );
    }
}

/// REQ-9921, ADR-0456: a remove-import action listed, then resolved after a
/// line is added above the import, deletes the import at its new place, not
/// the text its old offsets now cover, in Java and Kotlin.
#[tokio::test]
async fn a_remove_import_action_resolved_after_an_edit_edits_the_current_text() {
    for (language, helper, user, moved) in [
        (
            "java",
            ("p/Helper.java", "package p;\npublic class Helper {}\n"),
            ("A.java", "import p.Helper;\nclass A {}\n"),
            "// moved\nimport p.Helper;\nclass A {}\n",
        ),
        (
            "kotlin",
            ("p/Helper.kt", "package p\n\nclass Helper\n"),
            ("A.kt", "import p.Helper\nclass A {}\n"),
            "// moved\nimport p.Helper\nclass A {}\n",
        ),
    ] {
        let (_, resolved) = action_round_trip(
            language,
            helper,
            user,
            8,
            "Remove unused import 'p.Helper'",
            RESOLVING,
            Some(moved),
        )
        .await;
        let edit = resolved["result"]["edit"]["changes"]
            .as_object()
            .and_then(|changes| changes.values().next())
            .map(|edits| edits[0].clone())
            .unwrap_or_else(|| panic!("{language}: {resolved}"));
        assert_eq!(
            edit["range"]["start"],
            json!({"line": 1, "character": 0}),
            "{language}: {edit}"
        );
        assert_eq!(
            edit["range"]["end"],
            json!({"line": 2, "character": 0}),
            "{language}: {edit}"
        );
        assert_eq!(edit["newText"], "", "{language}");
    }
}

/// REQ-9921: an action resolved after an edit that removed what it fixes
/// is refused as `ContentModified`, never applied to the changed text.
#[tokio::test]
async fn an_action_the_current_text_no_longer_offers_is_refused() {
    let (_, resolved) = action_round_trip(
        "java",
        ("p/Helper.java", "package p;\npublic class Helper {}\n"),
        ("A.java", "import p.Helper;\nclass A {}\n"),
        8,
        "Remove unused import 'p.Helper'",
        RESOLVING,
        Some("class A {}\n"),
    )
    .await;
    assert_eq!(resolved["error"]["code"], -32801, "{resolved}");
}

/// REQ-9921: a Kotlin import action resolved after a line is added above
/// it still imports the type, on the current text.
#[tokio::test]
async fn a_kotlin_action_resolved_after_an_edit_edits_the_current_text() {
    let (_, resolved) = action_round_trip(
        "kotlin",
        ("p/Helper.kt", "package p\n\nclass Helper\n"),
        ("A.kt", "class A { val h: Helper? = null }\n"),
        18,
        "Import 'p.Helper'",
        RESOLVING,
        Some("// moved\nclass A { val h: Helper? = null }\n"),
    )
    .await;
    let text = first_new_text(&resolved);
    assert!(text.contains("import p.Helper"), "{text:?}");
}

/// REQ-9921, REQ-9930: a Kotlin import action resolved after an edit that
/// removed the name it imports is refused as `ContentModified`.
#[tokio::test]
async fn a_kotlin_action_the_current_text_no_longer_offers_is_refused() {
    let (_, resolved) = action_round_trip(
        "kotlin",
        ("p/Helper.kt", "package p\n\nclass Helper\n"),
        ("A.kt", "class A { val h: Helper? = null }\n"),
        18,
        "Import 'p.Helper'",
        RESOLVING,
        Some("class A\n"),
    )
    .await;
    assert_eq!(resolved["error"]["code"], -32801, "{resolved}");
}

/// REQ-9921, REQ-9930: a Kotlin client that declares no `dataSupport`
/// gets each action's edit with the list.
#[tokio::test]
async fn a_kotlin_client_without_data_support_gets_edits_in_the_list() {
    let (action, resolved) = action_round_trip(
        "kotlin",
        ("p/Helper.kt", "package p\n\nclass Helper\n"),
        ("A.kt", "class A { val h: Helper? = null }\n"),
        18,
        "Import 'p.Helper'",
        r#"{
            "resolveSupport": {"properties": ["edit"]},
            "codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["quickfix"]}}
        }"#,
        None,
    )
    .await;
    assert!(action.get("edit").is_some(), "{action}");
    assert_eq!(resolved["result"], action);
}

/// REQ-9921: a client that declares no `dataSupport` gets each action's
/// edit with the list.
#[tokio::test]
async fn a_client_without_data_support_gets_edits_in_the_list() {
    let (action, resolved) = action_round_trip(
        "java",
        ("p/Helper.java", "package p;\npublic class Helper {}\n"),
        ("A.java", "class A { Helper h; }\n"),
        11,
        "Import 'p.Helper'",
        r#"{
            "resolveSupport": {"properties": ["edit"]},
            "codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["quickfix"]}}
        }"#,
        None,
    )
    .await;
    assert!(action.get("edit").is_some(), "{action}");
    assert_eq!(resolved["result"], action);
}

/// ADR-0448: a JDK supertype has a type hierarchy item in its library
/// document, and the item alone leads on to that type's own supertypes.
#[tokio::test]
async fn the_type_hierarchy_crosses_into_the_jdk() {
    let a_text = "class A extends java.util.AbstractList<String> { \
                  public String get(int i) { return null; } public int size() { return 0; } }\n";
    type_hierarchy_crosses_into_the_jdk("A.java", a_text).await;
}

/// REQ-9930: the same from a Kotlin class.
#[tokio::test]
async fn a_kotlin_type_hierarchy_crosses_into_the_jdk() {
    let a_text = "class A : java.util.AbstractList<String>() { \
                  override fun get(index: Int): String = \"\"\n  override val size: Int get() = 0 }\n";
    type_hierarchy_crosses_into_the_jdk("A.kt", a_text).await;
}

/// Prepare the hierarchy of `A`, declared in `file` as `a_text`, and walk
/// up through its JDK supertype.
async fn type_hierarchy_crosses_into_the_jdk(file: &str, a_text: &str) {
    if lacks("a JDK", vlie_binary_archives::detect_jdk().path().is_some()) {
        return;
    }
    let capabilities = json!({"workspace": {"textDocumentContent": {}}});
    let (mut client, _workspace, uris) = session_on(&[(file, a_text)], capabilities).await;
    let a_uri = uris[0].clone();
    let prepared = client
        .request(
            2,
            "textDocument/prepareTypeHierarchy",
            json!({"textDocument": {"uri": a_uri}, "position": position(a_text, "A ")}),
        )
        .await;
    let item = prepared["result"][0].clone();
    let supers = client
        .request(3, "typeHierarchy/supertypes", json!({"item": item}))
        .await;
    let list = &supers["result"][0];
    assert_eq!(list["name"], "AbstractList", "{supers}");
    assert!(
        list["uri"]
            .as_str()
            .is_some_and(|u| u.starts_with("vlie-lib:///")),
        "{supers}"
    );
    let above = client
        .request(4, "typeHierarchy/supertypes", json!({"item": list}))
        .await;
    let names: Vec<&str> = above["result"]
        .as_array()
        .map(|items| items.iter().filter_map(|i| i["name"].as_str()).collect())
        .unwrap_or_default();
    assert!(names.contains(&"AbstractCollection"), "{above}");
}

/// A Kotlin built-in supertype, which resolves to the JVM class it maps to,
/// expands in the type hierarchy: `Comparable` above a Kotlin class answers
/// its own supertype, `Object`, rather than nothing.
#[tokio::test]
async fn a_kotlin_builtin_supertype_expands_in_the_type_hierarchy() {
    if lacks("a JDK", vlie_binary_archives::detect_jdk().path().is_some()) {
        return;
    }
    let a_text = "class A : Comparable<A> {\n    override fun compareTo(other: A) = 0\n}\n";
    let capabilities = json!({"workspace": {"textDocumentContent": {}}});
    let (mut client, _workspace, uris) = session_on(&[("A.kt", a_text)], capabilities).await;
    let prepared = client
        .request(
            2,
            "textDocument/prepareTypeHierarchy",
            json!({"textDocument": {"uri": uris[0]}, "position": position(a_text, "A ")}),
        )
        .await;
    let item = prepared["result"][0].clone();
    let supers = client
        .request(3, "typeHierarchy/supertypes", json!({"item": item}))
        .await;
    let comparable = supers["result"]
        .as_array()
        .and_then(|items| items.iter().find(|i| i["name"] == "Comparable"))
        .cloned()
        .unwrap_or_else(|| panic!("{supers}"));
    let above = client
        .request(4, "typeHierarchy/supertypes", json!({"item": comparable}))
        .await;
    let names: Vec<&str> = above["result"]
        .as_array()
        .map(|items| items.iter().filter_map(|i| i["name"].as_str()).collect())
        .unwrap_or_else(|| panic!("the built-in's item resolves: {above}"));
    assert_eq!(names, ["Object"], "{above}");
}

/// References to a class come back from an unopened file too, and the
/// declaration only when the client asks for it.
#[tokio::test]
async fn references_cross_files() {
    let files = [
        ("B.java", "class B {}\n"),
        ("A.java", "class A { B one; B two; }\n"),
    ];
    let (mut client, _workspace, uris) = session_on(&files, json!({})).await;
    let (b_uri, a_uri) = (&uris[0], &uris[1]);
    let ask = |include: bool| {
        json!({
            "textDocument": {"uri": b_uri},
            "position": {"line": 0, "character": 6},
            "context": {"includeDeclaration": include}
        })
    };
    let found = client
        .request(2, "textDocument/references", ask(false))
        .await;
    let starts: Vec<(&Value, &Value)> = found["result"]
        .as_array()
        .unwrap_or_else(|| panic!("{found}"))
        .iter()
        .map(|l| (&l["uri"], &l["range"]["start"]["character"]))
        .collect();
    assert_eq!(
        starts,
        [(&json!(a_uri), &json!(10)), (&json!(a_uri), &json!(17))]
    );
    let with = client
        .request(3, "textDocument/references", ask(true))
        .await;
    assert_eq!(with["result"].as_array().map(Vec::len), Some(3), "{with}");
    // REQ-9827: a request with a partial result token gets its results
    // through `$/progress`, one batch per file searched, and an empty
    // final result.
    let (streamed, batches) = client
        .streamed(4, "textDocument/references", ask(true))
        .await;
    assert_eq!(streamed["result"], json!([]), "{streamed}");
    let mut files: Vec<Vec<&Value>> = batches
        .iter()
        .filter_map(|batch| batch.as_array())
        .map(|batch| batch.iter().map(|l| &l["uri"]).collect())
        .collect();
    files.sort_by_key(Vec::len);
    assert_eq!(
        files,
        [vec![&json!(b_uri)], vec![&json!(a_uri), &json!(a_uri)]]
    );
}

/// A prepared hierarchy item comes back from the client and still names
/// its declaration: subtypes of a class, and the callers of a method.
#[tokio::test]
async fn hierarchy_items_round_trip() {
    let text = "class A { void run() {} }\nclass B extends A { void go() { run(); } }\n";
    let (mut client, _workspace, uris) = session_on(&[("A.java", text)], json!({})).await;
    let a_uri = &uris[0];
    let at = |line: u32, character: u32| json!({"textDocument": {"uri": a_uri}, "position": {"line": line, "character": character}});
    let prepared = client
        .request(2, "textDocument/prepareTypeHierarchy", at(0, 6))
        .await;
    let item = prepared["result"][0].clone();
    assert_eq!(item["name"], json!("A"), "{prepared}");
    let subtypes = client
        .request(3, "typeHierarchy/subtypes", json!({"item": item}))
        .await;
    assert_eq!(subtypes["result"][0]["name"], json!("B"), "{subtypes}");

    let prepared = client
        .request(4, "textDocument/prepareCallHierarchy", at(0, 15))
        .await;
    let item = prepared["result"][0].clone();
    assert_eq!(item["name"], json!("run"), "{prepared}");
    let incoming = client
        .request(5, "callHierarchy/incomingCalls", json!({"item": item}))
        .await;
    assert_eq!(
        incoming["result"][0]["from"]["name"],
        json!("go"),
        "{incoming}"
    );
    assert_eq!(
        incoming["result"][0]["fromRanges"][0]["start"],
        json!({"line": 1, "character": 32})
    );
    // REQ-9827: with a partial result token the calls stream instead.
    let (answer, partial) = client
        .streamed(6, "callHierarchy/incomingCalls", json!({"item": item}))
        .await;
    assert_eq!(answer["result"], json!([]), "{answer}");
    assert_eq!(partial, [incoming["result"].clone()]);
    let caller = &incoming["result"][0]["from"];
    let outgoing = client
        .request(7, "callHierarchy/outgoingCalls", json!({"item": caller}))
        .await;
    assert_eq!(outgoing["result"][0]["to"]["name"], "run", "{outgoing}");
    let (answer, partial) = client
        .streamed(8, "callHierarchy/outgoingCalls", json!({"item": caller}))
        .await;
    assert_eq!(answer["result"], json!([]), "{answer}");
    assert_eq!(partial, [outgoing["result"].clone()]);
}

/// REQ-9827: workspace symbols stream before the empty final result.
#[tokio::test]
async fn workspace_symbols_stream_before_the_response() {
    for file in [("A.java", "class Widget {}\n"), ("A.kt", "class Widget\n")] {
        let (mut client, _workspace, _uris) = session_on(&[file], json!({})).await;
        let query = json!({"query": "Widget"});
        let whole = client.request(2, "workspace/symbol", query.clone()).await;
        assert_eq!(whole["result"][0]["name"], json!("Widget"), "{whole}");
        let (answer, partial) = client.streamed(3, "workspace/symbol", query).await;
        assert_eq!(answer["result"], json!([]), "{answer}");
        assert_eq!(partial, [whole["result"].clone()]);
    }
}

/// REQ-9819, REQ-9827: a partial result carries the same capability-
/// filtered symbols as the ordinary response.
#[tokio::test]
async fn streamed_symbols_honor_tag_support() {
    for file in [
        ("Widget.java", "@Deprecated class Widget {}\n"),
        ("Widget.kt", "@Deprecated(\"Old\") class Widget\n"),
    ] {
        for tags in [json!([]), json!([1])] {
            let case = format!("{}, tags {tags}", file.0);
            let capabilities = json!({"workspace": {"symbol": {"tagSupport": {"valueSet": tags},
                "resolveSupport": {"properties": ["location.range"]}}}});
            let (mut client, _workspace, uris) = session_on(&[file], capabilities).await;
            let query = json!({"query": "Widget"});
            let whole = client.request(2, "workspace/symbol", query.clone()).await;
            assert_eq!(whole["result"][0]["name"], json!("Widget"), "{whole}");
            let symbol = &whole["result"][0];
            assert_eq!(symbol["kind"], 5, "{case}");
            assert_eq!(symbol["location"]["uri"], uris[0], "{case}");
            assert_eq!(
                wire_ascii_text(file.1, &symbol["location"]["range"]),
                "Widget",
                "{case}"
            );
            assert_eq!(
                symbol.get("tags").cloned(),
                (tags == json!([1])).then(|| json!([1])),
                "{case}"
            );
            assert!(symbol.get("data").is_none(), "{case}");
            let (answer, partial) = client.streamed(3, "workspace/symbol", query).await;
            assert_eq!(answer["result"], json!([]), "{answer}");
            assert_eq!(partial, [whole["result"].clone()], "{case}");
            let resolved = client
                .request(4, "workspaceSymbol/resolve", symbol.clone())
                .await;
            assert_eq!(resolved["result"], *symbol, "{case}");
        }
    }
}

/// REQ-9878: past the last parameter, `activeParameter` is `null` for a
/// client that declares `noActiveParameterSupport` and absent otherwise.
#[tokio::test]
async fn signature_help_marks_no_parameter_past_the_end() {
    let text = "class A { int one(int a) { return a; } int f() { return one(1, 2); } }\n";
    let character = text.find("2)").unwrap() as u32;
    for per_signature in [false, true] {
        for (declares, expected) in [(true, Some(json!(null))), (false, None)] {
            let capability = json!({"textDocument": {"signatureHelp": {"signatureInformation": {
                "noActiveParameterSupport": declares, "activeParameterSupport": per_signature
            }}}});
            let (mut client, _workspace, uris) = session_on(&[("A.java", text)], capability).await;
            let a_uri = &uris[0];
            let help = client
                .request(
                    2,
                    "textDocument/signatureHelp",
                    json!({"textDocument": {"uri": a_uri}, "position": {"line": 0, "character": character}}),
                )
                .await;
            let signature = &help["result"]["signatures"][0];
            assert_eq!(signature["label"], json!("one(int a)"), "{help}");
            let result = &help["result"];
            let (active, absent) = if per_signature {
                (signature, result)
            } else {
                (result, signature)
            };
            assert_eq!(active.get("activeParameter").cloned(), expected, "{help}");
            assert!(absent.get("activeParameter").is_none(), "{help}");
        }
    }
}

/// Parameter label offsets are UTF-16 even when document positions use
/// UTF-8. Both Java and Kotlin labels include the written parameter name.
#[tokio::test]
async fn signature_label_offsets_are_always_utf16() {
    for (name, source, second_parameter) in [
        (
            "A.java",
            "class A { int m(int café, int next) { return next; }\n int f() { return m(1, 2); }}\n",
            "int next",
        ),
        (
            "A.kt",
            "class A { fun m(café: Int, next: Int) = next\n fun f() = m(1, 2) }\n",
            "next: Int",
        ),
    ] {
        let capabilities = json!({
            "general": {"positionEncodings": ["utf-8"]},
            "textDocument": {"signatureHelp": {"signatureInformation": {
                "parameterInformation": {"labelOffsetSupport": true}
            }}}
        });
        let (mut client, _workspace, uris) = session_on(&[(name, source)], capabilities).await;
        let help = client
            .request(
                2,
                "textDocument/signatureHelp",
                json!({"textDocument": {"uri": uris[0]}, "position": position(source, "1, 2")}),
            )
            .await;
        let signature = &help["result"]["signatures"][0];
        let label = signature["label"].as_str().unwrap();
        let start = label.find(second_parameter).unwrap();
        let end = start + second_parameter.len();
        assert!(label[..start].contains("café"), "{help}");
        assert_eq!(
            signature["parameters"][1]["label"],
            json!([
                label[..start].encode_utf16().count(),
                label[..end].encode_utf16().count()
            ]),
            "{help}"
        );
    }
}

/// REQ-8387: after an edit, `full/delta` against the last result answers
/// with edits, and an id the server doesn't hold gets the whole result.
#[tokio::test]
async fn semantic_tokens_answer_a_delta() {
    let text = "class A { int one; }\n";
    let (mut client, _workspace, uris) = session_on(&[("A.java", text)], json!({})).await;
    let a_uri = &uris[0];
    let document = json!({"uri": a_uri});
    let full = client
        .request(
            2,
            "textDocument/semanticTokens/full",
            json!({"textDocument": document}),
        )
        .await;
    let data = full["result"]["data"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    // `class`, `A`, `int`, `one`: four groups of five.
    assert_eq!(data.len(), 20, "{full}");
    let id = full["result"]["resultId"].clone();

    client
        .notify(
            "textDocument/didChange",
            json!({
                "textDocument": {"uri": a_uri, "version": 2},
                "contentChanges": [{
                    "range": {"start": {"line": 0, "character": 18}, "end": {"line": 0, "character": 18}},
                    "text": " int two;"
                }]
            }),
        )
        .await;
    let delta = client
        .request(
            3,
            "textDocument/semanticTokens/full/delta",
            json!({"textDocument": document, "previousResultId": id}),
        )
        .await;
    let edits = delta["result"]["edits"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(edits.len(), 1, "{delta}");
    assert_eq!(edits[0]["deleteCount"], json!(0), "{delta}");
    assert_eq!(
        edits[0]["data"].as_array().map(Vec::len),
        Some(10),
        "{delta}"
    );

    let stale = client
        .request(
            4,
            "textDocument/semanticTokens/full/delta",
            json!({"textDocument": document, "previousResultId": "no such id"}),
        )
        .await;
    assert!(stale["result"]["data"].is_array(), "{stale}");
    assert_semantic_delta(&full["result"], &delta["result"], &stale["result"]);
}

#[tokio::test]
async fn semantic_tokens_split_bare_cr_for_single_line_clients() {
    let text = "/* first\rsecond */\rclass A {}\r";
    let lines: Vec<_> = text.split('\r').collect();
    for name in ["A.java", "A.kt"] {
        let (mut client, _workspace, uris) = session_on(&[(name, text)], json!({})).await;
        let full = client
            .request(
                2,
                "textDocument/semanticTokens/full",
                json!({"textDocument": {"uri": uris[0]}}),
            )
            .await;
        let data = full["result"]["data"].as_array().unwrap();
        let (groups, remainder) = data.as_chunks::<5>();
        assert!(remainder.is_empty(), "{full}");
        let (mut line, mut start) = (0usize, 0usize);
        let mut comment_lines = [false; 2];
        for group in groups {
            let delta_line = group[0].as_u64().unwrap() as usize;
            let delta_start = group[1].as_u64().unwrap() as usize;
            line += delta_line;
            start = if delta_line == 0 {
                start + delta_start
            } else {
                delta_start
            };
            let length = group[2].as_u64().unwrap() as usize;
            assert!(
                start + length <= lines[line].encode_utf16().count(),
                "{full}"
            );
            if line < 2 {
                comment_lines[line] = true;
            }
        }
        assert_eq!(comment_lines, [true; 2], "{full}");
    }
}

/// REQ-8754: renaming a class edits every file that names it, versions the
/// open one, and renames the class's file for a client that takes file
/// renames.
#[tokio::test]
async fn rename_edits_every_file_and_moves_the_class_file() {
    let workspace = tempfile::tempdir().unwrap();
    let a = workspace.path().join("A.java");
    let b = workspace.path().join("B.java");
    let a_text = "class A { B field; }\n";
    std::fs::write(&a, a_text).unwrap();
    std::fs::write(&b, "class B {}\n").unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path());
    let a_uri = vlie_lsp::uri::from_path(&a).0;
    let b_uri = vlie_lsp::uri::from_path(&b).0;
    let (mut client, _server) = start();
    client
        .request(
            1,
            "initialize",
            json!({"processId": null, "rootUri": root.0, "capabilities": {
                "workspace": {"workspaceEdit": {"documentChanges": true, "resourceOperations": ["rename"]}}
            }}),
        )
        .await;
    client.notify("initialized", json!({})).await;
    client
        .notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": a_uri, "languageId": "java", "version": 7, "text": a_text}}),
        )
        .await;
    let prepared = client
        .request(
            2,
            "textDocument/prepareRename",
            json!({"textDocument": {"uri": a_uri}, "position": {"line": 0, "character": 10}}),
        )
        .await;
    assert_eq!(prepared["result"]["placeholder"], json!("B"), "{prepared}");

    let renamed = client
        .request(
            3,
            "textDocument/rename",
            json!({"textDocument": {"uri": a_uri}, "position": {"line": 0, "character": 10}, "newName": "Bee"}),
        )
        .await;
    let changes = renamed["result"]["documentChanges"]
        .as_array()
        .cloned()
        .unwrap_or_else(|| panic!("{renamed}"));
    let edit_of = |uri: &str| {
        changes
            .iter()
            .find(|c| c["textDocument"]["uri"] == json!(uri))
            .cloned()
    };
    let in_a = edit_of(&a_uri).unwrap_or_else(|| panic!("{renamed}"));
    assert_eq!(in_a["textDocument"]["version"], json!(7));
    assert_eq!(in_a["edits"][0]["newText"], json!("Bee"));
    assert!(edit_of(&b_uri).is_some(), "{renamed}");
    let moved = changes.iter().find(|c| c["kind"] == json!("rename"));
    assert_eq!(
        moved.map(|m| m["newUri"].clone()),
        Some(json!(b_uri.replace("B.java", "Bee.java"))),
        "{renamed}"
    );
}

/// REQ-8775: the background collection that follows indexing ranks
/// completion by the project's usage and writes the usage lists to the
/// workspace store, and no request waits for it.
#[tokio::test]
async fn completion_ranks_by_usage_after_the_background_collection() {
    let files = [
        ("Edit.java", "class Edit {\n  void g(Api a) { a. }\n}\n"),
        (
            "Api.java",
            "public class Api { public void alpha() {} public void beta() {} }\n",
        ),
        (
            "User.java",
            "class User { void f(Api a) { a.beta(); a.beta(); a.beta(); } }\n",
        ),
    ];
    let (mut client, workspace, uris) = session_on(&files, json!({})).await;
    let edit_uri = &uris[0];
    let order = |found: &Value| -> Vec<String> {
        found["result"]["items"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter_map(|i| i["label"].as_str().map(str::to_owned))
            .filter(|l| l == "alpha" || l == "beta")
            .collect()
    };
    client.notify("textDocument/didOpen", json!({"textDocument": {"uri": uris[2], "languageId": "java", "version": 1, "text": files[2].1}})).await;
    let mut ranked = Vec::new();
    for id in 2..60 {
        let found = client
            .request(
                id,
                "textDocument/completion",
                json!({"textDocument": {"uri": edit_uri}, "position": {"line": 1, "character": 20}}),
            )
            .await;
        ranked = order(&found);
        if ranked.first().map(String::as_str) == Some("beta") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(ranked, ["beta", "alpha"]);
    assert!(
        vlie_item_tree::persist::workspace_store_dir_in(
            workspace.path(),
            &crate::workspace_cache_dir()
        )
        .exists(),
        "the collection writes the usage lists to the workspace store"
    );
}

/// A member completion replaces the typed prefix, and resolving it fills
/// the documentation from the declaration's doc comment.
#[tokio::test]
async fn completion_resolves_documentation_lazily() {
    let text =
        "class A {\n  /** Counts. */\n  int count() { return 0; }\n  void f() { this.cou }\n}\n";
    let (mut client, _workspace, uris) = session_on(&[("A.java", text)], json!({})).await;
    let a_uri = &uris[0];
    let found = client
        .request(
            2,
            "textDocument/completion",
            json!({"textDocument": {"uri": a_uri}, "position": {"line": 3, "character": 21}}),
        )
        .await;
    let items = found["result"]["items"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let count = items
        .iter()
        .find(|i| i["label"] == json!("count"))
        .cloned()
        .unwrap_or_else(|| panic!("{found}"));
    assert_eq!(
        count["textEdit"]["range"]["start"],
        json!({"line": 3, "character": 18})
    );
    assert!(count.get("documentation").is_none());
    let resolved = client
        .request(3, "completionItem/resolve", count.clone())
        .await;
    let doc = resolved["result"]["documentation"]["value"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(doc.contains("Counts."), "{resolved}");
    let mut count = count;
    count["documentation"] = json!("Already documented");
    let resolved = client.request(4, "completionItem/resolve", count).await;
    assert_eq!(
        resolved["result"]["documentation"], "Already documented",
        "{resolved}"
    );
}

/// ADR-0456: a Kotlin completion item names its symbol, so it resolves its
/// documentation after the document has changed under it.
#[tokio::test]
async fn kotlin_completion_resolves_documentation_after_an_edit() {
    let text = "class A {\n  /** Counts. */\n  fun count() = 0\n  fun f() { this.cou }\n}\n";
    let (mut client, _workspace, uris) = session_on(&[("A.kt", text)], json!({})).await;
    let a_uri = &uris[0];
    let found = client
        .request(
            2,
            "textDocument/completion",
            json!({"textDocument": {"uri": a_uri}, "position": {"line": 3, "character": 20}}),
        )
        .await;
    let count = found["result"]["items"]
        .as_array()
        .and_then(|items| items.iter().find(|i| i["label"] == json!("count")))
        .cloned()
        .unwrap_or_else(|| panic!("{found}"));
    client
        .notify(
            "textDocument/didChange",
            json!({
                "textDocument": {"uri": a_uri, "version": 2},
                "contentChanges": [{"text": format!("// moved\n{text}")}]
            }),
        )
        .await;
    let resolved = client.request(3, "completionItem/resolve", count).await;
    let doc = resolved["result"]["documentation"]["value"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(doc.contains("Counts."), "{resolved}");
}

/// A Java and a Kotlin workspace, each with a documented `Box`, a call with
/// a literal argument and a local declared without a type.
fn inlay_workspaces() -> [[(&'static str, &'static str); 2]; 2] {
    [
        [
            (
                "A.java",
                "class A {\n  void take(int count) {}\n  void f() { var b = new Box(); take(3); }\n}\n",
            ),
            ("Box.java", "/** A box. */\nclass Box {}\n"),
        ],
        [
            (
                "A.kt",
                "fun take(count: Int) {}\nfun f() {\n    val b = Box()\n    take(3)\n}\n",
            ),
            ("Box.kt", "/** A box. */\nclass Box\n"),
        ],
    ]
}

/// The inlay hints of the whole of `uri`.
async fn inlay_hints_of(client: &mut TestClient, id: i64, uri: &str) -> Vec<Value> {
    let listed = client
        .request(
            id,
            "textDocument/inlayHint",
            json!({
                "textDocument": {"uri": uri},
                "range": {"start": {"line": 0, "character": 0}, "end": {"line": 9, "character": 0}}
            }),
        )
        .await;
    listed["result"]
        .as_array()
        .cloned()
        .unwrap_or_else(|| panic!("{listed}"))
}

/// A hint's label as one string.
fn hint_label(hint: &Value) -> String {
    hint["label"]
        .as_array()
        .map(|parts| parts.iter().filter_map(|p| p["value"].as_str()).collect())
        .unwrap_or_default()
}

async fn finish_session(client: &mut TestClient, id: i64) {
    let response = client.request(id, "shutdown", Value::Null).await;
    assert!(response.get("error").is_none(), "{response}");
    client.notify("exit", Value::Null).await;
    // session_on detaches the server handle. Wait for its pipe to close
    // before dropping the client runtime and its queued exit notification.
    tokio::time::timeout_at(deadline(), async {
        while client.incoming.recv().await.is_some() {}
    })
    .await
    .expect("the session closes its transport after exit");
}

/// REQ-8481, REQ-9935, REQ-9938: a local gets its type and a literal
/// argument its parameter's name, and resolving the type hint leads its
/// `Box` part to the declaration and gives the documentation as its
/// tooltip, in Java and Kotlin.
#[tokio::test]
async fn inlay_hints_show_types_and_names_and_resolve_to_declarations() {
    let resolving = json!({"textDocument": {
        "inlayHint": {"resolveSupport": {"properties": ["tooltip", "label.location"]}},
        "hover": {"contentFormat": ["markdown"]}
    }});
    for files in inlay_workspaces() {
        let (mut client, _workspace, uris) = session_on(&files, resolving.clone()).await;
        let hints = inlay_hints_of(&mut client, 2, &uris[0]).await;
        let labels: Vec<String> = hints.iter().map(hint_label).collect();
        assert_eq!(labels, [": Box", "count:"], "{}: {hints:?}", files[0].0);
        let typed = &hints[0];
        assert_eq!(typed["kind"], 1);
        assert_eq!(hints[1]["kind"], 2);
        assert!(typed.get("tooltip").is_none(), "listed eagerly: {typed}");
        let resolved = client.request(3, "inlayHint/resolve", typed.clone()).await;
        assert_eq!(
            resolved["result"]["position"], typed["position"],
            "{resolved}"
        );
        assert_eq!(resolved["result"]["data"], typed["data"], "{resolved}");
        let part = &resolved["result"]["label"][1];
        assert_eq!(part["value"], "Box", "{resolved}");
        assert_eq!(part["location"]["uri"], json!(uris[1]), "{resolved}");
        let tooltip = resolved["result"]["tooltip"]["value"]
            .as_str()
            .unwrap_or_default();
        assert!(tooltip.contains("A box."), "{resolved}");
        finish_session(&mut client, 4).await;
    }
}

/// REQ-9938: a client that can't resolve a hint gets its locations in the
/// list, in Java and Kotlin. Repeated labels have the same resolved
/// locations and documentation while retaining their individual positions.
#[tokio::test]
async fn a_client_without_inlay_resolve_gets_locations_in_the_list() {
    let repeated = [
        concat!(
            "class A {\n  void take(int count) {}\n",
            "  void f() { var b = new Box(); take(3); var c = new Box(); take(4); }\n}\n"
        ),
        concat!(
            "fun take(count: Int) {}\nfun f() {\n",
            "    val b = Box()\n    take(3)\n    val c = Box()\n    take(4)\n}\n"
        ),
    ];
    for (files, source) in inlay_workspaces().into_iter().zip(repeated) {
        let files = [(files[0].0, source), files[1]];
        let (mut client, _workspace, uris) = session_on(&files, json!({})).await;
        let hints = inlay_hints_of(&mut client, 2, &uris[0]).await;
        let labels: Vec<_> = hints.iter().map(hint_label).collect();
        assert_eq!(
            labels,
            [": Box", "count:", ": Box", "count:"],
            "{}",
            files[0].0
        );
        assert_eq!(
            hints[0]["label"][1]["location"]["uri"],
            json!(uris[1]),
            "{}: {hints:?}",
            files[0].0
        );
        for (first, second) in [(0, 2), (1, 3)] {
            assert_ne!(
                hints[first]["position"], hints[second]["position"],
                "{hints:?}"
            );
            assert_eq!(hints[first]["label"], hints[second]["label"], "{hints:?}");
            assert_eq!(
                hints[first]["tooltip"], hints[second]["tooltip"],
                "{hints:?}"
            );
            assert_eq!(hints[first]["data"], hints[second]["data"], "{hints:?}");
        }
        assert!(
            hints[0]["tooltip"]["value"]
                .as_str()
                .is_some_and(|doc| doc.contains("A box.")),
            "{hints:?}"
        );
        let mut incomplete = hints[0].clone();
        incomplete.as_object_mut().unwrap().remove("tooltip");
        incomplete["label"][1]
            .as_object_mut()
            .unwrap()
            .remove("location");
        let resolved = client
            .request(3, "inlayHint/resolve", incomplete.clone())
            .await;
        assert_eq!(resolved["result"], incomplete, "{resolved}");
        finish_session(&mut client, 4).await;
    }
}

/// REQ-9936, REQ-9937: turning parameter names off drops those hints and
/// keeps the types, and a client that declares the refresh is asked to
/// refresh, in Java and Kotlin.
#[tokio::test]
async fn a_settings_change_turns_a_hint_kind_off_and_refreshes() {
    let refreshing = json!({"workspace": {"inlayHint": {"refreshSupport": true}}});
    for files in inlay_workspaces() {
        let (mut client, _workspace, uris) = session_on(&files, refreshing.clone()).await;
        assert_eq!(inlay_hints_of(&mut client, 2, &uris[0]).await.len(), 2);
        client.skipped.clear();
        client
            .notify(
                "workspace/didChangeConfiguration",
                json!({"settings": {"vlie": {"inlayHints": {"parameterNames": false}}}}),
            )
            .await;
        let refresh = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            client.server_request("workspace/inlayHint/refresh"),
        )
        .await;
        assert!(refresh.is_ok(), "{}: no refresh", files[0].0);
        let labels: Vec<String> = inlay_hints_of(&mut client, 3, &uris[0])
            .await
            .iter()
            .map(hint_label)
            .collect();
        assert_eq!(labels, [": Box"], "{}", files[0].0);
    }
}

/// REQ-8485, REQ-8493: a lambda's receiver hint is a type hint and its
/// result hint has no LSP kind, and REQ-9937: each turns off on its own from
/// the next result after a configuration change.
#[tokio::test]
async fn lambda_hints_show_the_receiver_and_the_result() {
    let files = [(
        "A.kt",
        "class Dsl\nfun <T> dsl(block: Dsl.() -> T) {}\nfun f() {\n    dsl {\n        1\n    }\n}\n",
    )];
    let refreshing = json!({"workspace": {"inlayHint": {"refreshSupport": true}}});
    let (mut client, _workspace, uris) = session_on(&files, refreshing).await;
    let hints = inlay_hints_of(&mut client, 2, &uris[0]).await;
    let labels: Vec<String> = hints.iter().map(hint_label).collect();
    assert_eq!(labels, ["this: Dsl", "^dsl"], "{hints:?}");
    assert_eq!(hints[0]["kind"], 1);
    assert_eq!(hints[0]["paddingLeft"], true);
    assert!(hints[1].get("kind").is_none(), "{hints:?}");
    assert_eq!(hints[1]["position"], json!({"line": 4, "character": 8}));

    let changes = [
        (json!({"lambdaReceivers": false}), &["^dsl"][..]),
        (json!({"lambdaReturns": false}), &["this: Dsl"][..]),
        (json!({}), &["this: Dsl", "^dsl"][..]),
    ];
    for (id, (inlay_hints, expected)) in (3..).zip(changes) {
        client.skipped.clear();
        client
            .notify(
                "workspace/didChangeConfiguration",
                json!({"settings": {"vlie": {"inlayHints": inlay_hints}}}),
            )
            .await;
        let refresh = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            client.server_request("workspace/inlayHint/refresh"),
        )
        .await;
        assert!(refresh.is_ok(), "{inlay_hints}: no refresh");
        let labels: Vec<String> = inlay_hints_of(&mut client, id, &uris[0])
            .await
            .iter()
            .map(hint_label)
            .collect();
        assert_eq!(labels, expected, "{inlay_hints}");
    }
}

/// REQ-9853, REQ-9854: a debugger stopped on a line gets a lookup for each
/// variable in scope up to it and none for one declared after it, and an
/// edit asks a client that declares it to refresh, in Java and Kotlin.
#[tokio::test]
async fn inline_values_name_the_variables_in_scope_at_the_stop() {
    let cases = [
        (
            "A.java",
            "class A {\n  int f(int a) {\n    int b = a + 1;\n    int later = b;\n    return later;\n  }\n}\n",
        ),
        (
            "A.kt",
            "fun f(a: Int): Int {\n    val b = a + 1\n    val later = b\n    return later\n}\n",
        ),
    ];
    let capabilities = json!({"workspace": {"inlineValue": {"refreshSupport": true}}});
    for (file, text) in cases {
        let (mut client, _workspace, uris) =
            session_on(&[(file, text)], capabilities.clone()).await;
        // Stopped on the line that declares `later`.
        let line = text.lines().position(|l| l.contains("later =")).unwrap();
        let listed = client
            .request(
                2,
                "textDocument/inlineValue",
                json!({
                    "textDocument": {"uri": uris[0]},
                    "range": {"start": {"line": 0, "character": 0}, "end": {"line": line, "character": 80}},
                    "context": {"frameId": 1, "stoppedLocation": {
                        "start": {"line": line, "character": 0},
                        "end": {"line": line, "character": 80}
                    }}
                }),
            )
            .await;
        let names: Vec<&str> = listed["result"]
            .as_array()
            .unwrap_or_else(|| panic!("{file}: {listed}"))
            .iter()
            .filter_map(|v| v["variableName"].as_str())
            .collect();
        assert_eq!(names, ["a", "b", "a", "b"], "{file}: {listed}");
        for value in listed["result"].as_array().unwrap() {
            assert_eq!(value["caseSensitiveLookup"], true);
            assert_eq!(
                wire_ascii_text(text, &value["range"]),
                value["variableName"].as_str().unwrap()
            );
            assert!(value.get("expression").is_none());
            assert!(value.get("text").is_none());
        }
        client.skipped.clear();
        client
            .notify(
                "textDocument/didChange",
                json!({
                    "textDocument": {"uri": uris[0], "version": 2},
                    "contentChanges": [{"text": format!("{text}\n")}]
                }),
            )
            .await;
        let refresh = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            client.server_request("workspace/inlineValue/refresh"),
        )
        .await;
        assert!(refresh.is_ok(), "{file}: no refresh");
    }
}

/// REQ-9844, REQ-9845: a color call gets its color, and a picked color
/// comes back as an edit in the call's own form, in Java and Kotlin.
#[tokio::test]
async fn document_colors_and_their_presentations() {
    let android = (
        "android/graphics/Color.java",
        "package android.graphics;\npublic class Color {\n  public static int argb(int a, int r, int g, int b) { return 0; }\n}\n",
    );
    let java = (
        "A.java",
        "import android.graphics.Color;\nclass A {\n  int f() { return Color.argb(255, 255, 0, 0); }\n}\n",
    );
    // One file, because Kotlin resolves a source top-level function in its
    // own file only (BUG-0827); Compose itself comes from a library.
    let kotlin = (
        "A.kt",
        "package androidx.compose.ui.graphics\nclass Color internal constructor(val bits: Boolean)\nfun Color(color: Long): Color = Color(true)\nfun f() { val a = Color(0xFFFF0000) }\n",
    );
    let cases: [(&[(&str, &str)], &str); 2] = [
        (&[java, android], "255, 0, 0, 255"),
        (&[kotlin], "0xFF0000FF"),
    ];
    for (files, blue) in cases {
        let (mut client, _workspace, uris) = session_on(files, json!({})).await;
        let listed = client
            .request(
                2,
                "textDocument/documentColor",
                json!({"textDocument": {"uri": uris[0]}}),
            )
            .await;
        let colors = listed["result"]
            .as_array()
            .cloned()
            .unwrap_or_else(|| panic!("{listed}"));
        assert_eq!(colors.len(), 1, "{}: {listed}", files[0].0);
        let color = &colors[0]["color"];
        assert_eq!(
            *color,
            json!({"red": 1.0, "green": 0.0, "blue": 0.0, "alpha": 1.0})
        );
        assert!(wire_ascii_text(files[0].1, &colors[0]["range"]).contains("Color"));
        let presented = client
            .request(
                3,
                "textDocument/colorPresentation",
                json!({
                    "textDocument": {"uri": uris[0]},
                    "range": colors[0]["range"],
                    "color": {"red": 0.0, "green": 0.0, "blue": 1.0, "alpha": 1.0}
                }),
            )
            .await;
        assert_eq!(
            presented["result"][0]["textEdit"]["newText"],
            json!(blue),
            "{}: {presented}",
            files[0].0
        );
        let presentation = &presented["result"][0];
        assert!(
            presentation["label"]
                .as_str()
                .is_some_and(|label| !label.is_empty())
        );
        assert_range_contains(
            &colors[0]["range"],
            &presentation["textEdit"]["range"],
            files[0].0,
        );
        assert!(presentation.get("additionalTextEdits").is_none());
    }
}

/// The code lenses of `uri`.
async fn lenses_of(client: &mut TestClient, id: i64, uri: &str) -> Vec<Value> {
    let listed = client
        .request(
            id,
            "textDocument/codeLens",
            json!({"textDocument": {"uri": uri}}),
        )
        .await;
    listed["result"]
        .as_array()
        .cloned()
        .unwrap_or_else(|| panic!("{listed}"))
}

/// REQ-9837 to REQ-9841: an interface's lenses count its references and
/// implementations, lazily for a client that resolves them and in the list
/// for one that doesn't, each with a tooltip, and an edit asks a client
/// that declares it to refresh, in Java and Kotlin.
#[tokio::test]
async fn code_lenses_count_references_and_implementations() {
    let cases = [
        [
            ("Shape.java", "interface Shape { double area(); }\n"),
            (
                "Square.java",
                "class Square implements Shape {\n  public double area() { return 1; }\n  Shape self() { return this; }\n}\n",
            ),
        ],
        [
            ("Shape.kt", "interface Shape { fun area(): Double }\n"),
            (
                "Square.kt",
                "class Square : Shape {\n    override fun area() = 1.0\n    fun self(): Shape = this\n}\n",
            ),
        ],
    ];
    let lazy = json!({
        "textDocument": {"codeLens": {"resolveSupport": {"properties": ["command"]}}},
        "workspace": {"codeLens": {"refreshSupport": true}}
    });
    for files in cases {
        let (mut client, _workspace, uris) = session_on(&files, lazy.clone()).await;
        usages_collected(&mut client).await;
        client.server_request("workspace/codeLens/refresh").await;
        let lenses = lenses_of(&mut client, 2, &uris[0]).await;
        // `Shape` and `area`, each counted twice.
        assert_eq!(lenses.len(), 4, "{}: {lenses:?}", files[0].0);
        assert!(
            lenses.iter().all(|l| l.get("command").is_none()),
            "{lenses:?}"
        );
        let mut titles = Vec::new();
        for (n, lens) in lenses.iter().take(2).enumerate() {
            let resolved = client
                .request(3 + n as i64, "codeLens/resolve", lens.clone())
                .await;
            let command = &resolved["result"]["command"];
            assert!(command["tooltip"].is_string(), "{resolved}");
            assert_eq!(command["command"], "vlie.showReferences");
            assert_eq!(command["arguments"][0], uris[0]);
            assert_eq!(command["arguments"][1], lens["range"]["start"]);
            assert_eq!(
                command["arguments"][2].as_array().unwrap().len(),
                if n == 0 { 2 } else { 1 }
            );
            assert_eq!(lens["range"]["start"]["line"], lens["range"]["end"]["line"]);
            assert_eq!(resolved["result"]["range"], lens["range"]);
            assert_eq!(resolved["result"]["data"], lens["data"]);
            titles.push(command["title"].as_str().unwrap_or_default().to_owned());
        }
        assert_eq!(
            titles,
            ["2 references", "1 implementation"],
            "{}",
            files[0].0
        );
        // Open the implementation and let its initial usage collection finish.
        let kotlin = files[1].0.ends_with(".kt");
        let language = if kotlin { "kotlin" } else { "java" };
        client
            .notify(
                "textDocument/didOpen",
                json!({"textDocument": {
                    "uri": uris[1], "languageId": language, "version": 1, "text": files[1].1
                }}),
            )
            .await;
        usages_collected(&mut client).await;
        // Drain the refresh from the open before changing a usage in the body.
        client.server_request("workspace/codeLens/refresh").await;
        client.skipped.clear();
        let changed = if kotlin {
            files[1].1.replace(
                "fun self(): Shape = this",
                "fun self(): Shape { area(); return this }",
            )
        } else {
            files[1].1.replace("return this;", "area(); return this;")
        };
        client
            .notify(
                "textDocument/didChange",
                json!({
                    "textDocument": {"uri": uris[1], "version": 2},
                    "contentChanges": [{"text": changed}]
                }),
            )
            .await;
        // The save starts the count the refresh follows at once (SPC-0268).
        client
            .notify(
                "textDocument/didSave",
                json!({"textDocument": {"uri": uris[1]}}),
            )
            .await;
        let refresh = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            client.server_request("workspace/codeLens/refresh"),
        )
        .await;
        assert!(refresh.is_ok(), "{}: no refresh", files[0].0);

        let (mut client, _workspace, uris) = session_on(&files, json!({})).await;
        let eager = lenses_of(&mut client, 2, &uris[0]).await;
        assert_eq!(
            eager[0]["command"]["title"], "2 references",
            "{}: {eager:?}",
            files[0].0
        );
    }
}

/// REQ-9942: a listed lens resolves after an edit that preserves its
/// declaration's range, but a moved or deleted declaration requires a new list.
#[tokio::test]
async fn code_lens_resolve_checks_the_declaration_range_after_edits() {
    let lazy = json!({
        "textDocument": {"codeLens": {"resolveSupport": {"properties": ["command"]}}}
    });
    for (name, declarations) in [
        (
            "Target.java",
            "class Target {}\nclass Use { Target value; }\n",
        ),
        ("Target.kt", "class Target\nclass Use(val value: Target)\n"),
    ] {
        let original = format!("// before\n{declarations}");
        let (mut client, _workspace, uris) = session_on(&[(name, &original)], lazy.clone()).await;
        let uri = &uris[0];
        let lenses = lenses_of(&mut client, 2, uri).await;
        let lens = lenses
            .iter()
            .find(|lens| {
                lens["range"]["start"] == json!({"line": 1, "character": 6})
                    && lens["data"]["item"]["counts"] == "references"
            })
            .unwrap_or_else(|| panic!("{name}: {lenses:?}"));
        assert!(lens.get("command").is_none(), "{name}: {lens}");

        let mut responses = Vec::new();
        for (i, edited) in [
            format!("// a longer comment\n{declarations}"),
            format!("// before\n\n{declarations}"),
            "// before\nclass Absent {}\n".to_owned(),
        ]
        .into_iter()
        .enumerate()
        {
            client
                .notify(
                    "textDocument/didChange",
                    json!({
                        "textDocument": {"uri": uri, "version": i + 2},
                        "contentChanges": [{"text": edited}]
                    }),
                )
                .await;
            responses.push(
                client
                    .request(3 + i as i64, "codeLens/resolve", lens.clone())
                    .await,
            );
        }

        let kept = &responses[0]["result"];
        assert_eq!(kept["range"], lens["range"], "{name}: {}", responses[0]);
        assert_eq!(kept["command"]["title"], "1 reference", "{name}: {kept}");
        assert_eq!(
            kept["command"]["arguments"][1], lens["range"]["start"],
            "{name}: {kept}"
        );
        assert_eq!(
            [
                &responses[1]["error"]["code"],
                &responses[2]["error"]["code"]
            ],
            [&json!(-32801), &json!(-32801)],
            "{name}: moved: {}, deleted: {}",
            responses[1],
            responses[2]
        );
    }
}

#[tokio::test]
async fn code_lens_resolve_rejects_kind_removed_by_edit() {
    let lazy = json!({
        "textDocument": {"codeLens": {"resolveSupport": {"properties": ["command"]}}}
    });
    for (name, original, edited) in [
        (
            "Base.java",
            "class Base {}\nclass Derived extends Base {}\n",
            "class Base {}\nclass Derived {}\n",
        ),
        (
            "Base.kt",
            "open class Base\nclass Derived : Base()\n",
            "open class Base\nclass Derived\n",
        ),
    ] {
        let (mut client, _workspace, uris) = session_on(&[(name, original)], lazy.clone()).await;
        let uri = &uris[0];
        let lenses = lenses_of(&mut client, 2, uri).await;
        let lens = lenses
            .iter()
            .find(|lens| {
                lens["range"]["start"]["line"] == 0
                    && lens["data"]["item"]["counts"] == "implementations"
            })
            .unwrap_or_else(|| panic!("{name}: {lenses:?}"));
        client
            .notify(
                "textDocument/didChange",
                json!({
                    "textDocument": {"uri": uri, "version": 2},
                    "contentChanges": [{"text": edited}]
                }),
            )
            .await;
        let current = lenses_of(&mut client, 3, uri).await;
        assert!(
            !current.iter().any(|value| {
                value["range"] == lens["range"]
                    && value["data"]["item"]["counts"] == "implementations"
            }),
            "{name}: {current:?}"
        );
        let resolved = client.request(4, "codeLens/resolve", lens.clone()).await;
        assert_eq!(resolved["error"]["code"], -32801, "{name}: {resolved}");
        finish_session(&mut client, 5).await;
    }
}

/// REQ-9942: a listed lens becomes stale when its document is removed.
#[tokio::test]
async fn code_lens_resolve_rejects_a_removed_document() {
    let lazy = json!({
        "textDocument": {"codeLens": {"resolveSupport": {"properties": ["command"]}}}
    });
    for (name, source) in [
        ("Target.java", "class Target {}\n"),
        ("Target.kt", "class Target\n"),
    ] {
        let (mut client, workspace, uris) = session_on(&[(name, source)], lazy.clone()).await;
        let uri = &uris[0];
        let mut lenses = lenses_of(&mut client, 2, uri).await;
        let lens = lenses.pop().unwrap_or_else(|| panic!("{name}: no lens"));
        assert!(lens.get("command").is_none(), "{name}: {lens}");

        std::fs::remove_file(workspace.path().join(name)).unwrap();
        client
            .notify(
                "textDocument/didClose",
                json!({"textDocument": {"uri": uri}}),
            )
            .await;
        let listed = client
            .request(
                3,
                "textDocument/codeLens",
                json!({"textDocument": {"uri": uri}}),
            )
            .await;
        assert_eq!(listed.get("result"), Some(&Value::Null), "{name}: {listed}");
        let resolved = client.request(4, "codeLens/resolve", lens).await;
        assert_eq!(resolved["error"]["code"], -32801, "{name}: {resolved}");
    }
}

/// Wait for the usage collection to deliver its counts, which the server
/// traces as it takes them.
async fn usages_collected(client: &mut TestClient) {
    let deadline = deadline();
    loop {
        let message = client
            .receive_by(deadline, "the trace that the usage collection finished")
            .await;
        let finished = message.get("method") == Some(&json!("$/logTrace"))
            && message["params"]["message"] == "usage collection finished";
        client.skipped.push(message);
        if finished {
            return;
        }
    }
}

/// REQ-3988: an edit that cancels the usage collection leaves it to run
/// again once edits pause, so it finishes with no save after the edit.
#[tokio::test]
async fn the_usage_collection_finishes_after_an_edit_without_a_save() {
    // Enough calls that the collection the save starts still runs when
    // the edit sent right behind the save lands.
    let classes = 60;
    let files: Vec<(String, String)> = (0..classes)
        .map(|n| {
            let next = (n + 1) % classes;
            (
                format!("C{n}.java"),
                format!(
                    "class C{n} {{ int f() {{ return new C{next}().f() + new C{next}().f(); }} }}\n"
                ),
            )
        })
        .collect();
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    let (mut client, _workspace, uris) = session_on(&files, json!({})).await;
    usages_collected(&mut client).await;
    client.skipped.clear();
    client
        .notify(
            "textDocument/didSave",
            json!({"textDocument": {"uri": uris[0]}}),
        )
        .await;
    client
        .notify(
            "textDocument/didChange",
            json!({
                "textDocument": {"uri": uris[0], "version": 2},
                "contentChanges": [{"text": format!("{}\n", files[0].1)}]
            }),
        )
        .await;
    usages_collected(&mut client).await;
}

/// REQ-9870: `executeCommandProvider` lists the registry, a registered
/// command runs, and any other name gets `InvalidParams`.
#[tokio::test]
async fn commands_run_from_one_registry() {
    let workspace = tempfile::tempdir().unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path());
    let (mut client, server) = start();
    let initialized = client
        .request(
            1,
            "initialize",
            json!({"processId": null, "rootUri": root.0, "capabilities": {
                "textDocument": {"codeAction": {
                    "codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["quickfix"]}},
                    "documentationSupport": true
                }}
            }}),
        )
        .await;
    let commands = &initialized["result"]["capabilities"]["executeCommandProvider"]["commands"];
    assert_eq!(
        commands,
        &json!([
            "vlie.sync",
            "vlie.restart",
            "vlie.showReferences",
            "vlie.openBuildFile",
            "vlie.explainActionKind",
            "vlie.applyCodeAction",
            "vlie.refactorWithOptions",
            "vlie.completion.accepted"
        ])
    );
    // REQ-9876: each code action kind has one documentation entry, whose
    // command explains it.
    let documentation =
        initialized["result"]["capabilities"]["codeActionProvider"]["documentation"]
            .as_array()
            .cloned()
            .unwrap_or_else(|| panic!("{initialized}"));
    let kinds: Vec<&str> = documentation
        .iter()
        .filter_map(|d| d["kind"].as_str())
        .collect();
    assert_eq!(
        kinds,
        [
            "quickfix",
            "source.organizeImports",
            "source.fixAll",
            "refactor.rewrite",
            "refactor.extract"
        ]
    );
    client.notify("initialized", json!({})).await;
    assert_eq!(
        initialized["result"]["capabilities"]["codeActionProvider"]["codeActionKinds"],
        json!(kinds)
    );
    for (n, entry) in documentation.iter().enumerate() {
        assert_eq!(entry["command"]["command"], "vlie.explainActionKind");
        assert_eq!(entry["command"]["arguments"], json!([entry["kind"]]));
        let command = &entry["command"];
        let ran = client
            .request(
                10 + n as i64,
                "workspace/executeCommand",
                json!({"command": command["command"], "arguments": command["arguments"]}),
            )
            .await;
        assert!(ran.get("error").is_none(), "{ran}");
        let shown = client.notification("window/showMessage").await;
        assert!(
            shown["params"]["message"]
                .as_str()
                .is_some_and(|m| !m.is_empty()),
            "{shown}"
        );
    }
    let locations = json!([{"uri": root.0, "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}}]);
    let shown = client
        .request(
            2,
            "workspace/executeCommand",
            json!({"command": "vlie.showReferences", "arguments": [root.0, {"line": 0, "character": 0}, locations]}),
        )
        .await;
    assert_eq!(shown["result"], locations, "{shown}");
    let unknown = client
        .request(
            3,
            "workspace/executeCommand",
            json!({"command": "vlie.nothing"}),
        )
        .await;
    assert_eq!(unknown["error"]["code"], -32602, "{unknown}");
    let shutdown = client.request(30, "shutdown", Value::Null).await;
    assert!(shutdown.get("error").is_none(), "{shutdown}");
    client.notify("exit", Value::Null).await;
    assert_eq!(server.await.unwrap(), 0);
}

/// REQ-9956: an event the log keeps reaches a tracing client as
/// `$/logTrace`, with its target and fields at `verbose`, and a client
/// that traces at `off` gets none.
#[tokio::test]
async fn the_log_reaches_the_clients_trace() {
    use tracing_subscriber::layer::SubscriberExt;
    let (mut verbose, _a) = initialized_with(json!({"trace": "verbose"})).await;
    let (mut silent, _b) = silent_session().await;
    // The subscriber is this thread's alone, so no other test's event
    // reaches these sessions. `logging::SESSIONS` is process-wide, though,
    // so under `cargo test` the probe also reaches the sessions of tests
    // running beside this one, which nextest's process per test rules out.
    tracing::subscriber::with_default(
        tracing_subscriber::registry().with(vlie_lsp::logging::ClientLog),
        || tracing::info!(probe = 7, "a probe note"),
    );
    let deadline = deadline();
    let logged = loop {
        let logged = verbose.notification_by("$/logTrace", deadline).await;
        if logged["params"]["message"] == "INFO a probe note" {
            break logged;
        }
    };
    let detail = logged["params"]["verbose"].as_str().unwrap();
    assert!(detail.contains("probe=7"), "{detail}");
    assert!(
        detail.starts_with(module_path!()),
        "the target leads: {detail}"
    );

    silent.request(2, "shutdown", Value::Null).await;
    assert!(
        !silent.skipped.iter().any(|m| m["method"] == "$/logTrace"),
        "nothing is traced at off"
    );
}

/// REQ-0932, REQ-9956: a routine warning reaches a client as one typed
/// `window/logMessage` at warning severity, whatever its trace level, and
/// is not repeated as `$/logTrace`.
#[tokio::test]
async fn a_routine_warning_is_sent_once_typed() {
    use tracing_subscriber::layer::SubscriberExt;
    let (mut verbose, _a) = initialized_with(json!({"trace": "verbose"})).await;
    let (mut silent, _b) = silent_session().await;
    tracing::subscriber::with_default(
        tracing_subscriber::registry().with(vlie_lsp::logging::ClientLog),
        || tracing::warn!(probe = 3, "a routine warning"),
    );
    let deadline = deadline();
    for client in [&mut verbose, &mut silent] {
        let logged = loop {
            let logged = client.notification_by("window/logMessage", deadline).await;
            if logged["params"]["message"] == "a routine warning probe=3" {
                break logged;
            }
        };
        assert_eq!(logged["params"]["type"], 2, "{logged}");
        client.request(2, "shutdown", Value::Null).await;
        let repeated = |m: &Value| {
            m["method"] == "$/logTrace"
                && m["params"]["message"]
                    .as_str()
                    .is_some_and(|t| t.contains("routine warning"))
        };
        assert!(!client.skipped.iter().any(repeated), "{:?}", client.skipped);
    }
}

/// REQ-8808: indexing reports "Indexing: N/M files" with the percentage of
/// the files read, and ends once the workspace is indexed.
#[tokio::test]
async fn indexing_reports_the_files_it_read() {
    let workspace = tempfile::tempdir().unwrap();
    // Byte-identical files are indexed once, so each holds its own class.
    for (name, text) in [
        ("A.java", "class A {}\n"),
        ("B.java", "class B {}\n"),
        ("C.kt", "class C\n"),
    ] {
        std::fs::write(workspace.path().join(name), text).unwrap();
    }
    let root = vlie_lsp::uri::from_path(workspace.path());
    let (mut client, _server) = start();
    client
        .request(
            1,
            "initialize",
            json!({
                "processId": null,
                "rootUri": root.0,
                "capabilities": {"window": {"workDoneProgress": true}}
            }),
        )
        .await;
    client.notify("initialized", json!({})).await;
    let mut reports = Vec::new();
    let deadline = deadline();
    let ended = loop {
        let progress = client.notification_by("$/progress", deadline).await;
        let value = progress["params"]["value"].clone();
        match value["kind"].as_str() {
            Some("report") => reports.push((
                value["message"].as_str().unwrap().to_owned(),
                value["percentage"].as_u64().unwrap(),
            )),
            Some("end") => break value,
            _ => {}
        }
    };
    let counted: Vec<(&str, u64)> = reports
        .iter()
        .filter(|(message, _)| !message.contains(", "))
        .map(|(message, percentage)| (message.as_str(), *percentage))
        .collect();
    assert_eq!(
        counted,
        [
            ("Indexing: 0/3 files", 0),
            ("Indexing: 1/3 files", 33),
            ("Indexing: 2/3 files", 66),
            ("Indexing: 3/3 files", 100),
        ]
    );
    assert!(
        reports
            .iter()
            .skip(counted.len())
            .all(
                |(message, percentage)| message.starts_with("Indexing: 3/3 files, ")
                    && *percentage == 100
            ),
        "{reports:?}"
    );
    assert_eq!(ended["message"], "Indexed 3 files");
}

/// REQ-9957, REQ-9958, REQ-8260: the debug requests answer an open Java
/// and Kotlin document, `null` for a document the server doesn't hold, and
/// the session's metrics, and the `initialize` result lists them.
#[tokio::test]
async fn debug_requests_show_the_trees_and_the_metrics() {
    let workspace = tempfile::tempdir().unwrap();
    let java = workspace.path().join("A.java");
    let kotlin = workspace.path().join("K.kt");
    std::fs::write(&java, "class A { void f() {} }\n").unwrap();
    std::fs::write(&kotlin, "class K { fun g() = 1 }\n").unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path());
    let (mut client, _server) = start();
    let initialized = client
        .request(
            1,
            "initialize",
            json!({"processId": null, "rootUri": root.0, "capabilities": {}}),
        )
        .await;
    assert_eq!(
        initialized["result"]["capabilities"]["experimental"]["vlie"]["requests"],
        json!([
            "vlie/syntaxTree",
            "vlie/itemTree",
            "vlie/metrics",
            "vlie/textSearch"
        ])
    );
    let capabilities = &initialized["result"]["capabilities"];
    let protocol = &capabilities["experimental"]["vlie"];
    assert_eq!(protocol["protocol"], vlie_lsp::protocol::EDITOR_PROTOCOL);
    assert_eq!(
        protocol["commands"],
        capabilities["executeCommandProvider"]["commands"]
    );
    let schema = vlie_lsp::workspace::settings_schema();
    let settings = protocol["settings"].as_array().unwrap();
    let properties = schema["properties"].as_object().unwrap();
    assert_eq!(settings.len(), properties.len());
    assert!(
        settings
            .iter()
            .all(|key| properties.contains_key(key.as_str().unwrap()))
    );
    assert_eq!(protocol["serverRequests"], json!(["vlie/inputRequest"]));
    assert_eq!(
        protocol["initializationOptions"],
        json!(["jobs", "telemetry", "trusted"])
    );
    assert_eq!(
        protocol["uriSchemes"],
        json!([vlie_lsp::uri::LIBRARY_SCHEME])
    );
    client.notify("initialized", json!({})).await;
    for (path, language, class, function) in
        [(&java, "java", "A", "f"), (&kotlin, "kotlin", "K", "g")]
    {
        let uri = vlie_lsp::uri::from_path(path).0;
        let text = std::fs::read_to_string(path).unwrap();
        client
            .notify(
                "textDocument/didOpen",
                json!({"textDocument": {"uri": uri, "languageId": language, "version": 1, "text": text}}),
            )
            .await;
        let syntax = client
            .request(2, "vlie/syntaxTree", json!({"textDocument": {"uri": uri}}))
            .await;
        let syntax = syntax["result"]
            .as_str()
            .unwrap_or_else(|| panic!("{syntax}"));
        assert!(syntax.contains(&format!("\"{class}\"")), "{syntax}");
        assert!(syntax.contains("@0.."), "each line has its range: {syntax}");
        let items = client
            .request(3, "vlie/itemTree", json!({"textDocument": {"uri": uri}}))
            .await;
        let items = items["result"]
            .as_str()
            .unwrap_or_else(|| panic!("{items}"));
        assert!(items.contains(&format!("\"{class}\"")), "{items}");
        assert!(items.contains(&format!("\"{function}\"")), "{items}");
    }
    let missing = vlie_lsp::uri::from_path(&workspace.path().join("Missing.java")).0;
    let none = client
        .request(
            4,
            "vlie/syntaxTree",
            json!({"textDocument": {"uri": missing}}),
        )
        .await;
    assert_eq!(none["result"], Value::Null, "{none}");

    let metrics = client.request(5, "vlie/metrics", Value::Null).await;
    let metrics = &metrics["result"];
    assert_eq!(metrics["availability"], "FullSemantic", "{metrics}");
    assert_eq!(metrics["openDocuments"], 2, "{metrics}");
    assert!(metrics["files"].as_u64().unwrap() >= 2, "{metrics}");
    assert!(
        !metrics["workCounts"].as_object().unwrap().is_empty(),
        "{metrics}"
    );
    assert_eq!(
        metrics["phaseTimesMs"],
        Value::Null,
        "phase spans stay off by default: {metrics}"
    );
    assert!(metrics.get("memory").is_none(), "{metrics}");
}

/// The memory snapshot is opt-in and ranks actual retained query memos.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn memory_metrics_rank_query_memos_after_background_work() {
    let text = "class A { int f() { return 1; } }\n";
    let workspace = tempfile::tempdir().unwrap();
    let file = workspace.path().join("A.java");
    std::fs::write(&file, text).unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path()).0;
    let uri = vlie_lsp::uri::from_path(&file).0;
    let (mut client, _server) = start();
    client
        .request(
            1,
            "initialize",
            json!({
                "rootUri": root,
                "trace": "messages",
                "capabilities": {"textDocument": {"diagnostic": {}}}
            }),
        )
        .await;
    client.notify("initialized", json!({})).await;
    usages_collected(&mut client).await;
    client
        .notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "languageId": "java", "version": 1, "text": text}}),
        )
        .await;
    client
        .request(2, "vlie/syntaxTree", json!({"textDocument": {"uri": uri}}))
        .await;
    // The syntax response can arrive before other snapshots have drained.
    let until = deadline();
    let mut id = 3;
    let metrics = loop {
        let response = client
            .request(id, "vlie/metrics", json!({"memory": true}))
            .await;
        if response["result"].get("memory").is_some() {
            break response;
        }
        assert!(Instant::now() < until, "no memory snapshot: {response}");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        id += 1;
    };
    let memory = &metrics["result"]["memory"];
    assert!(memory["rssBytes"].as_u64().unwrap() > 0, "{metrics}");
    let queries = memory["queries"].as_array().unwrap();
    assert!(
        queries.iter().any(|row| row["query"] == "full_cst"
            && row["memos"].as_u64().unwrap() > 0
            && row["bytes"].as_u64().unwrap() > 0),
        "{queries:?}"
    );
    assert!(
        queries.windows(2).all(|pair| {
            pair[0]["bytes"].as_u64().unwrap() >= pair[1]["bytes"].as_u64().unwrap()
        })
    );
}

/// REQ-9950: writing a `.vlie.toml` that turns a code off asks the client
/// to pull again and drops the code, and deleting the file brings it back,
/// with no restart.
#[tokio::test]
async fn a_changed_vlie_toml_applies_without_a_restart() {
    let files = [
        ("A.java", "import p.Helper;\nclass A {}\n"),
        ("p/Helper.java", "package p;\npublic class Helper {}\n"),
    ];
    let capabilities = json!({
        "textDocument": {"diagnostic": {}},
        "workspace": {"diagnostics": {"refreshSupport": true}}
    });
    let (mut client, workspace, uris) = session_on(&files, capabilities).await;
    async fn codes(client: &mut TestClient, id: i64, uri: &str) -> Vec<String> {
        let pulled = client
            .request(
                id,
                "textDocument/diagnostic",
                json!({"textDocument": {"uri": uri}}),
            )
            .await;
        pulled["result"]["items"]
            .as_array()
            .unwrap_or_else(|| panic!("{pulled}"))
            .iter()
            .filter_map(|d| d["code"].as_str().map(str::to_owned))
            .collect()
    }
    let shown = codes(&mut client, 2, &uris[0]).await;
    assert!(shown.contains(&"J50001".to_owned()), "{shown:?}");

    let config = workspace.path().join(".vlie.toml");
    let config_uri = vlie_lsp::uri::from_path(&config).0;
    let changed = |kind: u32| json!({"changes": [{"uri": config_uri, "type": kind}]});
    std::fs::write(&config, "[lint.rules]\n\"J50001\" = \"off\"\n").unwrap();
    client.skipped.clear();
    client
        .notify("workspace/didChangeWatchedFiles", changed(1))
        .await;
    let refresh = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        client.server_request("workspace/diagnostic/refresh"),
    )
    .await;
    assert!(refresh.is_ok(), "no diagnostic refresh");
    let off = codes(&mut client, 3, &uris[0]).await;
    assert!(!off.contains(&"J50001".to_owned()), "{off:?}");

    std::fs::remove_file(&config).unwrap();
    client
        .notify("workspace/didChangeWatchedFiles", changed(3))
        .await;
    let back = codes(&mut client, 4, &uris[0]).await;
    assert!(back.contains(&"J50001".to_owned()), "{back:?}");
}

/// REQ-1497: writing a `lombok.config` that flags `@Getter` reports it on
/// the class that carries one, and deleting the file takes the report away,
/// with no restart. A project with no build hides resolution diagnostics,
/// so the plugin's own report shows what it read.
#[tokio::test]
async fn a_changed_lombok_config_applies_without_a_restart() {
    let files = [
        (
            "p/A.java",
            "package p;\n@lombok.Getter\nclass A {\n    int size;\n}\n",
        ),
        (
            "lombok/Getter.java",
            "package lombok;\npublic @interface Getter {}\n",
        ),
        (".vlie.toml", "[extensions]\nenable = [\"lombok\"]\n"),
    ];
    let capabilities = json!({
        "textDocument": {"diagnostic": {}},
        "workspace": {"diagnostics": {"refreshSupport": true}}
    });
    let (mut client, workspace, uris) = session_on(&files, capabilities).await;
    async fn codes(client: &mut TestClient, id: i64, uri: &str) -> Vec<String> {
        let pulled = client
            .request(
                id,
                "textDocument/diagnostic",
                json!({"textDocument": {"uri": uri}}),
            )
            .await;
        pulled["result"]["items"]
            .as_array()
            .unwrap_or_else(|| panic!("{pulled}"))
            .iter()
            .filter_map(|d| d["code"].as_str().map(str::to_owned))
            .collect()
    }
    let before = codes(&mut client, 2, &uris[0]).await;
    assert!(!before.contains(&"J33059".to_owned()), "{before:?}");

    let config = workspace.path().join("p/lombok.config");
    let config_uri = vlie_lsp::uri::from_path(&config).0;
    let changed = |kind: u32| json!({"changes": [{"uri": config_uri, "type": kind}]});
    client.skipped.clear();
    std::fs::write(&config, "lombok.getter.flagUsage = ERROR\n").unwrap();
    client
        .notify("workspace/didChangeWatchedFiles", changed(1))
        .await;
    // The first analysis with the plugin's configuration can be slow on a
    // loaded machine.
    let refresh = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        client.server_request("workspace/diagnostic/refresh"),
    )
    .await;
    assert!(refresh.is_ok(), "no diagnostic refresh");
    let flagged = codes(&mut client, 3, &uris[0]).await;
    assert!(flagged.contains(&"J33059".to_owned()), "{flagged:?}");

    std::fs::remove_file(&config).unwrap();
    client
        .notify("workspace/didChangeWatchedFiles", changed(3))
        .await;
    let back = codes(&mut client, 4, &uris[0]).await;
    assert!(!back.contains(&"J33059".to_owned()), "{back:?}");
}

// Leave evidence that the server invoked the workspace build, then fail
// immediately so the test can wait for the sync report without a real Gradle.
fn install_recording_wrapper(root: &std::path::Path) -> std::path::PathBuf {
    #[cfg(unix)]
    {
        let wrapper = root.join("gradlew");
        vlie_test_support::write_executable(
            &wrapper,
            "#!/bin/sh\necho \"$*\" >> ran.marker\necho 'test Gradle wrapper ran' >&2\nexit 1\n",
        )
        .unwrap();
    }
    #[cfg(windows)]
    vlie_test_support::write_executable(
        root.join("gradlew.bat"),
        "@echo %* >> ran.marker\r\necho test Gradle wrapper ran 1>&2\r\nexit /b 1\r\n",
    )
    .unwrap();
    root.join("ran.marker")
}

// The client sends each file event itself. Register its watchers so the
// native fallback cannot deliver the same edit before the settings change.
// Indexing ends first, so the build files the test writes are not there when
// the folder is checked for a first sync.
async fn build_file_session(trusted: bool) -> (TestClient, tempfile::TempDir) {
    let (mut client, workspace) = initialized_with(json!({
        "capabilities": {"workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}},
        "initializationOptions": {"trusted": trusted},
        "trace": "messages"
    }))
    .await;
    client.indexed().await;
    (client, workspace)
}

/// REQ-9824: a changed build file asks before it syncs, and syncs at once,
/// with no question, once the user sets `vlie.sync` to `"automatic"`.
#[tokio::test]
async fn a_changed_build_file_asks_unless_the_user_opted_into_sync() {
    let (mut client, workspace) = build_file_session(true).await;
    let marker = install_recording_wrapper(workspace.path());
    std::fs::write(
        workspace.path().join(".vlie.toml"),
        "[sync]\noffline = true\n[sync.gradle]\nproperties = { feature = 'enabled' }\n",
    )
    .unwrap();
    let build = workspace.path().join("build.gradle");
    let changed = |n: u32| {
        std::fs::write(&build, format!("plugins {{ id 'java' }}\n// {n}\n")).unwrap();
        json!({"changes": [{"uri": vlie_lsp::uri::from_path(&build).0, "type": 2}]})
    };
    client
        .notify("workspace/didChangeWatchedFiles", changed(1))
        .await;
    let asked = tokio::time::timeout(PATIENCE, client.server_request("window/showMessageRequest"))
        .await
        .expect("the server asks whether to sync");
    assert!(
        asked["params"]["message"]
            .as_str()
            .is_some_and(|m| m.starts_with("build.gradle changed")),
        "{asked}"
    );

    assert!(!marker.exists(), "Ask must wait for the user to accept");
    client
        .notify(
            "workspace/didChangeConfiguration",
            json!({"settings": {"vlie": {"sync": "automatic"}}}),
        )
        .await;
    // The server also watches the disk, so a file event it takes before the
    // setting lands asks about whatever the file holds by then. The answer to
    // a request shows the server took the setting, before the file changes.
    client
        .request(2, "workspace/symbol", json!({"query": ""}))
        .await;
    client.skipped.clear();
    client
        .notify("workspace/didChangeWatchedFiles", changed(2))
        .await;
    // The server traces a sync's start, whatever the build tool then does
    // on this machine and however long it takes.
    tokio::time::timeout(std::time::Duration::from_secs(60), async {
        loop {
            let traced = client.notification("$/logTrace").await;
            if traced["params"]["message"]
                .as_str()
                .is_some_and(|m| m.starts_with("project sync of") && m.ends_with("started"))
            {
                return traced;
            }
        }
    })
    .await
    .expect("an opted-in sync runs at once");
    let ran = tokio::time::timeout(std::time::Duration::from_secs(60), async {
        loop {
            let logged = client.notification("window/logMessage").await;
            if logged["params"]["message"]
                .as_str()
                .is_some_and(|message| message.starts_with("project sync"))
            {
                return logged;
            }
        }
    })
    .await
    .expect("the local Gradle wrapper reports its error");
    // The wrapper's failure reaches the client as an error (REQ-9822).
    assert_eq!(ran["params"]["type"], 1, "{ran}");
    assert!(
        ran["params"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("test Gradle wrapper ran")),
        "{ran}"
    );
    assert!(
        marker.is_file(),
        "automatic sync must run the wrapper: {ran}"
    );
    let args = std::fs::read_to_string(&marker).unwrap();
    assert!(args.contains("--offline"), "{args}");
    assert!(args.contains("-Pfeature=enabled"), "{args}");
    let failure = client.server_request("window/showMessageRequest").await;
    assert_eq!(failure["params"]["type"], 1, "{failure}");
    assert_eq!(
        failure["params"]["actions"],
        json!([{"title": "Show Log"}, {"title": "Retry"}]),
        "{failure}"
    );
    assert!(
        !client
            .skipped
            .iter()
            .any(|m| m["method"] == "window/showMessageRequest"),
        "the server asked although the user opted in: {:?}",
        client.skipped
    );
}

/// REQ-0756, REQ-0757: in an untrusted workspace, editing a build file neither
/// prompts via `window/showMessageRequest` nor runs a wrapper script under
/// either `Ask` or `Automatic`.
#[tokio::test]
async fn an_untrusted_workspace_neither_prompts_nor_syncs_on_build_file_edits() {
    let (mut client, workspace) = build_file_session(false).await;
    let root = workspace.path();
    let marker = install_recording_wrapper(root);
    let build = root.join("build.gradle.kts");
    let notify_change = |n: u32| {
        std::fs::write(&build, format!("plugins {{ java }}\n// {n}\n")).unwrap();
        json!({"changes": [{"uri": vlie_lsp::uri::from_path(&build).0, "type": 2}]})
    };

    // Under default Ask mode: logs refusal and sends no prompt.
    client
        .notify("workspace/didChangeWatchedFiles", notify_change(1))
        .await;
    let refused_ask = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let logged = client.notification("window/logMessage").await;
            if logged["params"]["message"]
                .as_str()
                .is_some_and(|m| m.contains("this workspace isn't trusted"))
            {
                return logged;
            }
        }
    })
    .await
    .expect("untrusted Ask mode must log trust refusal");
    assert!(
        !refused_ask["params"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("--no-sync")),
        "the language server has no --no-sync flag to offer: {refused_ask}"
    );
    assert!(
        !client
            .skipped
            .iter()
            .any(|m| m["method"] == "window/showMessageRequest"),
        "untrusted workspace must not prompt: {refused_ask}"
    );
    assert!(!marker.exists());

    // Under Automatic mode: still refuses and runs no wrapper.
    client
        .notify(
            "workspace/didChangeConfiguration",
            json!({"settings": {"vlie": {"sync": "automatic"}}}),
        )
        .await;
    client
        .notify("workspace/didChangeWatchedFiles", notify_change(2))
        .await;
    let refused_auto = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let logged = client.notification("window/logMessage").await;
            if logged["params"]["message"]
                .as_str()
                .is_some_and(|m| m.contains("this workspace isn't trusted"))
            {
                return logged;
            }
        }
    })
    .await
    .expect("untrusted Automatic mode must log trust refusal");
    assert!(
        !client
            .skipped
            .iter()
            .any(|m| m["method"] == "window/showMessageRequest"),
        "untrusted workspace must not prompt: {refused_auto}"
    );
    assert!(!marker.exists(), "untrusted wrapper must never execute");
}

/// REQ-9860 and REQ-9930 cover semicolon indentation in both languages.
#[tokio::test]
async fn typing_a_semicolon_indents_the_statement_line() {
    for (name, text) in [
        (
            "A.java",
            "class A {\n    void run() {\nint x = 1;\n    }\n}\n",
        ),
        ("A.kt", "class A {\n    fun run() {\nval x = 1;\n    }\n}\n"),
    ] {
        let (mut client, _workspace, uris) = session_on(&[(name, text)], json!({})).await;
        let semicolon = client
            .request(
                2,
                "textDocument/onTypeFormatting",
                json!({
                    "textDocument": {"uri": uris[0]},
                    "position": {"line": 2, "character": 10},
                    "ch": ";",
                    "options": {"tabSize": 4, "insertSpaces": true},
                }),
            )
            .await;
        assert_eq!(
            semicolon["result"],
            json!([{"range": {"start": {"line": 2, "character": 0}, "end": {"line": 2, "character": 0}}, "newText": "        "}]),
            "{name}: {semicolon}"
        );
    }
}

#[tokio::test]
async fn on_type_uses_the_clients_tab_width_to_fit_arguments() {
    let name = "x".repeat(108);
    for (file, method) in [("A.java", "void run()"), ("A.kt", "fun run()")] {
        let source = format!("class A {{\n\t{method} {{\n\t\tfoo(\n{name});\n\t}}\n}}\n");
        let (mut client, _workspace, uris) = session_on(&[(file, &source)], json!({})).await;
        for (size, indent) in [(2, "\t\t"), (4, "\t\t\t")] {
            let edit = client
                .request(
                    size,
                    "textDocument/onTypeFormatting",
                    json!({
                        "textDocument": {"uri": uris[0]},
                        "position": {"line": 3, "character": 0},
                        "ch": "\n",
                        "options": {"tabSize": size, "insertSpaces": false}
                    }),
                )
                .await;
            assert_eq!(
                edit["result"],
                json!([{
                    "range": {"start": {"line": 3, "character": 0}, "end": {"line": 3, "character": 0}},
                    "newText": indent
                }]),
                "{file}, tabSize={size}: {edit}"
            );
        }
    }
}

/// REQ-9860, REQ-9972: a newline after an opening brace indents the new
/// line, and a `}` typed first on its line dedents it, in Java and Kotlin,
/// through `textDocument/onTypeFormatting`.
#[tokio::test]
async fn typing_a_newline_or_a_brace_indents_the_line() {
    let cases = [
        ("A.java", "class A {\n    void run() {\n\n        }\n}\n"),
        ("A.kt", "class A {\n    fun run() {\n\n        }\n}\n"),
    ];
    for (name, text) in cases {
        let (mut client, _workspace, uris) = session_on(&[(name, text)], json!({})).await;
        let options = json!({"tabSize": 4, "insertSpaces": true});
        let newline = client
            .request(
                2,
                "textDocument/onTypeFormatting",
                json!({
                    "textDocument": {"uri": uris[0]},
                    "position": {"line": 2, "character": 0},
                    "ch": "\n",
                    "options": options,
                }),
            )
            .await;
        assert_eq!(
            newline["result"],
            json!([{"range": {"start": {"line": 2, "character": 0}, "end": {"line": 2, "character": 0}}, "newText": "        "}]),
            "{name}: {newline}"
        );
        let brace = client
            .request(
                3,
                "textDocument/onTypeFormatting",
                json!({
                    "textDocument": {"uri": uris[0]},
                    "position": {"line": 3, "character": 9},
                    "ch": "}",
                    "options": options,
                }),
            )
            .await;
        assert_eq!(
            brace["result"],
            json!([{"range": {"start": {"line": 3, "character": 0}, "end": {"line": 3, "character": 8}}, "newText": "    "}]),
            "{name}: {brace}"
        );
    }
}

/// The column of byte `byte` of `line` in the position encoding `encoding`.
fn column_in(line: &str, byte: usize, encoding: &str) -> usize {
    let before = &line[..byte];
    match encoding {
        "utf-8" => before.len(),
        "utf-32" => before.chars().count(),
        _ => before.encode_utf16().count(),
    }
}

/// REQ-9928, ADR-0441: every navigation answer on a line where a character
/// outside the Basic Multilingual Plane comes before the name counts its
/// columns in the encoding the session negotiated, because the three
/// encodings differ there (the emoji is 4 bytes, 2 UTF-16 units and 1
/// character) and a server that converts one request's columns by another
/// encoding's rule lands the editor's cursor beside the name.
///
/// Definition, references, highlights and rename each name the same uses of
/// `B`, and each range is the one the encoding counts.
#[tokio::test]
async fn navigation_counts_columns_in_the_negotiated_encoding() {
    for (name, first, declaration, needles) in [
        (
            "A.java",
            "class A { String s = \"😀\"; B one; B two; }",
            "class B {}",
            ["B one", "B two"],
        ),
        (
            "A.kt",
            "class A { val s = \"😀\"; lateinit var one: B; lateinit var two: B }",
            "class B",
            ["B; lateinit", "B }"],
        ),
    ] {
        let text = format!("{first}\n{declaration}\n");
        let uses: Vec<usize> = needles
            .iter()
            .flat_map(|needle| first.match_indices(needle).map(|(i, _)| i))
            .collect();
        assert_eq!(uses.len(), 2);
        for encoding in ["utf-16", "utf-8", "utf-32"] {
            let capabilities = json!({
                "general": {"positionEncodings": [encoding]},
                "textDocument": {"definition": {"linkSupport": true}}
            });
            let (mut client, _workspace, uris) = session_on(&[(name, &text)], capabilities).await;
            let uri = &uris[0];
            let col = |byte: usize| column_in(first, byte, encoding);
            let range_of = |byte: usize, len: usize| {
                json!({"start": {"line": 0, "character": col(byte)},
                   "end": {"line": 0, "character": col(byte + len)}})
            };
            let at = |byte: usize| json!({"textDocument": {"uri": uri}, "position": {"line": 0, "character": col(byte)}});

            let defined = client
                .request(2, "textDocument/definition", at(uses[0]))
                .await;
            let link = &defined["result"][0];
            assert_eq!(
                link["originSelectionRange"],
                range_of(uses[0], 1),
                "{encoding}: {defined}"
            );
            assert_eq!(
                link["targetSelectionRange"],
                json!({"start": {"line": 1, "character": 6}, "end": {"line": 1, "character": 7}}),
                "{encoding}: {defined}"
            );

            let mut params = at(uses[1]);
            params["context"] = json!({"includeDeclaration": false});
            let referenced = client.request(3, "textDocument/references", params).await;
            let mut found: Vec<Value> = referenced["result"]
                .as_array()
                .unwrap_or_else(|| panic!("{encoding}: {referenced}"))
                .iter()
                .map(|l| l["range"].clone())
                .collect();
            found.sort_by_key(|r| r["start"]["character"].as_u64());
            assert_eq!(
                found,
                [range_of(uses[0], 1), range_of(uses[1], 1)],
                "{encoding}: {referenced}"
            );

            let highlighted = client
                .request(4, "textDocument/documentHighlight", at(uses[1]))
                .await;
            assert!(
                highlighted["result"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|highlight| highlight["kind"] == 1)
            );
            let mut marked: Vec<Value> = highlighted["result"]
                .as_array()
                .unwrap_or_else(|| panic!("{encoding}: {highlighted}"))
                .iter()
                .filter(|h| h["range"]["start"]["line"] == 0)
                .map(|h| h["range"].clone())
                .collect();
            marked.sort_by_key(|r| r["start"]["character"].as_u64());
            assert_eq!(
                marked,
                [range_of(uses[0], 1), range_of(uses[1], 1)],
                "{encoding}: {highlighted}"
            );

            let mut params = at(uses[0]);
            params["newName"] = json!("Bee");
            let renamed = client.request(5, "textDocument/rename", params).await;
            let mut edits: Vec<Value> = renamed["result"]["changes"][uri]
                .as_array()
                .unwrap_or_else(|| panic!("{encoding}: {renamed}"))
                .iter()
                .filter(|e| e["range"]["start"]["line"] == 0)
                .map(|e| e["range"].clone())
                .collect();
            edits.sort_by_key(|r| r["start"]["character"].as_u64());
            assert_eq!(
                edits,
                [range_of(uses[0], 1), range_of(uses[1], 1)],
                "{encoding}: {renamed}"
            );
        }
    }
}

/// REQ-9930, REQ-9859, REQ-9831, REQ-1425: full document formatting, single-
/// and multi-range formatting, and save-time formatting (`willSaveWaitUntil`)
/// work identically across Java and Kotlin documents.
#[tokio::test]
async fn formatting_range_formatting_and_format_on_save_work_in_java_and_kotlin() {
    let cases = [
        (
            "A.java",
            "class A {\n    void f() {\n        int   a=1;\n        int   b=2;\n        int   c=3;\n    }\n}\n",
            "class A {\n    void f() {\n        int a = 1;\n        int b = 2;\n        int c = 3;\n    }\n}\n",
            "        int a = 1;",
            "        int c = 3;",
        ),
        (
            "A.kt",
            "class A {\n    fun f() {\n        val   a=1\n        val   b=2\n        val   c=3\n    }\n}\n",
            "class A {\n    fun f() {\n        val a = 1\n        val b = 2\n        val c = 3\n    }\n}\n",
            "        val a = 1",
            "        val c = 3",
        ),
    ];

    for (name, source, expected_full, expected_first, expected_third) in cases {
        let (mut client, _workspace, uris) = session_on(&[(name, source)], json!({})).await;
        let options = json!({"tabSize": 4, "insertSpaces": true});

        // Full document formatting returns whole-document edit.
        let full = client
            .request(
                2,
                "textDocument/formatting",
                json!({"textDocument": {"uri": uris[0]}, "options": options}),
            )
            .await;
        let full_edits = full["result"]
            .as_array()
            .unwrap_or_else(|| panic!("{name}: {full}"));
        assert_eq!(full_edits.len(), 1, "{name}: {full}");
        assert_eq!(full_edits[0]["newText"], expected_full, "{name}: {full}");
        assert_eq!(wire_ascii_text(source, &full_edits[0]["range"]), source);

        // Single-range formatting edits only the first statement.
        let r0 = json!({"start": {"line": 2, "character": 8}, "end": {"line": 2, "character": 16}});
        let r2 = json!({"start": {"line": 4, "character": 8}, "end": {"line": 4, "character": 16}});
        let single_0 = client
            .request(
                3,
                "textDocument/rangeFormatting",
                json!({"textDocument": {"uri": uris[0]}, "range": r0, "options": options}),
            )
            .await;
        let single_2 = client
            .request(
                4,
                "textDocument/rangeFormatting",
                json!({"textDocument": {"uri": uris[0]}, "range": r2, "options": options}),
            )
            .await;
        assert_eq!(
            single_0["result"][0]["newText"], expected_first,
            "{name}: {single_0}"
        );
        assert_eq!(
            single_2["result"][0]["newText"], expected_third,
            "{name}: {single_2}"
        );
        assert!(wire_ascii_text(source, &single_0["result"][0]["range"]).contains("a=1"));
        assert!(wire_ascii_text(source, &single_2["result"][0]["range"]).contains("c=3"));

        // Multi-range formatting matches the individual rangeFormatting edits (REQ-9859).
        let multi = client
            .request(
                5,
                "textDocument/rangesFormatting",
                json!({"textDocument": {"uri": uris[0]}, "ranges": [r0, r2], "options": options}),
            )
            .await;
        assert_eq!(
            multi["result"],
            json!([single_0["result"][0], single_2["result"][0]]),
            "{name}: {multi}"
        );
        assert!(
            wire_point(&multi["result"][0]["range"]["end"])
                <= wire_point(&multi["result"][1]["range"]["start"])
        );

        // Distinct selections can expand to partially overlapping statements.
        let overlap = client
            .request(
                8,
                "textDocument/rangesFormatting",
                json!({"textDocument": {"uri": uris[0]}, "ranges": [
                    {"start": r0["start"], "end": {"line": 3, "character": 11}},
                    {"start": {"line": 3, "character": 13}, "end": r2["end"]}
                ], "options": options}),
            )
            .await;
        let combined = expected_full
            .lines()
            .skip(2)
            .take(3)
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(overlap["result"].as_array().unwrap().len(), 1, "{overlap}");
        assert_eq!(
            overlap["result"][0]["newText"], combined,
            "{name}: {overlap}"
        );

        // willSaveWaitUntil returns null while vlie.formatOnSave is false (default).
        let before_enable = client
            .request(
                6,
                "textDocument/willSaveWaitUntil",
                json!({"textDocument": {"uri": uris[0]}, "reason": 1}),
            )
            .await;
        assert_eq!(
            before_enable["result"],
            Value::Null,
            "{name}: {before_enable}"
        );

        // Enabling vlie.formatOnSave makes willSaveWaitUntil return whole-document edits (REQ-9831).
        client
            .notify(
                "workspace/didChangeConfiguration",
                json!({"settings": {"vlie": {"formatOnSave": true}}}),
            )
            .await;
        let on_save = client
            .request(
                7,
                "textDocument/willSaveWaitUntil",
                json!({"textDocument": {"uri": uris[0]}, "reason": 1}),
            )
            .await;
        let save_edits = on_save["result"]
            .as_array()
            .unwrap_or_else(|| panic!("{name}: {on_save}"));
        assert_eq!(save_edits.len(), 1, "{name}: {on_save}");
        assert_eq!(save_edits[0]["newText"], expected_full, "{name}: {on_save}");
    }
}

/// REQ-7423: a running server follows `[lint].generated` on a generated
/// document, for a client it publishes to and for one that pulls: the lint
/// comes and goes with the setting and the compilation error stays.
#[tokio::test]
async fn a_changed_generated_lint_setting_reaches_push_and_pull_clients() {
    let files = [
        (
            "target/generated-sources/annotations/A.java",
            "import p.Helper;\nclass A { void f() { break; } }\n",
        ),
        ("p/Helper.java", "package p;\npublic class Helper {}\n"),
    ];
    let lint = "J50001".to_owned();
    fn codes(diagnostics: &Value) -> Vec<String> {
        diagnostics
            .as_array()
            .unwrap_or_else(|| panic!("{diagnostics}"))
            .iter()
            .filter_map(|d| d["code"].as_str().map(str::to_owned))
            .collect()
    }
    for pulls in [false, true] {
        let capabilities = if pulls {
            json!({
                "textDocument": {"diagnostic": {}},
                "workspace": {"diagnostics": {"refreshSupport": true}}
            })
        } else {
            json!({})
        };
        let (mut client, workspace, uris) = session_on(&files, capabilities).await;
        let config = workspace.path().join(".vlie.toml");
        let config_uri = vlie_lsp::uri::from_path(&config).0;
        let mut errors = Vec::new();
        // The setting unset, on, and off again, with the change that says so.
        for (step, (setting, change)) in [(None, 0), (Some(true), 1), (Some(false), 2)]
            .into_iter()
            .enumerate()
        {
            let on = setting == Some(true);
            if let Some(on) = setting {
                std::fs::write(&config, format!("[lint]\ngenerated = {on}\n")).unwrap();
                client.skipped.clear();
                client
                    .notify(
                        "workspace/didChangeWatchedFiles",
                        json!({"changes": [{"uri": config_uri, "type": change}]}),
                    )
                    .await;
            }
            let shown = if pulls {
                if setting.is_some() {
                    client.server_request("workspace/diagnostic/refresh").await;
                }
                let pulled = client
                    .request(
                        2 + step as i64,
                        "textDocument/diagnostic",
                        json!({"textDocument": {"uri": uris[0]}}),
                    )
                    .await;
                codes(&pulled["result"]["items"])
            } else {
                let deadline = deadline();
                loop {
                    let published = client
                        .notification_by("textDocument/publishDiagnostics", deadline)
                        .await;
                    if published["params"]["uri"] != json!(uris[0]) {
                        continue;
                    }
                    let shown = codes(&published["params"]["diagnostics"]);
                    if !shown.is_empty() && shown.contains(&lint) == on {
                        break shown;
                    }
                }
            };
            assert_eq!(
                shown.contains(&lint),
                on,
                "pulls {pulls}, {setting:?}: {shown:?}"
            );
            let kept: Vec<String> = shown.into_iter().filter(|c| *c != lint).collect();
            assert!(!kept.is_empty(), "pulls {pulls}: the error is reported");
            if step == 0 {
                errors = kept;
            } else {
                assert_eq!(kept, errors, "pulls {pulls}, {setting:?}");
            }
        }
    }
}

/// REQ-8872, REQ-3308, REQ-9831: formatting, range formatting, and
/// format-on-save resolve the same per-file settings as `vlie fmt`. The
/// language tables of `.vlie.toml` win over `.editorconfig`, which wins over
/// the request's `tabSize`; `.kts` follows the Kotlin table.
#[tokio::test]
async fn editor_formatting_applies_language_tables_and_editorconfig() {
    let java = "class A{\nvoid f(){int x=1; /* inline */}}\n";
    let kotlin = "class B{\nfun f(){val x=1 // keep\n}}\n";
    let script = "fun f(){println(1)}\n";
    // Wraps at the 60 columns `.editorconfig` sets, which no `.vlie.toml`
    // key overrides.
    let wide = "class W{void f(){call(alphaaaaaaaa,betaaaaaaaaa,gammaaaaaaaa,deltaaaaaaaaa);}}\n";
    let (mut client, _workspace, uris) = session_on(
        &[
            ("A.java", java),
            ("B.kt", kotlin),
            ("build.kts", script),
            ("W.java", wide),
            (
                ".vlie.toml",
                "[format.java]\nindent_width = 2\n\n[format.kotlin]\nindent_width = 3\n",
            ),
            (
                ".editorconfig",
                "root = true\n[*]\nindent_size = 8\nmax_line_length = 60\n[*.kts]\nindent_size = 5\n",
            ),
        ],
        json!({}),
    )
    .await;
    for (uri, language, text) in [
        (&uris[1], "kotlin", kotlin),
        (&uris[2], "kotlin", script),
        (&uris[3], "java", wide),
    ] {
        client
            .notify(
                "textDocument/didOpen",
                json!({"textDocument": {"uri": uri, "languageId": language, "version": 1, "text": text}}),
            )
            .await;
    }
    // The request asks for eight spaces; the project's widths decide.
    let options = json!({"tabSize": 8, "insertSpaces": true});
    let expectations = [
        (
            0,
            "class A {\n  void f() {\n    int x = 1; /* inline */\n  }\n}\n",
        ),
        (
            1,
            "class B {\n   fun f() {\n      val x = 1 // keep\n   }\n}\n",
        ),
        (2, "fun f() {\n   println(1)\n}\n"),
        (
            3,
            "class W {\n  void f() {\n    call(\n      alphaaaaaaaa,\n      betaaaaaaaaa,\n      gammaaaaaaaa,\n      deltaaaaaaaaa\n    );\n  }\n}\n",
        ),
    ];
    let mut id = 10;
    for (index, expected) in expectations {
        id += 1;
        let response = client
            .request(
                id,
                "textDocument/formatting",
                json!({"textDocument": {"uri": uris[index]}, "options": options}),
            )
            .await;
        assert_eq!(response["result"][0]["newText"], expected, "{response}");
    }

    // Format-on-save carries no editor options and gets the same layout.
    client
        .notify(
            "workspace/didChangeConfiguration",
            json!({"settings": {"vlie": {"formatOnSave": true}}}),
        )
        .await;
    for (index, expected) in expectations {
        id += 1;
        let saved = client
            .request(
                id,
                "textDocument/willSaveWaitUntil",
                json!({"textDocument": {"uri": uris[index]}, "reason": 1}),
            )
            .await;
        assert_eq!(saved["result"][0]["newText"], expected, "{saved}");
    }
}

/// REQ-8872: without `.vlie.toml` or `.editorconfig`, the editor's own
/// `tabSize` and `insertSpaces` decide the layout.
#[tokio::test]
async fn editor_options_apply_when_the_project_sets_no_format_settings() {
    let (mut client, _workspace, uris) =
        session_on(&[("A.java", "class A{int x;}\n")], json!({})).await;
    let response = client
        .request(
            2,
            "textDocument/formatting",
            json!({"textDocument": {"uri": uris[0]}, "options": {"tabSize": 2, "insertSpaces": true}}),
        )
        .await;
    assert_eq!(response["result"][0]["newText"], "class A {\n  int x;\n}\n");
}

/// Opens `text` as the document `uri` names.
async fn open_document(client: &mut TestClient, uri: &str, language: &str, text: &str) {
    client
        .notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "languageId": language, "version": 1, "text": text}}),
        )
        .await;
}

/// REQ-8872: the nearest `.vlie.toml` of each file decides, so a nested
/// project's file, a file of the workspace root, and a file of a folder
/// outside the workspace get what `vlie fmt` gives them (see
/// `fmt_resolves_the_nearest_config_per_file` in `tests/it/smoke.rs`, which
/// formats the same layout with the same expectations).
#[tokio::test]
async fn formatting_resolves_the_nearest_config_per_file() {
    let source = "class A{void f(){int x=1;}}\n";
    let (mut client, _workspace, uris) = session_on(
        &[
            ("A.java", source),
            ("pkg/B.java", source),
            (".vlie.toml", "[format]\nindent_width = 3\n"),
            ("pkg/.vlie.toml", "[format]\nindent_width = 2\n"),
        ],
        json!({}),
    )
    .await;
    open_document(&mut client, &uris[1], "java", source).await;
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(
        outside.path().join(".vlie.toml"),
        "[format]\nindent_width = 5\n",
    )
    .unwrap();
    let outside_path = outside.path().join("C.java");
    std::fs::write(&outside_path, source).unwrap();
    let outside_uri = vlie_lsp::uri::from_path(&outside_path).0;
    open_document(&mut client, &outside_uri, "java", source).await;

    let options = json!({"tabSize": 8, "insertSpaces": true});
    for (id, uri, indent) in [(2, &uris[0], 3), (3, &uris[1], 2), (4, &outside_uri, 5)] {
        let response = client
            .request(
                id,
                "textDocument/formatting",
                json!({"textDocument": {"uri": uri}, "options": options}),
            )
            .await;
        let pad = " ".repeat(indent);
        let expected = format!("class A {{\n{pad}void f() {{\n{pad}{pad}int x = 1;\n{pad}}}\n}}\n");
        assert_eq!(
            response["result"][0]["newText"], expected,
            "{uri}: {response}"
        );
    }
}

fn daemon_notice_count(client: &TestClient) -> usize {
    client
        .skipped
        .iter()
        .filter(|message| {
            message["method"] == "window/logMessage"
                && message["params"]["message"]
                    .as_str()
                    .is_some_and(|text| text.contains("[daemon] in workspace configuration"))
        })
        .count()
}

async fn await_daemon_notices(client: &mut TestClient, expected: usize) {
    // A worker's notification and response can arrive in either order.
    let until = deadline();
    while daemon_notice_count(client) < expected {
        let message = client
            .receive_by(until, "daemon configuration warning")
            .await;
        client.skipped.push(message);
    }
    assert_eq!(
        daemon_notice_count(client),
        expected,
        "{:?}",
        client.skipped
    );
}

/// REQ-3316: root and nested daemon tables warn once per file, including
/// Java and Kotlin requests, until a table or its whole file is removed.
#[tokio::test]
async fn formatting_warns_once_per_workspace_daemon_table_until_removed() {
    let java = "class A{int x;}\n";
    let kotlin = "class B{val x=1}\n";
    let daemon = "[daemon]\nenabled = false\n[format]\nindent_width = 2\n";
    let (mut client, workspace, uris) = session_on(
        &[
            ("A.java", java),
            ("java/A.java", java),
            ("kotlin/B.kt", kotlin),
            (".vlie.toml", daemon),
            ("java/.vlie.toml", daemon),
            ("kotlin/.vlie.toml", daemon),
        ],
        json!({}),
    )
    .await;
    open_document(&mut client, &uris[1], "java", java).await;
    open_document(&mut client, &uris[2], "kotlin", kotlin).await;
    let options = json!({"tabSize": 8, "insertSpaces": true});
    for (id, index) in [(2, 0), (3, 1), (4, 2), (5, 0), (6, 1), (7, 2)] {
        let response = client
            .request(
                id,
                "textDocument/formatting",
                json!({"textDocument": {"uri": uris[index]}, "options": options}),
            )
            .await;
        assert!(response["result"].is_array(), "{response}");
    }
    await_daemon_notices(&mut client, 3).await;
    std::fs::write(
        workspace.path().join("java/.vlie.toml"),
        "[format]\nindent_width = 2\n",
    )
    .unwrap();
    std::fs::remove_file(workspace.path().join("kotlin/.vlie.toml")).unwrap();
    for (id, index) in [(8, 1), (9, 2)] {
        client
            .request(
                id,
                "textDocument/formatting",
                json!({"textDocument": {"uri": uris[index]}, "options": options}),
            )
            .await;
    }
    assert_eq!(daemon_notice_count(&client), 3);
    for name in ["java", "kotlin"] {
        std::fs::write(workspace.path().join(name).join(".vlie.toml"), daemon).unwrap();
    }
    for (id, index) in [(10, 1), (11, 2)] {
        client
            .request(
                id,
                "textDocument/formatting",
                json!({"textDocument": {"uri": uris[index]}, "options": options}),
            )
            .await;
    }
    await_daemon_notices(&mut client, 5).await;
    std::fs::write(
        workspace.path().join("java/.vlie.toml"),
        "[format]\nindent_width = 999",
    )
    .unwrap();
    client
        .request(
            12,
            "textDocument/formatting",
            json!({"textDocument": {"uri": uris[1]}, "options": options}),
        )
        .await;
    assert_eq!(daemon_notice_count(&client), 5);
    std::fs::write(workspace.path().join("java/.vlie.toml"), daemon).unwrap();
    client
        .request(
            13,
            "textDocument/formatting",
            json!({"textDocument": {"uri": uris[1]}, "options": options}),
        )
        .await;
    await_daemon_notices(&mut client, 6).await;
}

/// REQ-8872: a request that arrives before indexing starts already
/// formats with the project's settings.
#[tokio::test]
async fn formatting_uses_project_settings_before_indexing_ends() {
    let workspace = tempfile::tempdir().unwrap();
    let path = workspace.path().join("A.java");
    let source = "class A{int x;}\n";
    std::fs::write(&path, source).unwrap();
    std::fs::write(
        workspace.path().join(".vlie.toml"),
        "[format]\nindent_width = 2\n",
    )
    .unwrap();
    let uri = vlie_lsp::uri::from_path(&path).0;
    let root = vlie_lsp::uri::from_path(workspace.path());
    let (mut client, _server) = start();
    client
        .withheld
        .push("window/workDoneProgress/create".to_owned());
    client
        .request(
            1,
            "initialize",
            json!({"processId": null, "rootUri": root.0, "trace": "messages",
                "capabilities": {"window": {"workDoneProgress": true}}}),
        )
        .await;
    client.notify("initialized", json!({})).await;
    client
        .server_request("window/workDoneProgress/create")
        .await;
    open_document(&mut client, &uri, "java", source).await;
    let response = client
        .request(
            2,
            "textDocument/formatting",
            json!({"textDocument": {"uri": uri}, "options": {"tabSize": 8, "insertSpaces": true}}),
        )
        .await;
    assert_eq!(response["result"][0]["newText"], "class A {\n  int x;\n}\n");
}

/// REQ-8872, REQ-1424, REQ-9859, REQ-9860: range, multi-range and on-type
/// formatting use the project's settings, and formatted text is a fixed
/// point of full-document formatting.
#[tokio::test]
async fn range_ranges_and_on_type_formatting_use_project_settings() {
    for (file, settings, source, lines, formatted) in [
        (
            "A.java",
            "[format.java]\nindent_width = 2\n",
            "class A {\n  void f() {\n    int   a=1;\n    int   b=2;\n\n  }\n}\n",
            ["    int a = 1;", "    int b = 2;"],
            "class A {\n  void f() {\n    int a = 1;\n    int b = 2;\n  }\n}\n",
        ),
        (
            "A.kt",
            "[format.kotlin]\nindent_width = 2\n",
            "class A {\n  fun f() {\n    val   a=1\n    val   b=2\n\n  }\n}\n",
            ["    val a = 1", "    val b = 2"],
            "class A {\n  fun f() {\n    val a = 1\n    val b = 2\n  }\n}\n",
        ),
    ] {
        project_settings_format(file, settings, source, lines, formatted).await;
    }
}

async fn project_settings_format(
    file: &str,
    settings: &str,
    source: &str,
    lines: [&str; 2],
    formatted: &str,
) {
    let (mut client, _workspace, uris) = session_on(
        &[
            (file, source),
            (".vlie.toml", settings),
            (".editorconfig", "root = true\n[*]\nindent_size = 8\n"),
        ],
        json!({}),
    )
    .await;
    let options = json!({"tabSize": 8, "insertSpaces": true});
    let end = |line: usize| source.lines().nth(line).unwrap().len();
    let first = json!({"start": {"line": 2, "character": 4}, "end": {"line": 2, "character": 10}});
    let second = json!({"start": {"line": 3, "character": 4}, "end": {"line": 3, "character": 10}});
    let single = client
        .request(
            2,
            "textDocument/rangeFormatting",
            json!({"textDocument": {"uri": uris[0]}, "range": first, "options": options}),
        )
        .await;
    assert_eq!(single["result"][0]["newText"], lines[0], "{single}");
    let multi = client
        .request(
            3,
            "textDocument/rangesFormatting",
            json!({"textDocument": {"uri": uris[0]}, "ranges": [first, second], "options": options}),
        )
        .await;
    assert_eq!(
        multi["result"],
        json!([
            {"newText": lines[0], "range": {"start": {"line": 2, "character": 0}, "end": {"line": 2, "character": end(2)}}},
            {"newText": lines[1], "range": {"start": {"line": 3, "character": 0}, "end": {"line": 3, "character": end(3)}}},
        ]),
        "{multi}"
    );
    // A newline typed in the body of `f` indents to two levels of two.
    let typed = client
        .request(
            4,
            "textDocument/onTypeFormatting",
            json!({"textDocument": {"uri": uris[0]}, "position": {"line": 4, "character": 0},
                   "ch": "\n", "options": options}),
        )
        .await;
    assert_eq!(typed["result"][0]["newText"], "    ", "{typed}");

    // The formatted document is a fixed point.
    let (mut client, _workspace, uris) =
        session_on(&[(file, formatted), (".vlie.toml", settings)], json!({})).await;
    let again = client
        .request(
            2,
            "textDocument/formatting",
            json!({"textDocument": {"uri": uris[0]}, "options": options}),
        )
        .await;
    assert_eq!(again["result"], json!([]), "{again}");
}

/// REQ-3314: a malformed `[format]` does not stop formatting; the server
/// ignores the file's settings and formats as if the project set none, with
/// the request's own options.
#[tokio::test]
async fn an_invalid_format_table_falls_back_to_the_defaults() {
    let (mut client, _workspace, uris) = session_on(
        &[
            ("A.java", "class A{int x;}\n"),
            (".vlie.toml", "[format]\nindent_width = 99\n"),
        ],
        json!({}),
    )
    .await;
    let response = client
        .request(
            2,
            "textDocument/formatting",
            json!({"textDocument": {"uri": uris[0]}, "options": {"tabSize": 3, "insertSpaces": true}}),
        )
        .await;
    assert_eq!(
        response["result"][0]["newText"],
        "class A {\n   int x;\n}\n"
    );
}

/// The next diagnostics the server publishes on the file whose path ends in
/// `file` that satisfy `wanted`.
async fn published_on(
    client: &mut TestClient,
    file: &str,
    wanted: impl Fn(&[Value]) -> bool,
) -> Vec<Value> {
    let deadline = deadline();
    loop {
        let pushed = client
            .notification_by("textDocument/publishDiagnostics", deadline)
            .await;
        let uri = pushed["params"]["uri"].as_str().unwrap_or_default();
        if !uri.ends_with(file) {
            continue;
        }
        let diagnostics = pushed["params"]["diagnostics"].as_array().unwrap();
        if wanted(diagnostics) {
            return diagnostics.clone();
        }
    }
}

/// Whether `diagnostics` hold the stale-model notice.
fn stale_notice(diagnostics: &[Value]) -> bool {
    diagnostics.iter().any(|d| d["code"] == "J33063")
}

/// A session with `capabilities` over the folder at `root`, indexed.
async fn stale_session(root: &std::path::Path, capabilities: Value, trusted: bool) -> TestClient {
    let (mut client, _server) = start();
    client
        .request(
            1,
            "initialize",
            json!({
                "processId": null,
                "rootUri": vlie_lsp::uri::from_path(root).0,
                "capabilities": capabilities,
                "initializationOptions": {"trusted": trusted},
                "trace": "messages"
            }),
        )
        .await;
    client.notify("initialized", json!({})).await;
    client.indexed().await;
    client
}

/// The codes a pull of the file at `path` answers with.
async fn pulled_codes(client: &mut TestClient, id: i64, path: &std::path::Path) -> Vec<Value> {
    let pulled = client
        .request(
            id,
            "textDocument/diagnostic",
            json!({"textDocument": {"uri": vlie_lsp::uri::from_path(path).0}}),
        )
        .await;
    pulled["result"]["items"]
        .as_array()
        .unwrap_or_else(|| panic!("{pulled}"))
        .iter()
        .map(|d| d["code"].clone())
        .collect()
}

/// Publish a model recording the hashes of the build files of `root` now, as
/// `vlie sync` does. Its module claims the sources, so the classpath is
/// complete and the stale notice is the only thing on a build file.
fn publish_model(root: &std::path::Path) -> Value {
    let mut model: vlie_sync_dispatch::ProjectConfig = serde_json::from_value(json!({
        "version": 3, "build_system": "gradle", "modules": [{
            "id": ":app", "path": ".",
            "source_roots": [{"path": ".", "kind": "source", "language": "java"}]
        }]
    }))
    .unwrap();
    model.model_features = vlie_sync_dispatch::MODEL_FEATURES;
    model.build_files = Some(vlie_sync_dispatch::collect_build_file_hashes(
        root,
        Some(&model),
    ));
    vlie_sync_dispatch::write_project_config(root, &model).unwrap();
    json!({"changes": [{
        "uri": vlie_lsp::uri::from_path(&root.join(".vlie/project.json")).0, "type": 2
    }]})
}

/// REQ-1132: a build file changed since the last sync carries the stale-model
/// info diagnostic, in a trusted folder whose user hasn't answered the sync
/// prompt and in an untrusted one, until a sync publishes matching hashes.
#[tokio::test]
async fn a_stale_model_is_reported_on_the_changed_build_file_until_a_sync() {
    for trusted in [true, false] {
        let (mut client, workspace) = build_file_session(trusted).await;
        let root = workspace.path();
        let build = root.join("build.gradle");
        std::fs::write(&build, "plugins { id 'java' }\n").unwrap();
        let synced = publish_model(root);
        client
            .notify("workspace/didChangeWatchedFiles", synced)
            .await;

        std::fs::write(&build, "plugins { id 'application' }\n").unwrap();
        client
            .notify(
                "workspace/didChangeWatchedFiles",
                json!({"changes": [{"uri": vlie_lsp::uri::from_path(&build).0, "type": 2}]}),
            )
            .await;
        let stale = published_on(&mut client, "/build.gradle", stale_notice).await;
        assert_eq!(stale.len(), 1, "trusted {trusted}: {stale:?}");
        assert_eq!(stale[0]["code"], "J33063");
        assert_eq!(stale[0]["severity"], 3, "information");
        assert_eq!(
            stale[0]["message"],
            "Project model is stale. Run `vlie sync`."
        );
        assert!(!root.join("ran.marker").exists());

        let synced = publish_model(root);
        client
            .notify("workspace/didChangeWatchedFiles", synced)
            .await;
        published_on(&mut client, "/build.gradle", |found| found.is_empty()).await;
    }
}

/// REQ-0678, REQ-1132: a model whose build files match can still be stale
/// because its recorded feature level is too low.
#[tokio::test]
async fn an_old_feature_level_is_reported_in_an_untrusted_folder() {
    let (mut client, workspace) = build_file_session(false).await;
    let root = workspace.path();
    install_recording_wrapper(root);
    std::fs::write(root.join("build.gradle"), "plugins { id 'java' }\n").unwrap();
    let path = root.join(".vlie/project.json");
    let change = publish_model(root);
    let mut model: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    model["model_features"] = json!(vlie_sync_dispatch::MODEL_FEATURES - 1);
    std::fs::write(&path, serde_json::to_vec(&model).unwrap()).unwrap();
    client
        .notify("workspace/didChangeWatchedFiles", change)
        .await;
    let stale = published_on(&mut client, "/.vlie/project.json", stale_notice).await;
    assert_eq!(
        stale[0]["message"],
        "Project model is stale. Run `vlie sync`."
    );
    assert!(!root.join("ran.marker").exists());
    let synced = publish_model(root);
    client
        .notify("workspace/didChangeWatchedFiles", synced)
        .await;
    published_on(&mut client, "/.vlie/project.json", |found| found.is_empty()).await;
}

/// REQ-1132: a folder whose model is already stale when the session starts
/// reports it, and a pull of the build file answers with it.
#[tokio::test]
async fn a_pull_of_a_build_file_answers_with_the_stale_model() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    std::fs::write(root.join("A.java"), "class A {}\n").unwrap();
    let build = root.join("build.gradle");
    std::fs::write(&build, "plugins { id 'java' }\n").unwrap();
    publish_model(root);
    std::fs::write(&build, "plugins { id 'application' }\n").unwrap();
    let (mut client, _server) = start();
    client
        .request(
            1,
            "initialize",
            json!({
                "processId": null,
                "rootUri": vlie_lsp::uri::from_path(root).0,
                "capabilities": {"textDocument": {"diagnostic": {}}},
                "trace": "messages"
            }),
        )
        .await;
    client.notify("initialized", json!({})).await;
    client.indexed().await;
    let document = json!({"textDocument": {"uri": vlie_lsp::uri::from_path(&build).0}});
    let deadline = deadline();
    for id in 2.. {
        // The check runs off the main loop, so it may land after indexing.
        let pulled = client
            .request(id, "textDocument/diagnostic", document.clone())
            .await;
        if pulled["result"]["items"][0]["code"] == "J33063" {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "{pulled}");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let all = client
        .request(
            10_000,
            "workspace/diagnostic",
            json!({"previousResultIds": []}),
        )
        .await;
    let listed: Vec<&Value> = all["result"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| {
            item["uri"]
                .as_str()
                .is_some_and(|uri| uri.ends_with("/build.gradle"))
        })
        .collect();
    assert_eq!(listed.len(), 1, "{all}");
    assert_eq!(listed[0]["items"][0]["code"], "J33063");

    let synced = publish_model(root);
    client
        .notify("workspace/didChangeWatchedFiles", synced)
        .await;
    let previous = json!({"previousResultIds": [
        {"uri": listed[0]["uri"], "value": listed[0]["resultId"]}
    ]});
    for id in 10_001.. {
        let all = client
            .request(id, "workspace/diagnostic", previous.clone())
            .await;
        let cleared = all["result"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| {
                item["uri"] == listed[0]["uri"]
                    && item["items"].as_array().is_some_and(Vec::is_empty)
            });
        if cleared {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "{all}");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(pulled_codes(&mut client, 20_000, &build).await.is_empty());
}

/// REQ-1132: declining the sync prompt leaves the notice on every changed
/// build file, and an accepted sync, run by the wrapper, clears them.
#[cfg(unix)]
#[tokio::test]
async fn a_declined_prompt_keeps_the_notice_until_an_accepted_sync() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let build = root.join("build.gradle");
    let settings = root.join("settings.gradle");
    std::fs::write(root.join("A.java"), "class A {}\n").unwrap();
    std::fs::write(&build, "plugins { id 'java' }\n").unwrap();
    std::fs::write(&settings, "rootProject.name = 'a'\n").unwrap();
    let model = json!({"version": 2, "build_system": "gradle", "modules": [{
        "id": ":app", "path": ".",
        "source_roots": [{"path": ".", "kind": "source", "language": "java"}]
    }]});
    vlie_test_support::write_executable(
        root.join("gradlew"),
        format!(
            "#!/bin/sh\n\
             case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
             mkdir -p .vlie\n\
             printf '%s' '{model}' > .vlie/sync-output.json\n"
        ),
    )
    .unwrap();
    publish_model(root);
    let capabilities =
        json!({"workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}});
    let mut client = stale_session(root, capabilities, true).await;
    client.withheld.push("window/showMessageRequest".to_owned());

    std::fs::write(&build, "plugins { id 'application' }\n").unwrap();
    std::fs::write(&settings, "rootProject.name = 'b'\n").unwrap();
    let changed = |path: &std::path::Path| json!({"changes": [{"uri": vlie_lsp::uri::from_path(path).0, "type": 2}]});
    client
        .notify("workspace/didChangeWatchedFiles", changed(&build))
        .await;
    let asked = client.server_request("window/showMessageRequest").await;
    client.answer(&asked, &Value::Null);
    client
        .notify("workspace/didChangeWatchedFiles", changed(&settings))
        .await;
    let asked = client.server_request("window/showMessageRequest").await;
    published_on(&mut client, "/settings.gradle", stale_notice).await;
    assert_eq!(pulled_codes(&mut client, 2, &build).await, ["J33063"]);
    assert_eq!(pulled_codes(&mut client, 3, &settings).await, ["J33063"]);

    client.answer(&asked, &json!({"title": "Sync"}));
    published_on(&mut client, "/settings.gradle", |found| found.is_empty()).await;
    assert!(pulled_codes(&mut client, 4, &build).await.is_empty());
    assert!(pulled_codes(&mut client, 5, &settings).await.is_empty());
}

/// REQ-1132, REQ-8799: a Kotlin build script keeps the notice beside its
/// source diagnostics while open and gets it back once closed, until the
/// model matches again.
#[tokio::test]
async fn a_kotlin_build_script_keeps_the_notice_across_open_and_close() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let build = root.join("build.gradle.kts");
    let text = "val broken = (\n";
    std::fs::write(root.join("A.java"), "class A {}\n").unwrap();
    std::fs::write(&build, "plugins { java }\n").unwrap();
    publish_model(root);
    std::fs::write(&build, text).unwrap();
    let capabilities =
        json!({"workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}});
    let mut client = stale_session(root, capabilities, false).await;
    published_on(&mut client, "/build.gradle.kts", stale_notice).await;

    let uri = vlie_lsp::uri::from_path(&build).0;
    client
        .notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "languageId": "kotlin", "version": 1, "text": text}}),
        )
        .await;
    published_on(&mut client, "/build.gradle.kts", |found| {
        stale_notice(found) && found.len() > 1
    })
    .await;
    client
        .notify(
            "textDocument/didClose",
            json!({"textDocument": {"uri": uri}}),
        )
        .await;
    published_on(&mut client, "/build.gradle.kts", |found| found.is_empty()).await;
    published_on(&mut client, "/build.gradle.kts", stale_notice).await;

    let synced = publish_model(root);
    client
        .notify("workspace/didChangeWatchedFiles", synced)
        .await;
    published_on(&mut client, "/build.gradle.kts", |found| {
        !stale_notice(found)
    })
    .await;
}

/// REQ-1132: for a client with no file watchers, the server's own watcher
/// sees a change to a version catalog of any name and to an included build
/// outside the folder.
#[tokio::test]
async fn the_server_watches_every_build_input_for_a_client_that_cant() {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("app");
    let shared = base.path().join("shared");
    std::fs::create_dir_all(root.join("gradle")).unwrap();
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::write(root.join("A.java"), "class A {}\n").unwrap();
    std::fs::write(
        root.join("settings.gradle"),
        "includeBuild('../shared')\n\
         dependencyResolutionManagement { versionCatalogs { \
         create('c') { from(files('gradle/custom-deps.toml')) } } }\n",
    )
    .unwrap();
    let catalog = root.join("gradle/custom-deps.toml");
    std::fs::write(&catalog, "[libraries]\n").unwrap();
    std::fs::write(shared.join("build.gradle"), "plugins { id 'java' }\n").unwrap();
    publish_model(&root);
    let mut client = stale_session(&root, json!({}), false).await;
    // The watchers cover the inputs once the first check has read them, which
    // a change to a conventional input shows.
    let properties = root.join("gradle.properties");
    std::fs::write(&properties, "a=1\n").unwrap();
    published_on(&mut client, "/gradle.properties", stale_notice).await;
    publish_model(&root);
    published_on(&mut client, "/gradle.properties", |found| found.is_empty()).await;

    std::fs::write(&catalog, "[libraries]\n# changed\n").unwrap();
    published_on(&mut client, "/custom-deps.toml", stale_notice).await;
    publish_model(&root);
    published_on(&mut client, "/custom-deps.toml", |found| found.is_empty()).await;

    std::fs::write(shared.join("build.gradle"), "plugins { id 'base' }\n").unwrap();
    published_on(&mut client, "/shared/build.gradle", stale_notice).await;
}

/// REQ-1132: a client that watches files is asked for the build inputs its
/// standing patterns miss.
#[tokio::test]
async fn a_client_is_asked_to_watch_custom_and_external_inputs() {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("app");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("pom.xml"),
        "<project><parent><relativePath>../company.xml</relativePath></parent></project>",
    )
    .unwrap();
    std::fs::write(base.path().join("company.xml"), "<project/>").unwrap();
    publish_model(&root);
    let capabilities =
        json!({"workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}});
    let mut client = stale_session(&root, capabilities, false).await;
    loop {
        let registration = client.server_request("client/registerCapability").await;
        if registration.to_string().contains("company.xml") {
            break;
        }
    }
}

/// REQ-8017: a comment edit between two members sent through `didChange`
/// reuses the cached token snapshot even though the parse falls back to a full
/// parse: `files_lexed` does not increase and `tokens_lexed` grows by 1 on an
/// interior comment edit or at most the re-lexed window on a new comment,
/// whereas a whole-document change falls back to a full-file lex.
#[tokio::test]
async fn did_change_comment_edit_between_members_reuses_cached_tokens() {
    use std::fmt::Write as _;

    // Parser counters are process-wide.
    if !in_restart_child("did_change_comment_edit_between_members_reuses_cached_tokens") {
        return;
    }

    // At most one checkpoint interval (128) before the edit plus MAX_RESYNC_TOKENS (256) after.
    const RELEX_WINDOW_BUDGET: u64 =
        (vlie_parse_queries::token_cache::CHECKPOINT_INTERVAL + 256) as u64;

    let java_source = {
        let mut text = String::from("class Big {\n");
        for i in 0..220 {
            let _ = writeln!(text, "    int field{i} = {i};");
        }
        text.push_str("    // member gap\n");
        text.push_str("    int targetField = 42;\n}\n");
        text
    };
    let kotlin_source = {
        let mut text = String::from("class Big {\n");
        for i in 0..220 {
            let _ = writeln!(text, "    val field{i}: Int = {i}");
        }
        text.push_str("    // member gap\n");
        text.push_str("    val targetField: Int = 42\n}\n");
        text
    };

    for (language, file_name, initial_text, comment_line) in [
        ("java", "Big.java", java_source, 221u32),
        ("kotlin", "Big.kt", kotlin_source, 221u32),
    ] {
        let workspace = tempfile::tempdir().unwrap();
        let sources = workspace.path().join("src");
        std::fs::create_dir(&sources).unwrap();
        let file = sources.join(file_name);
        std::fs::write(&file, &initial_text).unwrap();
        let model = json!({"version": 2,
            "model_features": vlie_sync_dispatch::MODEL_FEATURES,
            "build_files": {},
            "modules": [{
            "id": ":app", "path": ".", "dependencies": [],
            "source_roots": [{"path": "src", "kind": "source", "language": language}]
        }]});
        std::fs::create_dir(workspace.path().join(".vlie")).unwrap();
        std::fs::write(
            workspace.path().join(".vlie/project.json"),
            model.to_string(),
        )
        .unwrap();

        let root = vlie_lsp::uri::from_path(workspace.path()).0;
        let uri = vlie_lsp::uri::from_path(&file).0;
        let (mut client, server) = start();
        let mut id = 0i64;
        let mut req = async |client: &mut TestClient, method: &str, params: Value| {
            id += 1;
            let response = client.request(id, method, params).await;
            assert!(response.get("error").is_none(), "{response}");
            response["result"].clone()
        };

        req(
            &mut client,
            "initialize",
            json!({
                "processId": null,
                "rootUri": root,
                "trace": "messages",
                "capabilities": {"textDocument": {"diagnostic": {}}}
            }),
        )
        .await;
        client.notify("initialized", json!({})).await;
        usages_collected(&mut client).await;

        client
            .notify(
                "textDocument/didOpen",
                json!({"textDocument": {
                    "uri": uri,
                    "languageId": language,
                    "version": 1,
                    "text": initial_text,
                }}),
            )
            .await;
        let _ = req(
            &mut client,
            "vlie/syntaxTree",
            json!({"textDocument": {"uri": uri}}),
        )
        .await;

        let metrics_before = req(&mut client, "vlie/metrics", Value::Null).await;
        let files_before = metrics_before["workCounts"]["files_lexed"]
            .as_u64()
            .unwrap();
        let tokens_before = metrics_before["workCounts"]["tokens_lexed"]
            .as_u64()
            .unwrap();
        let full_parses_before = metrics_before["workCounts"]["full_parses"]
            .as_u64()
            .unwrap();

        // 1. Interior edit inside `// member gap` (`gap` -> `gap updated`)
        //    hits the single-token fast path (exact 1-token delta).
        client
            .notify(
                "textDocument/didChange",
                json!({
                    "textDocument": {"uri": uri, "version": 2},
                    "contentChanges": [{
                        "range": {
                            "start": {"line": comment_line, "character": 14},
                            "end": {"line": comment_line, "character": 17}
                        },
                        "text": "gap updated"
                    }]
                }),
            )
            .await;
        let tree = req(
            &mut client,
            "vlie/syntaxTree",
            json!({"textDocument": {"uri": uri}}),
        )
        .await;
        assert!(
            tree.as_str().unwrap().contains("// member gap updated"),
            "{language}: syntax tree must reflect updated comment"
        );

        let metrics_after = req(&mut client, "vlie/metrics", Value::Null).await;
        let files_after = metrics_after["workCounts"]["files_lexed"].as_u64().unwrap();
        let tokens_after = metrics_after["workCounts"]["tokens_lexed"]
            .as_u64()
            .unwrap();
        let full_parses_after = metrics_after["workCounts"]["full_parses"].as_u64().unwrap();

        assert_eq!(
            files_after, files_before,
            "{language}: interior comment edit between members must not run a full-file lex"
        );
        assert_eq!(
            tokens_after - tokens_before,
            1,
            "{language}: interior comment edit must hit single-token fast path (1 token)"
        );
        assert!(
            full_parses_after > full_parses_before,
            "{language}: edit outside a body must still exercise the full-parse fallback"
        );

        // 2. Insert a brand-new comment between two members (exercises checkpoint splice).
        client
            .notify(
                "textDocument/didChange",
                json!({
                    "textDocument": {"uri": uri, "version": 3},
                    "contentChanges": [{
                        "range": {
                            "start": {"line": comment_line + 1, "character": 4},
                            "end": {"line": comment_line + 1, "character": 4}
                        },
                        "text": "// second gap\n    "
                    }]
                }),
            )
            .await;
        let tree2 = req(
            &mut client,
            "vlie/syntaxTree",
            json!({"textDocument": {"uri": uri}}),
        )
        .await;
        assert!(
            tree2.as_str().unwrap().contains("// second gap"),
            "{language}: syntax tree must reflect inserted comment"
        );

        let metrics_after_insert = req(&mut client, "vlie/metrics", Value::Null).await;
        let files_after_insert = metrics_after_insert["workCounts"]["files_lexed"]
            .as_u64()
            .unwrap();
        let tokens_after_insert = metrics_after_insert["workCounts"]["tokens_lexed"]
            .as_u64()
            .unwrap();
        let full_parses_after_insert = metrics_after_insert["workCounts"]["full_parses"]
            .as_u64()
            .unwrap();

        assert_eq!(
            files_after_insert, files_after,
            "{language}: inserting a comment between members must not run a full-file lex"
        );
        assert!(
            tokens_after_insert - tokens_after <= RELEX_WINDOW_BUDGET,
            "{language}: inserting a comment lexed {} tokens (budget {RELEX_WINDOW_BUDGET})",
            tokens_after_insert - tokens_after
        );
        assert!(
            full_parses_after_insert > full_parses_after,
            "{language}: inserted comment outside a body must still exercise full-parse fallback"
        );

        // 3. Whole-document replacement clears ReparseBase and counts a full-file lex.
        let replaced = initial_text.replace("field0", "fieldZ");
        client
            .notify(
                "textDocument/didChange",
                json!({
                    "textDocument": {"uri": uri, "version": 4},
                    "contentChanges": [{"text": replaced}]
                }),
            )
            .await;
        let _ = req(
            &mut client,
            "vlie/syntaxTree",
            json!({"textDocument": {"uri": uri}}),
        )
        .await;

        let metrics_after_whole = req(&mut client, "vlie/metrics", Value::Null).await;
        let files_after_whole = metrics_after_whole["workCounts"]["files_lexed"]
            .as_u64()
            .unwrap();
        let tokens_after_whole = metrics_after_whole["workCounts"]["tokens_lexed"]
            .as_u64()
            .unwrap();
        assert_eq!(
            files_after_whole,
            files_after_insert + 1,
            "{language}: whole-document replacement must count 1 full-file lex"
        );
        assert!(
            tokens_after_whole - tokens_after_insert >= 1_500,
            "{language}: whole-document replacement must lex the full file"
        );

        req(&mut client, "shutdown", Value::Null).await;
        client.notify("exit", Value::Null).await;
        assert_eq!(server.await.unwrap(), 0);
    }
}

/// The client can leave removal pending after accepting external build
/// coverage. A change made without an LSP report is found by the coverage
/// recovery even when the replacement registration cannot be sent.
#[tokio::test]
async fn watch_coverage_unanswered_removal_recovers_external_build() {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("app");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("A.java"), "class A {}\n").unwrap();
    std::fs::write(
        root.join("pom.xml"),
        "<project><parent><relativePath>../company.xml</relativePath></parent></project>",
    )
    .unwrap();
    let external = base.path().join("company.xml");
    std::fs::write(&external, "<project/>\n").unwrap();
    let config = base.path().join(".vlie.toml");
    std::fs::write(&config, "[lint]\n").unwrap();
    publish_model(&root);
    let capabilities =
        json!({"workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}});
    let mut client = stale_session(&root, capabilities, false).await;
    loop {
        let registration = client.server_request("client/registerCapability").await;
        if registration.to_string().contains("company.xml") {
            break;
        }
    }
    client
        .skipped
        .retain(|message| message["method"] != "client/unregisterCapability");
    client
        .withheld
        .push("client/unregisterCapability".to_owned());

    // No watched-file notification names the changed external build file.
    std::fs::write(&external, "<project><!-- changed --></project>\n").unwrap();
    std::fs::write(base.path().join("baseline.jsonl"), "").unwrap();
    std::fs::write(&config, "[lint]\nbaseline = \"baseline.jsonl\"\n").unwrap();
    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{
                "uri": vlie_lsp::uri::from_path(&config).0, "type": 2
            }]}),
        )
        .await;
    let removal = client.server_request("client/unregisterCapability").await;
    // While the client's response is held, the writer remains responsive.
    let metrics = client.request(52, "vlie/metrics", Value::Null).await;
    assert!(metrics.get("error").is_none(), "{metrics}");
    let deadline = deadline();
    loop {
        let logged = client.notification_by("window/logMessage", deadline).await;
        if logged["params"]["message"].as_str().is_some_and(|message| {
            message.contains("could not unregister file watchers")
                && message.contains("client did not answer")
        }) {
            break;
        }
    }
    published_on(&mut client, "/company.xml", stale_notice).await;
    // This late reply cannot confirm a replacement or retire native watches.
    client.answer(&removal, &Value::Null);
    publish_model(&root);
    published_on(&mut client, "/company.xml", |found| found.is_empty()).await;
    std::fs::write(&external, "<project><!-- changed again --></project>\n").unwrap();
    published_on(&mut client, "/company.xml", stale_notice).await;
}

#[tokio::test]
async fn formatting_whitespace_options_follow_project_precedence() {
    let absent = json!({"tabSize": 4, "insertSpaces": true});
    let enabled = json!({"tabSize": 4, "insertSpaces": true,
        "trimTrailingWhitespace": true, "insertFinalNewline": true, "trimFinalNewlines": true});
    let disabled = json!({"tabSize": 4, "insertSpaces": true,
        "trimTrailingWhitespace": false, "insertFinalNewline": false, "trimFinalNewlines": false});
    let project_disabled = "[format]\ntrim_trailing_whitespace = false\ninsert_final_newline = false\ntrim_final_newlines = false";
    let project_enabled = "[format]\ntrim_trailing_whitespace = true\ninsert_final_newline = true\ntrim_final_newlines = true";
    for (name, language) in [("A.java", "java"), ("A.kt", "kotlin")] {
        for (config, options, source, expected) in [
            ("", &absent, "class  A {}  ", "class A {}\n"),
            ("", &enabled, "class  A {}  ", "class A {}\n"),
            ("", &disabled, "class  A {}  ", "class A {}  "),
            ("", &enabled, "class  A {}  \n\n", "class A {}\n"),
            ("", &disabled, "class  A {}  \n\n", "class A {}  \n\n"),
            (project_disabled, &enabled, "class  A {}  ", "class A {}  "),
            (
                project_enabled,
                &disabled,
                "class  A {}  \n\n",
                "class A {}\n",
            ),
        ] {
            let (mut client, _workspace, uris) =
                session_on(&[(name, source), (".vlie.toml", config)], json!({})).await;
            let response = client
                .request(
                    2,
                    "textDocument/formatting",
                    json!({
                        "textDocument": {"uri": uris[0]}, "options": options
                    }),
                )
                .await;
            assert_eq!(
                response["result"][0]["newText"], expected,
                "{language}: {response}"
            );
            let line = source.bytes().filter(|byte| *byte == b'\n').count();
            let character = source.rsplit('\n').next().unwrap().len();
            let range = json!({"start": {"line": 0, "character": 0},
                "end": {"line": line, "character": character}});
            let response = client
                .request(
                    3,
                    "textDocument/rangeFormatting",
                    json!({
                        "textDocument": {"uri": uris[0]}, "range": range, "options": options
                    }),
                )
                .await;
            assert_eq!(
                response["result"][0]["newText"], "class A {}\n",
                "{language}: {response}"
            );
        }
    }
}
/// Coordinates in the order specified by LSP, for an ASCII test document.
fn wire_point(position: &Value) -> (u64, u64) {
    (
        position["line"].as_u64().unwrap(),
        position["character"].as_u64().unwrap(),
    )
}

fn assert_range_contains(outer: &Value, inner: &Value, case: &str) {
    assert!(
        wire_point(&outer["start"]) <= wire_point(&inner["start"]),
        "{case}: {outer}, {inner}"
    );
    assert!(
        wire_point(&inner["end"]) <= wire_point(&outer["end"]),
        "{case}: {outer}, {inner}"
    );
    assert!(
        wire_point(&inner["start"]) <= wire_point(&inner["end"]),
        "{case}: {outer}, {inner}"
    );
}

fn wire_ascii_text<'a>(source: &'a str, range: &Value) -> &'a str {
    let offset = |point: &Value| {
        let (line, character) = wire_point(point);
        let before: usize = source
            .split_inclusive('\n')
            .take(line as usize)
            .map(str::len)
            .sum();
        before + character as usize
    };
    &source[offset(&range["start"])..offset(&range["end"])]
}

/// Every go-to request selects its own link capability and preserves both the
/// origin name and the target's full/selection ranges (LSP 3.18).
#[tokio::test]
async fn navigation_link_capabilities_are_independent() {
    let cases = [
        [
            ("Use.java", "class Use { Base field; }\n"),
            ("Base.java", "abstract class Base {}\n"),
            ("Child.java", "class Child extends Base {}\n"),
        ],
        [
            ("Use.kt", "class Use(val field: Base)\n"),
            ("Base.kt", "abstract class Base\n"),
            ("Child.kt", "class Child : Base()\n"),
        ],
    ];
    for files in cases {
        for links in [false, true] {
            let capabilities = json!({"textDocument": {
                "definition": {"linkSupport": links},
                "declaration": {"linkSupport": !links},
                "typeDefinition": {"linkSupport": links},
                "implementation": {"linkSupport": !links}
            }});
            let (mut client, _workspace, uris) = session_on(&files, capabilities).await;
            let requests = [
                ("definition", 0, "Base", 1, "Base", links),
                ("declaration", 0, "Base", 1, "Base", !links),
                ("typeDefinition", 0, "field", 1, "Base", links),
                ("implementation", 1, "Base", 2, "Child", !links),
            ];
            for (id, (method, origin, needle, target, target_name, link)) in (2..).zip(requests) {
                let case = format!("{}, {method}, linkSupport {link}", files[origin].0);
                let request = json!({"textDocument": {"uri": uris[origin]},
                    "position": position(files[origin].1, needle)});
                let (response, partial) = client
                    .streamed(id, &format!("textDocument/{method}"), request)
                    .await;
                assert!(
                    partial.is_empty(),
                    "the full result is returned: {response}"
                );
                let item = &response["result"][0];
                if link {
                    assert_eq!(item["targetUri"], uris[target], "{method}: {response}");
                    assert_eq!(
                        wire_ascii_text(files[origin].1, &item["originSelectionRange"]),
                        needle,
                        "{case}"
                    );
                    assert_eq!(
                        wire_ascii_text(files[target].1, &item["targetSelectionRange"]),
                        target_name,
                        "{case}"
                    );
                    assert_range_contains(
                        &item["targetRange"],
                        &item["targetSelectionRange"],
                        &case,
                    );
                    assert!(item.get("uri").is_none(), "{case}");
                } else {
                    assert_eq!(item["uri"], uris[target], "{method}: {response}");
                    assert_eq!(
                        wire_ascii_text(files[target].1, &item["range"]),
                        target_name,
                        "{case}"
                    );
                    assert!(item.get("targetUri").is_none(), "{case}");
                }
            }
            finish_session(&mut client, 6).await;
        }
    }
}

/// Every returned selection contains its requested position and every outer
/// range contains its inner range. Linked edits contain exactly the same text.
#[tokio::test]
async fn structural_ranges_obey_selection_and_linked_editing_contracts() {
    for (name, source, label, call) in [
        (
            "A.java",
            "@Deprecated class A {\n  void f() {\n    outer: for (;;) { if (true) break outer; continue outer; }\n  }\n}\n",
            "outer:",
            "break outer",
        ),
        (
            "A.kt",
            "@Deprecated(\"old\") class A {\n  fun f() {\n    outer@ while (true) { if (true) break@outer; continue@outer }\n  }\n}\n",
            "outer@",
            "break@outer",
        ),
    ] {
        for hierarchical in [false, true] {
            let case = format!("{name}, hierarchical {hierarchical}");
            let caps = json!({"textDocument": {"documentSymbol": {
                "hierarchicalDocumentSymbolSupport": hierarchical,
                "tagSupport": {"valueSet": if hierarchical { vec![1] } else { vec![] }}
            }, "foldingRange": {"lineFoldingOnly": hierarchical}}});
            let (mut client, _workspace, uris) = session_on(&[(name, source)], caps).await;
            let doc = json!({"uri": uris[0]});
            let positions = [
                position(source, label),
                position(source, call),
                json!({"line": 1, "character": 0}),
                json!({"line": 5, "character": 0}),
            ];
            let result = client
                .request(
                    2,
                    "textDocument/selectionRange",
                    json!({"textDocument": doc, "positions": positions}),
                )
                .await;
            let selections = result["result"].as_array().unwrap();
            assert_eq!(selections.len(), positions.len(), "{result}");
            for (selection, at) in selections.iter().zip(positions) {
                assert_range_contains(&selection["range"], &json!({"start": at, "end": at}), &case);
                let mut child = selection;
                while let Some(parent) = child.get("parent") {
                    assert_range_contains(&parent["range"], &child["range"], &case);
                    assert_ne!(parent["range"], child["range"], "{case}");
                    child = parent;
                }
            }
            let linked = client
                .request(
                    3,
                    "textDocument/linkedEditingRange",
                    json!({"textDocument": doc, "position": position(source, label)}),
                )
                .await;
            let mut ranges: Vec<_> = linked["result"]["ranges"]
                .as_array()
                .unwrap()
                .iter()
                .collect();
            assert_eq!(ranges.len(), 3, "{linked}");
            ranges.sort_by_key(|range| wire_point(&range["start"]));
            assert!(
                ranges
                    .iter()
                    .all(|range| wire_ascii_text(source, range) == "outer"),
                "{case}: {linked}"
            );
            assert!(
                ranges
                    .windows(2)
                    .all(|pair| wire_point(&pair[0]["end"]) <= wire_point(&pair[1]["start"])),
                "{case}: {linked}"
            );
            assert!(linked["result"].get("wordPattern").is_none(), "{case}");
            let unlinked = client
                .request(
                    4,
                    "textDocument/linkedEditingRange",
                    json!({"textDocument": doc, "position": position(source, "class")}),
                )
                .await;
            assert!(unlinked["result"].is_null(), "{unlinked}");
            let symbols = client
                .request(
                    5,
                    "textDocument/documentSymbol",
                    json!({"textDocument": doc}),
                )
                .await;
            let class = &symbols["result"][0];
            assert_eq!(class["name"], "A", "{case}");
            assert_eq!(class["kind"], 5, "{case}");
            if hierarchical {
                assert_eq!(class["tags"], json!([1]), "{case}");
                assert!(class.get("deprecated").is_none(), "{case}");
                assert!(class.get("detail").is_none(), "{case}");
                assert_range_contains(&class["range"], &class["selectionRange"], &case);
                assert_eq!(
                    wire_ascii_text(source, &class["selectionRange"]),
                    "A",
                    "{case}"
                );
                let member = &class["children"][0];
                assert_eq!(member["name"], "f", "{case}");
                assert_range_contains(&class["range"], &member["range"], &case);
                assert_range_contains(&member["range"], &member["selectionRange"], &case);
            } else {
                assert_eq!(class["deprecated"], true, "{case}");
                assert!(class.get("tags").is_none(), "{case}");
                assert_eq!(class["location"]["uri"], uris[0], "{case}");
                assert_eq!(symbols["result"][1]["containerName"], "A", "{case}");
                assert!(class.get("children").is_none(), "{case}");
            }
            let folds = client
                .request(6, "textDocument/foldingRange", json!({"textDocument": doc}))
                .await;
            assert!(!folds["result"].as_array().unwrap().is_empty(), "{case}");
            for fold in folds["result"].as_array().unwrap() {
                let first = fold["startLine"].as_u64().unwrap();
                let last = fold["endLine"].as_u64().unwrap();
                assert!(
                    first < last && last < source.lines().count() as u64,
                    "{case}: {fold}"
                );
                assert_eq!(fold.get("startCharacter").is_none(), hierarchical, "{case}");
                if let Some(character) = fold["startCharacter"].as_u64() {
                    assert!(
                        character <= source.lines().nth(first as usize).unwrap().len() as u64,
                        "{case}: {fold}"
                    );
                }
                assert!(fold.get("endCharacter").is_none(), "{case}");
                assert!(fold.get("collapsedText").is_none(), "{case}");
            }
            finish_session(&mut client, 7).await;
        }
    }
}

/// The server's semantic legend describes every emitted type/modifier, even
/// when the client recognizes only some of them. Relative units and overlap
/// must suit the negotiated encoding and multiline capability.
#[tokio::test]
async fn semantic_token_vocabulary_and_coordinates_match_registration() {
    for (name, language) in [("A.java", "java"), ("A.kt", "kotlin")] {
        let source = "/* 😀\r\nend */\r\nclass A {}\r\n";
        let lines: Vec<_> = source.split_inclusive("\r\n").collect();
        for (encoding, multiline) in [("utf-8", false), ("utf-16", false), ("utf-32", true)] {
            let case = format!("{name}, {encoding}, multiline {multiline}");
            let units = |text: &str| match encoding {
                "utf-8" => text.len(),
                "utf-16" => text.encode_utf16().count(),
                _ => text.chars().count(),
            };
            let workspace = tempfile::tempdir().unwrap();
            let path = workspace.path().join(name);
            std::fs::write(&path, source).unwrap();
            let root = vlie_lsp::uri::from_path(workspace.path()).0;
            let uri = vlie_lsp::uri::from_path(&path).0;
            let (mut client, _server) = start();
            let requests = if multiline {
                json!({"range": true})
            } else {
                json!({"full": {"delta": true}})
            };
            let initialized = client
                .request(
                    1,
                    "initialize",
                    json!({"processId": null, "rootUri": root,
                        "capabilities": {"general": {"positionEncodings": [encoding]},
                            "textDocument": {"semanticTokens": {
                                "requests": requests, "formats": ["relative"],
                                "tokenTypes": ["class"], "tokenModifiers": [],
                                "overlappingTokenSupport": false, "multilineTokenSupport": multiline
                            }}
                        }
                    }),
                )
                .await;
            let provider = &initialized["result"]["capabilities"]["semanticTokensProvider"];
            assert_eq!(provider["full"]["delta"], true, "{case}");
            assert_eq!(provider["range"], true, "{case}");
            let types = provider["legend"]["tokenTypes"].as_array().unwrap();
            let modifiers = provider["legend"]["tokenModifiers"].as_array().unwrap();
            assert!(types.iter().any(|kind| kind == "comment"), "{case}");
            assert!(types.iter().any(|kind| kind == "class"), "{case}");
            client.notify("initialized", json!({})).await;
            client.notify("textDocument/didOpen", json!({"textDocument": {"uri": uri, "languageId": language, "version": 1, "text": source}})).await;
            let doc = json!({"uri": uri});
            let (response, partial) = if multiline {
                client.streamed(2, "textDocument/semanticTokens/range", json!({"textDocument": doc,
                    "range": {"start": {"line": 0, "character": 0}, "end": {"line": 3, "character": 0}}
                })).await
            } else {
                client
                    .streamed(
                        2,
                        "textDocument/semanticTokens/full",
                        json!({"textDocument": doc}),
                    )
                    .await
            };
            assert!(partial.is_empty(), "{case}: {partial:?}");
            assert_eq!(
                response["result"]["resultId"].is_string(),
                !multiline,
                "{case}"
            );
            let data = response["result"]["data"].as_array().unwrap();
            assert!(data.len() >= 15 && data.len() % 5 == 0, "{response}");
            let (mut line, mut column, mut previous_end) = (0, 0, 0);
            let mut comments = Vec::new();
            for group in data.as_chunks::<5>().0 {
                let [delta_line, delta_column, length, kind, flags]: [usize; 5] =
                    std::array::from_fn(|i| group[i].as_u64().unwrap() as usize);
                line += delta_line;
                column = if delta_line == 0 {
                    column + delta_column
                } else {
                    delta_column
                };
                assert!(
                    line < lines.len()
                        && kind < types.len()
                        && kind < 65536
                        && flags >> modifiers.len() == 0,
                    "{case}: {group:?}"
                );
                assert!(length > 0, "{case}: {group:?}");
                let absolute = lines[..line].iter().map(|line| units(line)).sum::<usize>() + column;
                assert!(
                    absolute >= previous_end && absolute + length <= units(source),
                    "{response}"
                );
                previous_end = absolute + length;
                if !multiline {
                    assert!(
                        column + length <= units(lines[line].trim_end_matches("\r\n")),
                        "{response}"
                    );
                }
                if types[kind] == "comment" {
                    comments.push((line, column, length));
                }
            }
            let expected = if multiline {
                vec![(0, 0, units("/* 😀\r\nend */"))]
            } else {
                vec![(0, 0, units("/* 😀")), (1, 0, units("end */"))]
            };
            assert_eq!(comments, expected, "{name} {encoding}: {response}");
            finish_session(&mut client, 3).await;
        }
    }
}

/// Type and call items own their declaration URI and contiguous full/selection
/// ranges, while call-site ranges belong to the caller. Monikers retain the
/// same JVM identity between a declaration and a use.
#[tokio::test]
async fn hierarchy_and_moniker_fields_resolve_across_documents() {
    for files in [
        [
            (
                "Base.java",
                "package p;\npublic class Base { public void run() {} }\n",
            ),
            (
                "Child.java",
                "package p;\nclass Child extends Base { void go() { run(); } }\n",
            ),
        ],
        [
            ("Base.kt", "package p\nopen class Base { fun run() {} }\n"),
            (
                "Child.kt",
                "package p\nclass Child : Base() { fun go() { run() } }\n",
            ),
        ],
    ] {
        let case = files[0].0;
        let (mut client, _workspace, uris) = session_on(&files, json!({})).await;
        let at = |file: usize, needle: &str| json!({"textDocument": {"uri": uris[file]}, "position": position(files[file].1, needle)});
        let assert_item = |item: &Value, file: usize, name: &str, kind: u64| {
            assert_eq!(item["uri"], uris[file], "{item}");
            assert_eq!(item["name"], name, "{case}");
            assert_eq!(item["kind"], kind, "{case}, {name}");
            assert_eq!(
                wire_ascii_text(files[file].1, &item["selectionRange"]),
                name,
                "{case}"
            );
            assert_range_contains(&item["range"], &item["selectionRange"], case);
            assert!(item["data"].is_object(), "{case}, {name}");
            assert_eq!(item["data"]["uri"], uris[file], "{case}, {name}");
            assert!(item.get("tags").is_none(), "{case}, {name}");
            assert_eq!(
                item["detail"],
                if kind == 5 {
                    "p"
                } else if file == 0 {
                    "p.Base"
                } else {
                    "p.Child"
                },
                "{case}, {name}"
            );
        };
        let base = client
            .request(2, "textDocument/prepareTypeHierarchy", at(0, "Base"))
            .await;
        let base = &base["result"][0];
        assert_item(base, 0, "Base", 5);
        let (subtypes, partial) = client
            .streamed(3, "typeHierarchy/subtypes", json!({"item": base}))
            .await;
        assert!(partial.is_empty(), "{case}: {subtypes}");
        let child = &subtypes["result"][0];
        assert_item(child, 1, "Child", 5);
        let (supertypes, partial) = client
            .streamed(4, "typeHierarchy/supertypes", json!({"item": child}))
            .await;
        assert!(partial.is_empty(), "{case}: {supertypes}");
        assert_eq!(supertypes["result"][0], *base, "{case}");
        let mut malformed = base.clone();
        malformed["data"] = json!({"v": 0});
        let absent = client
            .request(5, "typeHierarchy/subtypes", json!({"item": malformed}))
            .await;
        assert!(absent["result"].is_null(), "{absent}");
        let run = client
            .request(6, "textDocument/prepareCallHierarchy", at(0, "run()"))
            .await;
        let run = &run["result"][0];
        assert_item(run, 0, "run", 6);
        let (response, partial) = client
            .streamed(7, "callHierarchy/incomingCalls", json!({"item": run}))
            .await;
        assert_eq!(response["result"], json!([]), "{case}: {response}");
        let call = &partial[0][0];
        assert_item(&call["from"], 1, "go", 6);
        assert_eq!(
            wire_ascii_text(files[1].1, &call["fromRanges"][0]),
            "run",
            "{case}"
        );
        assert_range_contains(&call["from"]["range"], &call["fromRanges"][0], case);
        let (response, partial) = client
            .streamed(
                8,
                "callHierarchy/outgoingCalls",
                json!({"item": call["from"]}),
            )
            .await;
        assert_eq!(response["result"], json!([]), "{case}: {response}");
        assert_eq!(partial[0][0]["to"], *run, "{case}");
        assert_eq!(partial[0][0]["fromRanges"], call["fromRanges"], "{case}");
        for (id, (file, kind)) in [(0, "export"), (1, "import")].into_iter().enumerate() {
            let (response, partial) = client
                .streamed(9 + id as i64, "textDocument/moniker", at(file, "Base"))
                .await;
            assert!(partial.is_empty(), "{case}, {kind}");
            assert_eq!(
                response["result"],
                json!([{"scheme":"jvm", "identifier":"p/Base", "unique":"scheme", "kind": kind}]),
                "{response}"
            );
        }
        finish_session(&mut client, 11).await;
    }
}

/// The selected content format applies to hover and signature documentation
/// independently. Parameter labels are substrings or offset pairs according
/// to labelOffsetSupport, and the active overload/parameter must be valid.
#[tokio::test]
async fn hover_and_signature_help_wire_forms_follow_capabilities() {
    for (name, source, needle) in [
        (
            "A.java",
            "class A { /** Documented method. */ int pick(int a, int b) { return b; } int pick(int a) { return a; } int f() { return pick(1, 2); }}\n",
            "pick(1, 2)",
        ),
        (
            "A.kt",
            "class A { /** Documented method. */ fun pick(a: Int, b: Int) = b\n fun pick(a: Int) = a\n fun f() = pick(1, 2) }\n",
            "pick(1, 2)",
        ),
    ] {
        for (hover_format, signature_format, offsets, per_signature) in [
            ("plaintext", "markdown", false, false),
            ("markdown", "plaintext", true, true),
        ] {
            let case = format!(
                "{name}, hover {hover_format}, signature {signature_format}, offsets {offsets}, per signature {per_signature}"
            );
            let caps = json!({"textDocument": {
                "hover": {"contentFormat": [hover_format]},
                "signatureHelp": {"contextSupport": true, "signatureInformation": {
                    "documentationFormat": [signature_format], "activeParameterSupport": per_signature,
                    "parameterInformation": {"labelOffsetSupport": offsets}
                }}
            }});
            let (mut client, _workspace, uris) = session_on(&[(name, source)], caps).await;
            let doc = json!({"uri": uris[0]});
            let hover = client
                .request(
                    2,
                    "textDocument/hover",
                    json!({"textDocument": doc, "position": position(source, needle)}),
                )
                .await;
            assert_eq!(hover["result"]["contents"]["kind"], hover_format, "{hover}");
            assert!(
                hover["result"]["contents"]["value"]
                    .as_str()
                    .unwrap()
                    .contains("pick"),
                "{case}"
            );
            assert_eq!(
                wire_ascii_text(source, &hover["result"]["range"]),
                "pick",
                "{case}"
            );
            let cursor = position(source, "2)");
            let help = client
                .request(
                    3,
                    "textDocument/signatureHelp",
                    json!({"textDocument": doc, "position": cursor,
                "context": {"triggerKind": 2, "triggerCharacter": ",", "isRetrigger": false}}),
                )
                .await;
            let result = &help["result"];
            let signatures = result["signatures"].as_array().unwrap();
            assert_eq!(signatures.len(), 2, "{help}");
            let active = result["activeSignature"].as_u64().unwrap() as usize;
            assert!(active < signatures.len(), "{case}: {help}");
            let chosen = &signatures[active];
            assert_eq!(chosen["parameters"].as_array().unwrap().len(), 2, "{help}");
            assert_eq!(
                chosen["documentation"]["kind"], signature_format,
                "{case}: {help}"
            );
            assert!(
                chosen["documentation"]["value"]
                    .as_str()
                    .unwrap()
                    .contains("Documented method."),
                "{case}"
            );
            for signature in signatures {
                let label = signature["label"].as_str().unwrap();
                for parameter in signature["parameters"].as_array().unwrap() {
                    if offsets {
                        let pair = parameter["label"].as_array().unwrap();
                        let (start, end) = (
                            pair[0].as_u64().unwrap() as usize,
                            pair[1].as_u64().unwrap() as usize,
                        );
                        assert!(
                            start < end && end <= label.encode_utf16().count(),
                            "{case}: {parameter}"
                        );
                    } else {
                        assert!(
                            label.contains(parameter["label"].as_str().unwrap()),
                            "{case}: {parameter}"
                        );
                    }
                }
                assert!(
                    signature.get("activeParameter").is_none() || per_signature,
                    "{case}"
                );
            }
            if per_signature {
                assert!(result.get("activeParameter").is_none(), "{case}");
                assert_eq!(chosen["activeParameter"], 1, "{case}");
            } else {
                assert_eq!(result["activeParameter"], 1, "{case}");
            }
            let retriggered = client
                .request(
                    4,
                    "textDocument/signatureHelp",
                    json!({"textDocument": doc, "position": cursor,
                "context": {"triggerKind": 3, "isRetrigger": true, "activeSignatureHelp": result}}),
                )
                .await;
            assert_eq!(retriggered["result"], *result, "{case}");
            let none = client
                .request(
                    5,
                    "textDocument/signatureHelp",
                    json!({"textDocument": doc, "position": position(source,"class")}),
                )
                .await;
            assert!(none["result"].is_null(), "{none}");
            finish_session(&mut client, 6).await;
        }
    }
}

/// The two deprecation forms and restricted kind set apply to the real
/// completion item. Resolve must retain its replacement and filtering fields.
#[tokio::test]
async fn completion_items_follow_kind_deprecation_and_markup_capabilities() {
    for (name, source) in [
        (
            "A.java",
            "class A { /** Old method. */ @Deprecated int oldMethod() { return 0; } void f() { this.oldM } }\n",
        ),
        (
            "A.kt",
            "class A { /** Old method. */ @Deprecated(\"old\") fun oldMethod(): Int = 0\n fun f() { this.oldM } }\n",
        ),
    ] {
        for (tags, deprecated, format) in [
            (true, true, "markdown"),
            (false, true, "plaintext"),
            (false, false, "plaintext"),
        ] {
            let case = format!("{name}, tags {tags}, deprecated {deprecated}, {format}");
            let caps = json!({"textDocument": {"completion": {
                "contextSupport": true,
                "completionItemKind": {"valueSet": [1, 6]},
                "completionItem": {"tagSupport": {"valueSet": if tags { vec![1] } else { vec![] }},
                    "deprecatedSupport": deprecated, "documentationFormat": [format]}
            }}});
            let (mut client, _workspace, uris) = session_on(&[(name, source)], caps).await;
            let mut cursor = position(source, "this.oldM");
            cursor["character"] =
                json!(cursor["character"].as_u64().unwrap() + "this.oldM".len() as u64);
            let result = client
                .request(
                    2,
                    "textDocument/completion",
                    json!({"textDocument": {"uri": uris[0]}, "position": cursor,
                "context": {"triggerKind": 1}}),
                )
                .await;
            assert!(result["result"]["isIncomplete"].is_boolean(), "{result}");
            let item = result["result"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["label"] == "oldMethod")
                .unwrap_or_else(|| panic!("{result}"));
            assert!(matches!(item["kind"].as_u64(), Some(1 | 6)), "{item}");
            assert_eq!(item["filterText"], "oldMethod", "{case}");
            assert_eq!(
                item["detail"],
                if name.ends_with(".java") {
                    "int ()"
                } else {
                    "(): Int"
                },
                "{case}"
            );
            assert!(item["sortText"].is_string(), "{case}");
            assert_eq!(item["insertTextFormat"], 1, "{case}");
            assert!(item["data"].is_object(), "{case}");
            assert_eq!(
                item["command"]["command"], "vlie.completion.accepted",
                "{case}"
            );
            assert!(item["command"]["arguments"].is_array(), "{case}");
            assert_eq!(
                wire_ascii_text(source, &item["textEdit"]["range"]),
                "oldM",
                "{case}"
            );
            assert_range_contains(
                &item["textEdit"]["range"],
                &json!({"start": cursor, "end": cursor}),
                &case,
            );
            assert_eq!(
                item.get("tags").cloned(),
                tags.then(|| json!([1])),
                "{item}"
            );
            assert_eq!(
                item.get("deprecated").cloned(),
                (!tags && deprecated).then_some(Value::Bool(true)),
                "{item}"
            );
            for absent in [
                "labelDetails",
                "commitCharacters",
                "preselect",
                "insertText",
                "textEditText",
                "insertTextMode",
            ] {
                assert!(item.get(absent).is_none(), "{absent}: {item}");
            }
            let resolved = client
                .request(3, "completionItem/resolve", item.clone())
                .await;
            let mut resolved_item = resolved["result"].clone();
            let documentation = resolved_item
                .as_object_mut()
                .unwrap()
                .remove("documentation")
                .unwrap();
            assert_eq!(documentation["kind"], format, "{case}");
            assert!(
                documentation["value"]
                    .as_str()
                    .unwrap()
                    .contains("Old method."),
                "{case}"
            );
            assert_eq!(resolved_item, *item, "{resolved}");
            finish_session(&mut client, 4).await;
        }
    }
}

/// The two edits of a completion cannot overlap, including two insertions
/// at the same position. A cached item can no longer be accepted safely if
/// resolving its import collides with its main edit.
#[tokio::test]
async fn completion_resolve_rejects_an_overlapping_import_edit() {
    for (name, source) in [("A.java", "class A {}\n"), ("A.kt", "class A\n")] {
        let caps = json!({"textDocument": {"completion": {"completionItem": {
            "resolveSupport": {"properties": ["additionalTextEdits"]},
            "insertReplaceSupport": true
        }}}});
        let (mut client, _workspace, uris) = session_on(&[(name, source)], caps).await;
        let data = vlie_lsp::resolve::ResolveData::new(
            &gen_lsp_types::Uri::from(uris[0].as_str()),
            &vlie_core::ContentHash::of(source),
            vlie_lsp::resolve::ResolveItem::Completion {
                symbol: None,
                local: None,
                import: Some("p.Helper".into()),
            },
        );
        let item = json!({"label":"Helper", "data":data});
        let resolved = client
            .request(2, "completionItem/resolve", item.clone())
            .await;
        let edits = resolved["result"]["additionalTextEdits"]
            .as_array()
            .unwrap();
        assert_eq!(edits.len(), 1, "{resolved}");
        let mut conflicting = item.clone();
        conflicting["textEdit"] = json!({"range": edits[0]["range"], "newText": "Helper"});
        let answer = client
            .request(3, "completionItem/resolve", conflicting)
            .await;
        assert_eq!(answer["error"]["code"], -32801, "{name}: {answer}");
        // The import's insertion touches the replacement at its start, but
        // coincides with the completion's alternative insertion.
        let insert = &edits[0]["range"];
        assert_eq!(insert["start"], insert["end"], "{name}: {resolved}");
        let start = &insert["start"];
        let replace = json!({"start": start, "end": {
            "line": start["line"], "character": start["character"].as_u64().unwrap() + 1
        }});
        let mut conflicting = item;
        conflicting["textEdit"] =
            json!({"insert": insert, "replace": replace, "newText": "Helper"});
        let answer = client
            .request(4, "completionItem/resolve", conflicting)
            .await;
        assert_eq!(answer["error"]["code"], -32801, "{name}: {answer}");
        finish_session(&mut client, 5).await;
    }
}

#[tokio::test]
async fn inlay_hint_resolve_requires_both_tooltip_and_location_properties() {
    for files in inlay_workspaces() {
        for properties in [
            vec!["tooltip"],
            vec!["label.location"],
            vec!["tooltip", "label.location"],
        ] {
            let case = format!("{}, {properties:?}", files[0].0);
            let lazy = properties.len() == 2;
            let caps = json!({"textDocument": {"inlayHint": {"resolveSupport": {"properties": properties}},
                "hover": {"contentFormat": ["plaintext"]}}});
            let (mut client, _workspace, uris) = session_on(&files, caps).await;
            let hints = inlay_hints_of(&mut client, 2, &uris[0]).await;
            assert_eq!(hints.len(), 2, "{case}");
            let typed = &hints[0];
            assert_eq!(typed["kind"], 1, "{case}");
            assert_eq!(typed["paddingLeft"], false, "{case}");
            assert_eq!(typed["paddingRight"], false, "{case}");
            assert_eq!(hints[1]["paddingRight"], true, "{case}");
            assert!(typed.get("textEdits").is_none(), "{case}");
            assert_eq!(typed.get("tooltip").is_none(), lazy, "{case}");
            assert_eq!(typed["label"][1].get("location").is_none(), lazy, "{case}");
            let result = client.request(3, "inlayHint/resolve", typed.clone()).await;
            let resolved = &result["result"];
            assert_eq!(resolved["tooltip"]["kind"], "plaintext", "{result}");
            assert_eq!(resolved["label"][1]["location"]["uri"], uris[1], "{case}");
            assert_eq!(
                wire_ascii_text(files[1].1, &resolved["label"][1]["location"]["range"]),
                "Box",
                "{case}"
            );
            assert_eq!(resolved["position"], typed["position"], "{case}");
            assert_eq!(resolved["data"], typed["data"], "{case}");
            assert!(resolved["label"][1].get("tooltip").is_none(), "{case}");
            assert!(resolved["label"][1].get("command").is_none(), "{case}");
            if !lazy {
                assert_eq!(*resolved, *typed, "{case}");
            }
            let mut malformed = typed.clone();
            malformed["label"].as_array_mut().unwrap().pop();
            let result = client
                .request(4, "inlayHint/resolve", malformed.clone())
                .await;
            assert_eq!(result["result"], malformed, "{case}");
            let at = &typed["position"];
            let narrow = client
                .request(
                    5,
                    "textDocument/inlayHint",
                    json!({
                        "textDocument": {"uri": uris[0]}, "range": {"start": at, "end": at}
                    }),
                )
                .await;
            assert_eq!(narrow["result"], json!([typed]), "{narrow}");
            let eof = json!({"line": files[0].1.lines().count(), "character": 0});
            let empty = client
                .request(
                    6,
                    "textDocument/inlayHint",
                    json!({
                        "textDocument": {"uri": uris[0]}, "range": {"start": eof, "end": eof}
                    }),
                )
                .await;
            assert_eq!(empty["result"], json!([]), "{empty}");
            finish_session(&mut client, 7).await;
        }
    }
}

#[tokio::test]
async fn rename_workspace_edit_shapes_follow_resource_capabilities() {
    for files in [
        [
            ("A.java", "class A { B field; }\n"),
            ("B.java", "class B {}\n"),
        ],
        [("A.kt", "class A(val field: B)\n"), ("B.kt", "class B\n")],
    ] {
        for (document_changes, operations) in [
            (false, vec!["rename"]),
            (true, vec!["create", "delete"]),
            (true, vec!["rename"]),
        ] {
            let case = format!(
                "{}, documentChanges {document_changes}, {operations:?}",
                files[0].0
            );
            let caps = json!({"textDocument": {"rename": {"prepareSupport": true}},
                "workspace": {"workspaceEdit": {"documentChanges": document_changes, "resourceOperations": operations}}});
            let (mut client, _workspace, uris) = session_on(&files, caps).await;
            let at =
                json!({"textDocument": {"uri": uris[0]}, "position": position(files[0].1, "B")});
            let prepared = client
                .request(2, "textDocument/prepareRename", at.clone())
                .await;
            assert_eq!(prepared["result"]["placeholder"], "B", "{prepared}");
            assert_eq!(
                wire_ascii_text(files[0].1, &prepared["result"]["range"]),
                "B",
                "{case}"
            );
            let mut params = at.clone();
            params["newName"] = json!("Bee");
            let renamed = client.request(3, "textDocument/rename", params).await;
            let result = &renamed["result"];
            if document_changes {
                assert!(result.get("changes").is_none(), "{case}");
                let documents = result["documentChanges"].as_array().unwrap();
                for (file, uri) in uris.iter().enumerate() {
                    let change = documents
                        .iter()
                        .find(|change| change["textDocument"]["uri"] == *uri)
                        .unwrap();
                    assert_eq!(
                        change["textDocument"]["version"],
                        if file == 0 { json!(1) } else { Value::Null },
                        "{case}, {uri}"
                    );
                    assert_eq!(change["edits"][0]["newText"], "Bee", "{case}, {uri}");
                    assert_eq!(
                        wire_ascii_text(files[file].1, &change["edits"][0]["range"]),
                        "B",
                        "{case}, {uri}"
                    );
                }
                if operations == ["rename"] {
                    let moved = documents.last().unwrap();
                    assert_eq!(moved["kind"], "rename", "{case}");
                    assert_eq!(moved["oldUri"], uris[1], "{case}");
                    assert_eq!(moved["newUri"], uris[1].replace("/B.", "/Bee."), "{case}");
                    assert!(moved.get("options").is_none(), "{case}");
                    assert!(moved.get("annotationId").is_none(), "{case}");
                } else {
                    assert!(
                        documents.iter().all(|change| change.get("kind").is_none()),
                        "{case}"
                    );
                }
            } else {
                assert!(result.get("documentChanges").is_none(), "{case}");
                for (file, uri) in uris.iter().enumerate() {
                    assert_eq!(result["changes"][uri][0]["newText"], "Bee", "{case}, {uri}");
                    assert_eq!(
                        wire_ascii_text(files[file].1, &result["changes"][uri][0]["range"]),
                        "B",
                        "{case}, {uri}"
                    );
                }
            }
            assert!(result.get("changeAnnotations").is_none(), "{case}");
            let mut invalid = at;
            invalid["newName"] = json!("");
            let refused = client.request(4, "textDocument/rename", invalid).await;
            assert_eq!(refused["error"]["code"], -32803, "{refused}");
            let missing = client.request(5, "textDocument/prepareRename", json!({"textDocument": {"uri": uris[0]}, "position": {"line": 1, "character": 0}})).await;
            assert!(missing["result"].is_null(), "{missing}");
            finish_session(&mut client, 6).await;
        }
    }
}

/// Apply all edits against the old token array from the end of the array
/// toward its beginning, as specified for SemanticTokensDelta.
fn assert_semantic_delta(old: &Value, delta: &Value, current: &Value) {
    assert!(old["resultId"].is_string());
    assert!(delta["resultId"].is_string());
    assert_ne!(old["resultId"], delta["resultId"]);
    let mut data = old["data"].as_array().unwrap().clone();
    let mut edits = delta["edits"].as_array().unwrap().clone();
    edits.sort_by_key(|edit| std::cmp::Reverse(edit["start"].as_u64().unwrap()));
    for edit in edits {
        let start = edit["start"].as_u64().unwrap() as usize;
        let count = edit["deleteCount"].as_u64().unwrap() as usize;
        assert_eq!(start % 5, 0);
        assert_eq!(count % 5, 0);
        let inserted = edit["data"].as_array().cloned().unwrap_or_default();
        data.splice(start..start + count, inserted);
    }
    assert_eq!(data, *current["data"].as_array().unwrap());
}

/// The only semantic token encoding specified in LSP 3.18 is relative.
/// A legacy client without the capability keeps the provider, but an
/// explicit list without relative cannot use any of the three requests.
#[tokio::test]
async fn semantic_tokens_require_a_mutually_supported_format() {
    for (name, language) in [("A.java", "java"), ("A.kt", "kotlin")] {
        let source = "class A {}\n";
        for (formats, supported) in [
            (None, true),
            (Some(json!([])), false),
            (Some(json!(["future"])), false),
            (Some(json!(["future", "relative"])), true),
        ] {
            let workspace = tempfile::tempdir().unwrap();
            let path = workspace.path().join(name);
            std::fs::write(&path, source).unwrap();
            let root = vlie_lsp::uri::from_path(workspace.path()).0;
            let uri = vlie_lsp::uri::from_path(&path).0;
            let (mut client, _server) = start();
            let mut capabilities = json!({"workspace": {
                "semanticTokens": {"refreshSupport": true},
                "inlineValue": {"refreshSupport": true}
            }});
            if let Some(formats) = formats {
                capabilities["textDocument"] = json!({"semanticTokens": {
                    "formats": formats, "requests": {"full": {"delta": true}, "range": true},
                    "tokenTypes": ["class"], "tokenModifiers": []
                }});
            }
            let initialized = client
                .request(
                    1,
                    "initialize",
                    json!({"processId": null, "rootUri": root, "capabilities": capabilities}),
                )
                .await;
            assert!(initialized.get("error").is_none(), "{initialized}");
            let provider = initialized["result"]["capabilities"].get("semanticTokensProvider");
            client.notify("initialized", json!({})).await;
            client.notify("textDocument/didOpen", json!({"textDocument": {"uri": uri, "languageId": language, "version": 1, "text": source}})).await;
            client.server_request(MARKER).await;
            let doc = json!({"uri": uri});
            let full = client
                .request(
                    2,
                    "textDocument/semanticTokens/full",
                    json!({"textDocument": doc}),
                )
                .await;
            let previous = full["result"]["resultId"].as_str().unwrap_or("absent");
            let delta = client
                .request(
                    3,
                    "textDocument/semanticTokens/full/delta",
                    json!({"textDocument": doc, "previousResultId": previous}),
                )
                .await;
            let range = client.request(4, "textDocument/semanticTokens/range", json!({"textDocument": doc, "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 10}}})).await;
            // Collect the advertised and executed contract together: a server
            // skipping only registration would still fail the method checks.
            let expected_error = if supported {
                Value::Null
            } else {
                json!(-32803)
            };
            assert_eq!(
                json!([
                    provider.is_some(),
                    full["error"]["code"],
                    delta["error"]["code"],
                    range["error"]["code"]
                ]),
                json!([supported, expected_error, expected_error, expected_error]),
                "{name}: {capabilities}: {full} {delta} {range}"
            );
            if supported {
                assert!(full["result"]["data"].is_array());
                assert!(delta["result"]["edits"].is_array() || delta["result"]["data"].is_array());
                assert!(range["result"]["data"].is_array());
                client
                    .server_request("workspace/semanticTokens/refresh")
                    .await;
            } else {
                assert!(
                    client
                        .skipped
                        .iter()
                        .all(|message| message["method"] != "workspace/semanticTokens/refresh")
                );
            }
            finish_session(&mut client, 5).await;
        }
    }
}

/// REQ-9847, REQ-9848: a local class's method can follow a hierarchy item
/// in both directions while its content hash still identifies its text.
#[tokio::test]
async fn local_callable_hierarchy_items_use_content_checked_selections() {
    for (path, text) in [
        (
            "A.java",
            "class A { static void leaf() {} void outer() { class Local { void inner() { A.leaf(); } } Local local = new Local(); local.inner(); } }",
        ),
        (
            "A.kt",
            "fun leaf() {}\nfun outer() { class Local { fun inner() { leaf() } }; val local = Local(); local.inner() }",
        ),
    ] {
        let (mut client, _workspace, uris) = session_on(&[(path, text)], json!({})).await;
        let uri = &uris[0];
        let at = |needle: &str| json!({"textDocument": {"uri": uri}, "position": position(text, needle)});
        let prepared = client
            .request(2, "textDocument/prepareCallHierarchy", at("leaf()"))
            .await;
        let leaf = prepared["result"][0].clone();
        assert_eq!(leaf["name"], "leaf", "{prepared}");
        let incoming = client
            .request(3, "callHierarchy/incomingCalls", json!({"item": leaf}))
            .await;
        assert_eq!(
            incoming["result"].as_array().map(Vec::len),
            Some(1),
            "{incoming}"
        );
        let inner = incoming["result"][0]["from"].clone();
        assert_eq!(inner["name"], "inner", "{incoming}");
        assert_eq!(inner["data"]["item"]["kind"], "bodyCall");
        assert_eq!(inner["selectionRange"]["start"], position(text, "inner()"));
        let prepared_inner = client
            .request(4, "textDocument/prepareCallHierarchy", at("inner()"))
            .await;
        assert_eq!(prepared_inner["result"][0], inner, "{prepared_inner}");
        let outgoing = client
            .request(5, "callHierarchy/outgoingCalls", json!({"item": inner}))
            .await;
        assert_eq!(
            outgoing["result"].as_array().map(Vec::len),
            Some(1),
            "{outgoing}"
        );
        assert_eq!(outgoing["result"][0]["to"]["name"], "leaf");
        assert_eq!(
            outgoing["result"][0]["fromRanges"],
            incoming["result"][0]["fromRanges"]
        );
        let users = client
            .request(6, "callHierarchy/incomingCalls", json!({"item": inner}))
            .await;
        assert_eq!(users["result"].as_array().map(Vec::len), Some(1), "{users}");
        assert_eq!(users["result"][0]["from"]["name"], "outer");
        let outer = &users["result"][0]["from"];
        let outgoing = client
            .request(7, "callHierarchy/outgoingCalls", json!({"item": outer}))
            .await;
        let calls = outgoing["result"].as_array().unwrap();
        assert!(
            calls.iter().any(|call| call["to"]["name"] == "inner"),
            "{outgoing}"
        );
        assert!(
            calls.iter().all(|call| call["to"]["name"] != "leaf"),
            "{outgoing}"
        );

        // A kind mismatch cannot reinterpret the same offset as another declaration.
        let mut wrong = inner.clone();
        wrong["data"]["item"]["symbolKind"] = json!("Field");
        let answer = client
            .request(8, "callHierarchy/outgoingCalls", json!({"item": wrong}))
            .await;
        assert_eq!(answer["result"], Value::Null, "{answer}");
        client
            .notify(
                "textDocument/didChange",
                json!({"textDocument": {"uri": uri, "version": 2},
            "contentChanges": [{"text": format!("// changed\n{text}")}]}),
            )
            .await;
        let answer = client
            .request(9, "callHierarchy/outgoingCalls", json!({"item": inner}))
            .await;
        assert_eq!(answer["result"], Value::Null, "{answer}");
    }
}
