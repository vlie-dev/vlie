// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unwinding notification and event handlers, injected into the whole server
//! (REQ-9942).

use std::sync::Arc;
use std::time::Duration;

use async_lsp::{ErrorCode, ResponseError};
use gen_lsp_types::{LspRequestMethod, MessageDirection, Request, Uri};
use parking_lot::Mutex;
use salsa::EventKind;
use serde_json::{Value, json};
use vlie_lsp_tests::wire::ServeWire as _;
use vlie_salsa::VlieDatabase;

use super::Wire;

const URI: &str = "file:///poison/A.java";
const KOTLIN: &str = "file:///poison/B.kt";
const OTHER: &str = "file:///poison/Other.java";

fn source(uri: &str, name: &str) -> String {
    if uri.ends_with(".kt") {
        format!("class B {{ val {name} = 1; fun f() {{ val x = {name} }} }}\n")
    } else {
        format!("class A {{ int {name}; void f() {{ int x = {name}; }} }}\n")
    }
}

#[derive(Clone, Copy)]
enum Fault {
    Cancel,
    Panic(&'static str),
}

fn fault_for(change: &'static str, uri: &str, text: Option<&str>) -> Option<Fault> {
    let marked = |marker: &str| text.is_some_and(|text| text.contains(marker));
    if marked("/*cancel*/") {
        Some(Fault::Cancel)
    } else if marked("/*panic*/") || (change == "Close" && uri.contains("PanicClose")) {
        Some(Fault::Panic(change))
    } else {
        None
    }
}

enum Marker {}

impl Request for Marker {
    type Params = Value;
    type Result = bool;
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/marker");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

enum IsOpen {}

impl Request for IsOpen {
    type Params = Value;
    type Result = bool;
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/isOpen");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

struct Client {
    wire: Wire,
    id: i64,
    pending_fault: Arc<Mutex<Option<Fault>>>,
}

impl Client {
    async fn start(capabilities: Value) -> Client {
        Self::start_with(capabilities, None).await
    }

    async fn start_with(capabilities: Value, indexed_path: Option<&str>) -> Client {
        let pending_fault: Arc<Mutex<Option<Fault>>> = Arc::new(Mutex::new(None));
        let hook_fault = Arc::clone(&pending_fault);
        let indexed_path = indexed_path.map(str::to_owned);
        let mut wire = super::serve(move |router| {
            // Drive the untouched production `register_core` document handlers
            // and inject faults via Salsa's write hook inside `change_document`.
            let mut db = VlieDatabase::with_event_hook(move |event| {
                if matches!(event.kind, EventKind::DidSetCancellationFlag)
                    && let Some(fault) = hook_fault.lock().take()
                {
                    match fault {
                        Fault::Cancel => {
                            std::panic::resume_unwind(Box::new(salsa::Cancelled::PendingWrite));
                        }
                        Fault::Panic(change) => panic!("{change} handler exploded"),
                    }
                }
            });
            let state = router.state_mut();
            let mut files = Vec::new();
            if let Some(path) = indexed_path {
                let id = state
                    .workspace
                    .vfs
                    .intern_file(&path, vlie_vfs::FileLanguage::Java);
                vlie_salsa::apply_vfs_changes(
                    &mut db,
                    &[vlie_salsa::VfsChange::create(
                        id,
                        "".into(),
                        vlie_core::Language::Java,
                        vlie_core::logical_path(std::path::Path::new(&path)),
                        salsa::Durability::MEDIUM,
                    )],
                );
                files.push(id);
            }
            let workspace = vlie_salsa::Workspace::new(&db, Arc::from(files));
            db.set_workspace_handle(workspace);
            state.workspace.db = db;
            router.request::<IsOpen, _>(|state, params| {
                let open = params["uri"]
                    .as_str()
                    .is_some_and(|uri| state.open_file(&Uri(uri.to_owned())).is_some());
                std::future::ready(Ok(open))
            });
            // Takes every refresh that waits, and answers whether none did.
            // Then a marker follows every refresh already sent.
            router.request::<Marker, _>(|state, _| {
                let view = vlie_lsp_delivery::refresh::RefreshView {
                    db: &state.workspace.db,
                    open: &state.open,
                    client: &state.client,
                    mode: state.delivery.mode(),
                };
                let settled =
                    vlie_lsp_delivery::refresh::take_due(&mut state.refresh, &view).is_empty();
                if settled {
                    let client = state.client.clone();
                    tokio::spawn(async move {
                        vlie_lsp_session::window::log_info(&client, "refreshes drained");
                    });
                }
                std::future::ready(Ok(settled))
            });
        });
        wire.initialize_full(capabilities).await;
        wire.until(|m| {
            m["method"] == "$/logTrace" && m["params"]["message"] == "indexing finished"
        })
        .await;
        wire.wait_for_usage_collection().await;
        wire.forget_seen();
        Client {
            wire,
            id: 0,
            pending_fault,
        }
    }

    async fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        self.wire.send_request(self.id, method, params).await;
        self.wire.response(self.id).await
    }

    /// The answer to a request, sent again while an earlier write cancels it,
    /// as `ContentModified` tells a client to.
    async fn settled(&mut self, method: &str, params: Value) -> Value {
        for _ in 0..500 {
            let response = self.request(method, params.clone()).await;
            if response["error"]["code"] != json!(ErrorCode::CONTENT_MODIFIED.0) {
                return response;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{method} stayed ContentModified: {params}");
    }

    /// Pass every refresh the changes so far caused.
    async fn drain_refreshes(&mut self) {
        for _ in 0..500 {
            if self.request("test/marker", Value::Null).await["result"] == json!(true) {
                self.wire
                    .until(|m| m["params"]["message"] == "refreshes drained")
                    .await;
                self.wire.forget_seen();
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the refreshes never settled");
    }

    async fn open(&mut self, uri: &str, text: &str) {
        let fault = fault_for("Open", uri, Some(text));
        if fault.is_some() {
            self.wire.wait_for_usage_collection().await;
        }
        *self.pending_fault.lock() = fault;
        let language = if uri.ends_with(".kt") {
            "kotlin"
        } else {
            "java"
        };
        let document = json!({"uri": uri, "languageId": language, "version": 1, "text": text});
        self.wire
            .notify("textDocument/didOpen", json!({"textDocument": document}))
            .await;
    }

    /// Insert `text` at the start of the document.
    async fn insert(&mut self, uri: &str, text: &str) {
        let fault = fault_for("Edit", uri, Some(text));
        if fault.is_some() {
            self.wire.wait_for_usage_collection().await;
        }
        *self.pending_fault.lock() = fault;
        let start = json!({"line": 0, "character": 0});
        self.wire
            .notify(
                "textDocument/didChange",
                json!({
                    "textDocument": {"uri": uri, "version": 2},
                    "contentChanges": [{"range": {"start": start, "end": start}, "text": text}]
                }),
            )
            .await;
    }

    async fn close(&mut self, uri: &str) {
        let fault = fault_for("Close", uri, None);
        if fault.is_some() {
            self.wire.wait_for_usage_collection().await;
        }
        *self.pending_fault.lock() = fault;
        self.wire
            .notify(
                "textDocument/didClose",
                json!({"textDocument": {"uri": uri}}),
            )
            .await;
    }

    async fn assert_poisoned(&mut self, uri: &str) {
        for method in ["textDocument/hover", "textDocument/diagnostic"] {
            let response = self.request(method, hover_params(uri, "")).await;
            assert_eq!(
                response["error"]["code"],
                json!(ErrorCode::CONTENT_MODIFIED.0),
                "{method} on {uri}: {response}"
            );
        }
    }

    /// Hover `name` in the document and find it in the answer.
    async fn assert_answers(&mut self, uri: &str, name: &str) {
        let text = source(uri, name);
        let hover = self
            .settled("textDocument/hover", hover_params(uri, &text))
            .await;
        assert!(
            hover["result"]["contents"].to_string().contains(name),
            "{uri} {name}: {hover}"
        );
    }

    /// Find one `window/showMessage` of type `Error` and one
    /// `window/logMessage` of type `Error` that carry `message`.
    async fn assert_reported_once(&mut self, message: &str) {
        let is_report = |m: &Value, method: &str| {
            m["method"] == method
                && m["params"]["type"] == 1
                && m["params"]["message"]
                    .as_str()
                    .is_some_and(|text| text.contains(message))
        };
        let shown = self
            .wire
            .until(|m| is_report(m, "window/showMessage"))
            .await;
        // One more round trip lets a second report arrive.
        self.request("test/isOpen", json!({})).await;
        let count = |method: &str| {
            self.wire
                .seen()
                .iter()
                .filter(|m| is_report(m, method))
                .count()
        };
        // The log message is sent first, so `until` passed over it.
        assert_eq!(count("window/logMessage"), 1, "{shown}");
        assert_eq!(count("window/showMessage"), 0, "{shown}");
    }

    fn assert_silent(&self) {
        assert!(
            !self.wire.seen().iter().any(|m| {
                m["method"] == "window/showMessage"
                    || (m["method"] == "window/logMessage" && m["params"]["type"] == 1)
            }),
            "{:?}",
            self.wire.seen()
        );
    }
}

/// The position of the last use of the field, or the start for no text.
fn hover_params(uri: &str, text: &str) -> Value {
    let at = text.rfind("x = ").map_or(0, |found| found + "x = ".len());
    json!({"textDocument": {"uri": uri}, "position": {"line": 0, "character": at}})
}

/// REQ-9942, REQ-9822: a panic after `didChange` applied keeps the server
/// alive, reports once, asks for diagnostics again, and poisons only that
/// document until it is opened again, in Java and Kotlin.
#[tokio::test(flavor = "multi_thread")]
async fn a_panicking_change_poisons_its_document_until_it_is_reopened() {
    for uri in [URI, KOTLIN] {
        let mut client = Client::start(json!({
            "textDocument": {"diagnostic": {}},
            "workspace": {"diagnostics": {"refreshSupport": true}}
        }))
        .await;
        client.open(uri, &source(uri, "value")).await;
        client.open(OTHER, &source(OTHER, "other")).await;
        client.drain_refreshes().await;

        client.insert(uri, "/*panic*/").await;
        client
            .assert_reported_once("textDocument/didChange handler panicked")
            .await;
        client
            .wire
            .until(|m| m["method"] == "workspace/diagnostic/refresh")
            .await;
        client.wire.forget_seen();

        // A further change is dropped, so the handler doesn't panic again.
        client.insert(uri, " ").await;
        client.assert_poisoned(uri).await;
        client.assert_answers(OTHER, "other").await;
        client.assert_silent();

        client.open(uri, &source(uri, "renamed")).await;
        client.assert_answers(uri, "renamed").await;
    }
}

/// REQ-9942: a panic in `didOpen` poisons its document.
#[tokio::test(flavor = "multi_thread")]
async fn a_panicking_open_poisons_its_document() {
    let mut client = Client::start_with(json!({}), Some("/poison/A.java")).await;
    client
        .open(URI, &format!("/*panic*/{}", source(URI, "value")))
        .await;
    client
        .assert_reported_once("textDocument/didOpen handler panicked")
        .await;
    client.assert_poisoned(URI).await;
    client.open(URI, &source(URI, "renamed")).await;
    client.assert_answers(URI, "renamed").await;
}

/// REQ-9942, REQ-8799: a panic in `didClose` poisons its document, and a
/// close after a failed change still closes it and leaves it poisoned.
#[tokio::test(flavor = "multi_thread")]
async fn a_close_poisons_when_it_panics_and_cleans_up_a_poisoned_document() {
    let closing = "file:///poison/PanicClose.java";
    let mut client = Client::start(json!({})).await;
    client.open(closing, &source(closing, "value")).await;
    client.close(closing).await;
    client
        .assert_reported_once("textDocument/didClose handler panicked")
        .await;
    client.assert_poisoned(closing).await;

    client.open(URI, &source(URI, "value")).await;
    client.insert(URI, "/*panic*/").await;
    client
        .assert_reported_once("textDocument/didChange handler panicked")
        .await;
    client.wire.forget_seen();
    client.close(URI).await;
    let cleared = client
        .wire
        .until(|m| {
            m["method"] == "textDocument/publishDiagnostics"
                && m["params"]["uri"] == URI
                && m["params"].get("version").is_none()
        })
        .await;
    assert_eq!(cleared["params"]["diagnostics"], json!([]), "{cleared}");
    let open = client.request("test/isOpen", json!({"uri": URI})).await;
    assert_eq!(open["result"], json!(false), "{open}");
    client.assert_poisoned(URI).await;
}

/// REQ-9942: a Salsa cancellation is silent but leaves the document
/// poisoned, and neither a cancelled nor a malformed `didOpen` clears it.
#[tokio::test(flavor = "multi_thread")]
async fn only_a_finished_open_clears_a_poisoned_document() {
    let mut client = Client::start(json!({})).await;
    client.open(URI, &source(URI, "value")).await;
    client.insert(URI, "/*cancel*/").await;
    client.assert_poisoned(URI).await;

    client
        .wire
        .notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": URI}}),
        )
        .await;
    client.assert_poisoned(URI).await;

    client
        .open(URI, &format!("/*cancel*/{}", source(URI, "value")))
        .await;
    client.assert_poisoned(URI).await;
    client.assert_silent();

    client.open(URI, &source(URI, "renamed")).await;
    client.assert_answers(URI, "renamed").await;
}

/// REQ-9942: a document poisoned through a symbolic link is poisoned under
/// its real path too.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn every_path_to_a_poisoned_file_is_poisoned() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("A.java");
    std::fs::write(&real, source(URI, "value")).unwrap();
    let link = dir.path().join("Link.java");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let real = vlie_lsp_protocol::uri::from_path(&real).0;
    let link = vlie_lsp_protocol::uri::from_path(&link).0;

    let mut client = Client::start(json!({})).await;
    client.open(&link, &source(URI, "value")).await;
    client.insert(&link, "/*panic*/").await;
    client.assert_poisoned(&real).await;
}

/// The typed dispatch boundary refuses unknown methods and invalid shapes
/// before checking a document's state. Unknown fields cannot name another
/// document for an otherwise valid request.
#[tokio::test]
async fn review_protocol_errors_precede_document_refusal() {
    let mut client = Client::start(json!({})).await;
    let text = source(OTHER, "otherValue");
    client.open(OTHER, &text).await;
    client.open(URI, &source(URI, "value")).await;
    client.insert(URI, "/*panic*/").await;
    client.wire.wait_for_usage_collection().await;

    let unknown = client
        .request("$/unknown", json!({"textDocument": {"uri": URI}}))
        .await;
    assert_eq!(unknown["error"]["code"], ErrorCode::METHOD_NOT_FOUND.0);
    let malformed = client
        .request("textDocument/hover", json!({"textDocument": {"uri": URI}}))
        .await;
    assert_eq!(malformed["error"]["code"], ErrorCode::INVALID_PARAMS.0);
    let mut params = hover_params(OTHER, &text);
    params["data"] = json!({"uri": URI});
    let hover = client.settled("textDocument/hover", params).await;
    assert!(
        hover["result"]["contents"]
            .to_string()
            .contains("otherValue"),
        "{hover}"
    );
}

/// REQ-9942: a command that names a poisoned document sends no edit.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_on_a_poisoned_document_sends_no_edit() {
    let mut client = Client::start(json!({"workspace": {"applyEdit": true}})).await;
    client
        .open(URI, "import java.util.List;\nclass A {}\n")
        .await;
    let start = json!({"line": 0, "character": 0});
    let listed = client
        .settled(
            "textDocument/codeAction",
            json!({
                "textDocument": {"uri": URI},
                "range": {"start": start, "end": start},
                "context": {"diagnostics": [], "only": ["source.organizeImports"]}
            }),
        )
        .await;
    let command = &listed["result"][0];
    assert_eq!(command["command"], "vlie.applyCodeAction", "{listed}");

    client.insert(URI, "/*panic*/").await;
    client.wire.forget_seen();
    let ran = client
        .request(
            "workspace/executeCommand",
            json!({"command": command["command"], "arguments": command["arguments"]}),
        )
        .await;
    assert_eq!(
        ran["error"]["code"],
        json!(ErrorCode::CONTENT_MODIFIED.0),
        "{ran}"
    );
    assert!(
        !client
            .wire
            .seen()
            .iter()
            .any(|m| m["method"] == "workspace/applyEdit"),
        "{:?}",
        client.wire.seen()
    );
}

enum StartJob {}

impl Request for StartJob {
    type Params = bool;
    type Result = Value;
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/startJob");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

/// A job's result, whose handler panics, or is cancelled.
struct Ended {
    cancel: bool,
}

/// REQ-9942: a job-completion event that panics is reported, one that is
/// cancelled is not, and the server keeps running after both.
#[tokio::test(flavor = "multi_thread")]
async fn an_unwinding_job_completion_event_keeps_the_server_alive() {
    let mut wire = super::serve(|router| {
        vlie_lsp_session::executor::on_each_job::<Ended>(router, |state, Ended { cancel }| {
            vlie_lsp_session::window::log_info(&state.client, "completion handled");
            if cancel {
                std::panic::resume_unwind(Box::new(salsa::Cancelled::PendingWrite));
            }
            panic!("completion handler exploded");
        });
        router.request::<StartJob, _>(|state, cancel| {
            vlie_lsp_session::executor::spawn_disk_job(
                state,
                "test",
                move || Ended { cancel },
                move |_| Ended { cancel },
            );
            std::future::ready(Ok::<_, ResponseError>(Value::Null))
        });
    });
    wire.initialize_full(json!({})).await;
    let mut client = Client {
        wire,
        id: 0,
        pending_fault: Arc::new(Mutex::new(None)),
    };
    client.open(URI, &source(URI, "value")).await;

    client.request("test/startJob", json!(true)).await;
    client
        .wire
        .until(|m| m["params"]["message"] == "completion handled")
        .await;
    client.assert_answers(URI, "value").await;
    client.assert_silent();

    client.request("test/startJob", json!(false)).await;
    client
        .assert_reported_once("completion handler exploded")
        .await;
    client.assert_answers(URI, "value").await;
}
