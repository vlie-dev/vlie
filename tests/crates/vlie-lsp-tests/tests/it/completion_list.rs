// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use async_lsp::ErrorCode;
use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
use parking_lot::{Condvar, Mutex};
use salsa::EventKind;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::handler_wire::Wire;
use vlie_lsp::cancellation::SERVER_CANCELLED;
use vlie_lsp::router::Router;
use vlie_lsp::server::ServerState;
use vlie_lsp_scheduling::superseding::CancelHandle;
use vlie_lsp_tests::wire::ServeWire as _;
use vlie_runtime::scheduler::Scheduler;
use vlie_salsa::VlieDatabase;
use vlie_test_mocks::scheduling::occupy;

#[test]
fn overlapping_completion_edits_normalize_reversed_endpoints() {
    let at = |character| gen_lsp_types::Position::new(0, character);
    let forward = gen_lsp_types::Range::new(at(1), at(3));
    let reversed = gen_lsp_types::Range::new(at(3), at(1));
    let interior = gen_lsp_types::Range::new(at(2), at(2));
    let boundary = gen_lsp_types::Range::new(at(1), at(1));
    assert!(vlie_lsp::completion::overlaps(reversed, interior));
    assert!(vlie_lsp::completion::overlaps(interior, reversed));
    assert!(vlie_lsp::completion::overlaps(reversed, forward));
    assert!(!vlie_lsp::completion::overlaps(reversed, boundary));
    assert!(vlie_lsp::completion::overlaps(boundary, boundary));
}

/// How long a test waits for the held completion to reach its thread.
const ENTERED_WITHIN: Duration = Duration::from_secs(120);

/// Read-only probe inspecting `ServerState::completions` so tests can assert
/// cancellation directly on the real production completion request's
/// `CancelHandle` without replacing `textDocument/completion`.
enum TrackedCompletion {}

impl Request for TrackedCompletion {
    type Params = Value;
    type Result = bool;
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/trackedCompletion");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

/// Holds the first Salsa query execution of a real `textDocument/completion`
/// request once armed, releasing automatically when a database write sets
/// Salsa's cancellation flag (`didChange`/`didClose`) or when explicitly
/// released after a superseding completion answers `-32800 RequestCancelled`.
struct CompletionHold {
    armed: AtomicBool,
    released: Mutex<bool>,
    condvar: Condvar,
    entered: Mutex<Option<oneshot::Sender<()>>>,
    captured: Mutex<Option<CancelHandle>>,
}

impl CompletionHold {
    fn new() -> (Arc<Self>, oneshot::Receiver<()>) {
        let (tx, rx) = oneshot::channel();
        let hold = Arc::new(Self {
            armed: AtomicBool::new(false),
            released: Mutex::new(false),
            condvar: Condvar::new(),
            entered: Mutex::new(Some(tx)),
            captured: Mutex::new(None),
        });
        (hold, rx)
    }

    fn arm(&self) {
        *self.released.lock() = false;
        self.armed.store(true, Ordering::Release);
    }

    fn release(&self) {
        *self.released.lock() = true;
        self.condvar.notify_all();
    }

    fn take_captured(&self) -> Option<CancelHandle> {
        self.captured.lock().take()
    }

    fn on_event(&self, event: &salsa::Event) {
        match event.kind {
            EventKind::DidSetCancellationFlag => {
                // A database write (`didChange`/`didClose`) cancelled the
                // revision; release the held worker immediately so Salsa can
                // unwind and rerun or finish the write.
                self.release();
            }
            EventKind::WillCheckCancellation
                if self
                    .armed
                    .compare_exchange(true, false, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok() =>
            {
                if let Some(tx) = self.entered.lock().take() {
                    let _ = tx.send(());
                }
                let deadline = Instant::now() + ENTERED_WITHIN;
                let mut released = self.released.lock();
                while !*released {
                    if self.condvar.wait_until(&mut released, deadline).timed_out() {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
}

/// Install `hold`'s Salsa event hook and read-only tracker probe on the server
/// so tests drive the untouched production `textDocument/completion` handler.
fn install_completion_hold(router: &mut Router<ServerState>, hold: Arc<CompletionHold>) {
    let probe_hold = Arc::clone(&hold);
    router.state_mut().workspace.db = VlieDatabase::with_event_hook(move |event| {
        hold.on_event(&event);
    });
    router.request::<TrackedCompletion, _>(move |state, params| {
        let uri = gen_lsp_types::Uri(
            params["uri"]
                .as_str()
                .expect("uri string in test/trackedCompletion")
                .to_owned(),
        );
        let handle = state.completions.tracked_handle(&uri);
        let is_tracked = handle.is_some();
        if params["capture"].as_bool().unwrap_or(false) {
            *probe_hold.captured.lock() = handle;
        }
        std::future::ready(Ok(is_tracked))
    });
}

async fn is_tracked(wire: &mut Wire, id: i64, uri: &str) -> bool {
    wire.send_request(
        id,
        "test/trackedCompletion",
        json!({"uri": uri, "capture": false}),
    )
    .await;
    let reply = wire.response(id).await;
    reply["result"]
        .as_bool()
        .unwrap_or_else(|| panic!("expected bool from test/trackedCompletion: {reply}"))
}

async fn capture_tracked(
    wire: &mut Wire,
    id: i64,
    uri: &str,
    hold: &CompletionHold,
) -> CancelHandle {
    wire.send_request(
        id,
        "test/trackedCompletion",
        json!({"uri": uri, "capture": true}),
    )
    .await;
    let reply = wire.response(id).await;
    assert_eq!(
        reply["result"],
        json!(true),
        "expected active tracked completion for {uri}: {reply}"
    );
    hold.take_captured().expect("captured tracked CancelHandle")
}

/// The position just past `needle` in `text`.
fn after(text: &str, needle: &str) -> Value {
    let offset = text.find(needle).expect("needle in test source") + needle.len();
    position_at(text, offset)
}

/// The position of `needle` in `text`.
fn at(text: &str, needle: &str) -> Value {
    position_at(text, text.find(needle).expect("needle in test source"))
}

fn position_at(text: &str, offset: usize) -> Value {
    let line = text[..offset].matches('\n').count();
    let character = offset - text[..offset].rfind('\n').map_or(0, |n| n + 1);
    json!({"line": line, "character": character})
}

async fn open(wire: &mut Wire, uri: &str, language: &str, text: &str) {
    let document = json!({"uri": uri, "languageId": language, "version": 1, "text": text});
    wire.notify("textDocument/didOpen", json!({"textDocument": document}))
        .await;
}

async fn entered(receiver: oneshot::Receiver<()>) {
    tokio::time::timeout(ENTERED_WITHIN, receiver)
        .await
        .expect("the held completion reaches its thread")
        .expect("the held completion signals once");
}

fn offers(answer: &Value, label: &str) -> bool {
    answer["result"]["items"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item["label"] == label))
}

/// REQ-1355, REQ-9816, REQ-9930: a completion on another document and
/// hover, definition and diagnostic requests on the same one leave the
/// completion in flight alone, while a newer completion for its document
/// supersedes it with `-32800 RequestCancelled`, never `-32802`, answers
/// itself. Java and Kotlin alike.
#[tokio::test(flavor = "multi_thread")]
async fn a_newer_completion_supersedes_the_one_in_flight_for_its_document() {
    let cases = [
        (
            "java",
            ["file:///comp/A.java", "file:///comp/B.java"],
            [
                "class A { int alpha; void f() { int x = alpha; int y = al; } }\n",
                "class B { int beta; void g() { int z = be; } }\n",
            ],
        ),
        (
            "kotlin",
            ["file:///comp/A.kt", "file:///comp/B.kt"],
            [
                "class A { val alpha = 1; fun f() { val x = alpha; val y = al } }\n",
                "class B { val beta = 1; fun g() { val z = be } }\n",
            ],
        ),
    ];
    for (language, [uri_a, uri_b], [text_a, text_b]) in cases {
        let (hold, receiver) = CompletionHold::new();
        let hook_hold = Arc::clone(&hold);
        let mut wire = Wire::serve(move |router| install_completion_hold(router, hook_hold));
        wire.initialize_full(json!({"textDocument": {"diagnostic": {}}}))
            .await;
        open(&mut wire, uri_a, language, text_a).await;
        open(&mut wire, uri_b, language, text_b).await;
        wire.wait_for_usage_collection().await;

        let completing_a =
            json!({"textDocument": {"uri": uri_a}, "position": after(text_a, "= al")});
        hold.arm();
        wire.send_request(1, "textDocument/completion", completing_a.clone())
            .await;
        entered(receiver).await;
        let first_cancel = capture_tracked(&mut wire, 100, uri_a, &hold).await;
        assert!(
            !first_cancel.is_cancelled(),
            "{language}: newly started completion 1 must be uncancelled"
        );

        let completing_b =
            json!({"textDocument": {"uri": uri_b}, "position": after(text_b, "= be")});
        wire.send_request(2, "textDocument/completion", completing_b)
            .await;
        let other = wire.response(2).await;
        assert!(offers(&other, "beta"), "{language}: {other}");

        let alpha = json!({"textDocument": {"uri": uri_a}, "position": at(text_a, "alpha;")});
        wire.send_request(3, "textDocument/hover", alpha.clone())
            .await;
        wire.send_request(4, "textDocument/definition", alpha).await;
        wire.send_request(
            5,
            "textDocument/diagnostic",
            json!({"textDocument": {"uri": uri_a}}),
        )
        .await;
        let hover = wire.response(3).await;
        assert!(!hover["result"].is_null(), "{language}: {hover}");
        let definition = wire.response(4).await;
        assert!(!definition["result"].is_null(), "{language}: {definition}");
        let pulled = wire.response(5).await;
        assert_eq!(pulled["result"]["kind"], "full", "{language}: {pulled}");

        // REQ-1355, REQ-9816, REQ-9930: other-document completion and
        // same-document hover, definition, and diagnostics leave completion 1
        // tracked, uncancelled, and without an early response.
        assert!(
            is_tracked(&mut wire, 101, uri_a).await,
            "{language}: completion 1 must stay tracked before superseding request 6"
        );
        assert!(
            !first_cancel.is_cancelled(),
            "{language}: unrelated requests must leave completion 1 uncancelled"
        );
        assert!(
            !wire.seen().iter().any(|m| m.get("id") == Some(&json!(1))),
            "{language}: completion 1 must not have answered early: {:?}",
            wire.seen()
        );

        wire.send_request(6, "textDocument/completion", completing_a)
            .await;
        let superseded = wire.response(1).await;
        let code = &superseded["error"]["code"];
        assert_eq!(
            code,
            &json!(ErrorCode::REQUEST_CANCELLED.0),
            "{language}: {superseded}"
        );
        assert_ne!(code, &json!(SERVER_CANCELLED.0), "{language}: {superseded}");
        assert!(
            first_cancel.is_cancelled(),
            "{language}: superseding completion 6 must signal cancellation on worker 1 before releasing hold"
        );
        hold.release();
        let newer = wire.response(6).await;
        assert!(offers(&newer, "alpha"), "{language}: {newer}");
    }
}

/// The database's revision and write count.
enum Observed {}

impl Request for Observed {
    type Params = Value;
    type Result = Value;
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/observed");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
}

fn labels(answer: &Value) -> Vec<String> {
    answer["result"]["items"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item["label"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// REQ-1348, REQ-9836: accepting a completion reports through
/// `vlie.completion.accepted`, ranks that symbol first in later lists and
/// in the inline suggestion, and takes no database write, so no Salsa
/// revision passes. A local carries no command. Java and Kotlin alike.
#[tokio::test(flavor = "multi_thread")]
async fn accepting_a_completion_boosts_it_without_a_database_write() {
    let cases = [
        (
            "java",
            "file:///comp/A.java",
            "class A { int abAlpha; int abBeta; void f() { int abLocal = 0; int x = ab; } }\n",
        ),
        (
            "kotlin",
            "file:///comp/A.kt",
            concat!(
                "class A { val abAlpha = 1; val abBeta = 2; ",
                "fun f() { val abLocal = 0; val x = ab } }\n",
            ),
        ),
    ];
    for (language, uri, text) in cases {
        accept_and_compare(language, uri, text).await;
    }
}

async fn accept_and_compare(language: &str, uri: &str, text: &str) {
    let mut wire = Wire::serve(|router| {
        router.request::<Observed, _>(|state, _| {
            let observed = json!({
                "revision": format!("{:?}", salsa::plumbing::current_revision(&state.workspace.db)),
                "writes": state.workspace.db_mutations,
            });
            std::future::ready(Ok(observed))
        });
    });
    wire.initialize_full(json!({})).await;
    open(&mut wire, uri, language, text).await;
    wire.wait_for_usage_collection().await;
    let params = json!({"textDocument": {"uri": uri}, "position": after(text, "= ab")});

    wire.send_request(1, "textDocument/completion", params.clone())
        .await;
    let first = wire.response(1).await;
    let order = labels(&first);
    let place = |order: &[String], label: &str| {
        order
            .iter()
            .position(|l| l == label)
            .unwrap_or_else(|| panic!("{language}: {label} in {order:?}"))
    };
    assert!(
        place(&order, "abAlpha") < place(&order, "abBeta"),
        "{language}: {order:?}"
    );
    let item = |label: &str| {
        first["result"]["items"]
            .as_array()
            .and_then(|items| items.iter().find(|item| item["label"] == label))
            .cloned()
            .unwrap_or_else(|| panic!("{language}: {label}"))
    };
    assert!(
        item("abLocal").get("command").is_none(),
        "{language}: a local has no symbol to remember"
    );
    let beta = item("abBeta");
    let command = beta["command"].clone();
    assert_eq!(command["command"], "vlie.completion.accepted", "{beta}");

    wire.send_request(2, "test/observed", Value::Null).await;
    let before = wire.response(2).await["result"].clone();
    wire.send_request(
        3,
        "workspace/executeCommand",
        json!({"command": command["command"], "arguments": command["arguments"]}),
    )
    .await;
    let accepted = wire.response(3).await;
    assert!(accepted.get("error").is_none(), "{language}: {accepted}");
    wire.send_request(4, "test/observed", Value::Null).await;
    let after_accept = wire.response(4).await["result"].clone();
    assert_eq!(after_accept["revision"], before["revision"], "{language}");
    assert_eq!(after_accept["writes"], before["writes"], "{language}");

    wire.send_request(5, "textDocument/completion", params.clone())
        .await;
    let second = labels(&wire.response(5).await);
    assert!(
        place(&second, "abBeta") < place(&second, "abAlpha"),
        "{language}: {second:?}"
    );

    // Inline completion suggests what completion now ranks first.
    let mut inline_params = params;
    inline_params["context"] = json!({"triggerKind": 1});
    wire.send_request(7, "textDocument/inlineCompletion", inline_params)
        .await;
    let inline = wire.response(7).await;
    let suggested = inline["result"][0]["insertText"].as_str();
    assert_eq!(suggested, Some(second[0].as_str()), "{language}: {inline}");

    wire.send_request(
        6,
        "workspace/executeCommand",
        json!({"command": "vlie.completion.accepted", "arguments": [42]}),
    )
    .await;
    let refused = wire.response(6).await;
    assert_eq!(
        refused["error"]["code"],
        json!(ErrorCode::INVALID_PARAMS.0),
        "{language}"
    );
}

/// REQ-9340: a postfix template's text edit replaces the typed prefix and an
/// additional edit deletes the expression and the dot, and inline completion
/// never suggests one.
#[tokio::test(flavor = "multi_thread")]
async fn a_postfix_template_replaces_the_expression_before_the_dot() {
    let mut wire = Wire::serve(|_| {});
    wire.initialize_full(json!({})).await;
    let text = "fun f(flag: Boolean) {\n    flag.re\n}\n";
    open(&mut wire, "file:///comp/P.kt", "kotlin", text).await;
    wire.wait_for_usage_collection().await;
    let params =
        json!({"textDocument": {"uri": "file:///comp/P.kt"}, "position": after(text, "flag.re")});

    wire.send_request(1, "textDocument/completion", params.clone())
        .await;
    let answer = wire.response(1).await;
    let items = answer["result"]["items"].as_array().expect("an item list");
    let template = items
        .iter()
        .find(|item| item["label"] == "return")
        .unwrap_or_else(|| panic!("no return template: {answer}"));
    assert_eq!(template["kind"], json!(15), "{template}");
    // The text edit stays on the typed prefix, which the filter text
    // matches, and a second edit deletes the expression and its dot.
    assert_eq!(template["filterText"], "return", "{template}");
    let edit = &template["textEdit"];
    assert_eq!(edit["range"]["start"], after(text, "flag."), "{edit}");
    assert_eq!(edit["range"]["end"], after(text, "flag.re"), "{edit}");
    assert!(
        edit["newText"]
            .as_str()
            .is_some_and(|t| t.starts_with("return flag"))
    );
    let removal = &template["additionalTextEdits"];
    assert_eq!(removal.as_array().map(Vec::len), Some(1), "{template}");
    assert_eq!(
        removal[0]["range"]["start"],
        at(text, "flag.re"),
        "{removal}"
    );
    assert_eq!(
        removal[0]["range"]["end"],
        after(text, "flag."),
        "{removal}"
    );
    assert_eq!(removal[0]["newText"], "", "{removal}");

    let mut inline = params;
    inline["context"] = json!({"triggerKind": 1});
    wire.send_request(2, "textDocument/inlineCompletion", inline)
        .await;
    let inline = wire.response(2).await;
    let suggested = inline["result"][0]["insertText"].as_str();
    assert!(suggested.is_none_or(|t| !t.contains("flag")), "{inline}");
}

/// REQ-8774: an override stub's text edit inserts the whole method, its
/// continuation lines adjusted to the line, and a second edit deletes the
/// modifiers it replaces.
#[tokio::test(flavor = "multi_thread")]
async fn an_override_stub_inserts_the_declaration() {
    let mut wire = Wire::serve(|_| {});
    wire.initialize_full(json!({"textDocument": {"completion": {"completionItem": {
        "insertTextModeSupport": {"valueSet": [2]}
    }}}}))
    .await;
    let text = "class A implements Runnable {\n    public ru\n}\n";
    open(&mut wire, "file:///comp/A.java", "java", text).await;
    wire.wait_for_usage_collection().await;
    let pos = after(text, "public ru");
    wire.send_request(
        1,
        "textDocument/completion",
        json!({"textDocument": {"uri": "file:///comp/A.java"}, "position": pos}),
    )
    .await;
    let answer = wire.response(1).await;
    let items = answer["result"]["items"].as_array().expect("an item list");
    let stub = items
        .iter()
        .find(|item| item["label"] == "run")
        .unwrap_or_else(|| panic!("no run stub: {answer}"));
    assert_eq!(stub["insertTextMode"], json!(2), "{stub}");
    assert_eq!(
        stub["textEdit"]["newText"],
        "@Override\npublic void run() {\n    throw new UnsupportedOperationException();\n}",
        "{stub}"
    );
    let removal = &stub["additionalTextEdits"][0];
    assert_eq!(removal["range"]["start"], at(text, "public"), "{stub}");
    assert_eq!(removal["range"]["end"], after(text, "public "), "{stub}");
}

/// REQ-1355: two spellings of one document's URI, `file:///` and
/// `file://localhost/`, name the same document, so the second's
/// completion supersedes the first's.
#[tokio::test(flavor = "multi_thread")]
async fn another_spelling_of_the_uri_supersedes_the_same_document() {
    let (hold, receiver) = CompletionHold::new();
    let hook_hold = Arc::clone(&hold);
    let mut wire = Wire::serve(move |router| install_completion_hold(router, hook_hold));
    wire.initialize_full(json!({})).await;
    let text = "class Alias { int alpha; void f() { int y = al; } }\n";
    open(&mut wire, "file:///comp/Alias.java", "java", text).await;
    wire.wait_for_usage_collection().await;

    let pos = after(text, "= al");
    hold.arm();
    wire.send_request(
        1,
        "textDocument/completion",
        json!({"textDocument": {"uri": "file:///comp/Alias.java"}, "position": pos}),
    )
    .await;
    entered(receiver).await;
    let first_cancel = capture_tracked(&mut wire, 100, "file:///comp/Alias.java", &hold).await;
    assert!(!first_cancel.is_cancelled());
    let respelled = json!({
        "textDocument": {"uri": "file://localhost/comp/Alias.java"},
        "position": after(text, "= al"),
    });
    wire.send_request(2, "textDocument/completion", respelled)
        .await;
    let superseded = wire.response(1).await;
    let code = &superseded["error"]["code"];
    assert_eq!(code, &json!(ErrorCode::REQUEST_CANCELLED.0), "{superseded}");
    assert!(
        first_cancel.is_cancelled(),
        "respelled URI must signal cancellation on worker 1 before releasing hold"
    );
    hold.release();
    let newer = wire.response(2).await;
    assert!(offers(&newer, "alpha"), "{newer}");
}

/// REQ-1355: closing the document ends its completion in flight, which
/// answers `-32800 RequestCancelled` rather than running on, so after
/// the document reopens, a second completion for it starts with
/// nothing earlier left to supersede and answers.
#[tokio::test(flavor = "multi_thread")]
async fn closing_the_document_ends_its_completion_in_flight() {
    let (hold, receiver) = CompletionHold::new();
    let hook_hold = Arc::clone(&hold);
    let mut wire = Wire::serve(move |router| install_completion_hold(router, hook_hold));
    wire.initialize_full(json!({})).await;
    let uri = "file:///comp/Closed.java";
    let text = "class Closed { int alpha; void f() { int y = al; } }\n";
    open(&mut wire, uri, "java", text).await;
    wire.wait_for_usage_collection().await;

    let params = json!({"textDocument": {"uri": uri}, "position": after(text, "= al")});
    hold.arm();
    wire.send_request(1, "textDocument/completion", params)
        .await;
    entered(receiver).await;
    let first_cancel = capture_tracked(&mut wire, 100, uri, &hold).await;
    assert!(!first_cancel.is_cancelled());
    wire.notify(
        "textDocument/didClose",
        json!({"textDocument": {"uri": uri}}),
    )
    .await;
    let closed = wire.response(1).await;
    let code = &closed["error"]["code"];
    assert_eq!(code, &json!(ErrorCode::REQUEST_CANCELLED.0), "{closed}");
    assert!(
        first_cancel.is_cancelled(),
        "didClose must signal cancellation on the in-flight completion worker"
    );
    assert!(
        !is_tracked(&mut wire, 101, uri).await,
        "didClose must remove the tracked completion"
    );
    hold.release();

    open(&mut wire, uri, "java", text).await;
    let completing = json!({"textDocument": {"uri": uri}, "position": after(text, "= al")});
    wire.send_request(2, "textDocument/completion", completing)
        .await;
    let reopened = wire.response(2).await;
    assert!(offers(&reopened, "alpha"), "{reopened}");
    assert!(!is_tracked(&mut wire, 102, uri).await);
}

/// REQ-9818: an edit with no newer completion behind it cancels the
/// tracked completion's run, which runs again on the edited text and
/// answers from it. Having answered, it is tracked no longer, so the next
/// completion supersedes nothing.
#[tokio::test(flavor = "multi_thread")]
async fn an_edit_alone_reruns_the_completion_in_flight() {
    let (hold, receiver) = CompletionHold::new();
    let hook_hold = Arc::clone(&hold);
    let mut wire = Wire::serve(move |router| install_completion_hold(router, hook_hold));
    wire.initialize_full(json!({})).await;
    let uri = "file:///comp/Edit.java";
    let text = "class Edit { int alpha; void f() { int x = al; } }\n";
    open(&mut wire, uri, "java", text).await;
    wire.wait_for_usage_collection().await;
    let params = json!({"textDocument": {"uri": uri}, "position": after(text, "= al")});
    hold.arm();
    wire.send_request(1, "textDocument/completion", params.clone())
        .await;
    entered(receiver).await;
    let first_cancel = capture_tracked(&mut wire, 100, uri, &hold).await;
    assert!(!first_cancel.is_cancelled());
    let edit = json!({
        "textDocument": {"uri": uri, "version": 2},
        "contentChanges": [{"text": text.replace("alpha", "algae")}],
    });
    wire.notify("textDocument/didChange", edit).await;
    let answered = wire.response(1).await;
    assert!(offers(&answered, "algae"), "{answered}");
    assert!(!offers(&answered, "alpha"), "{answered}");
    assert!(
        !first_cancel.is_cancelled(),
        "an edit rerun must not cancel completion 1's handle"
    );
    assert!(
        !is_tracked(&mut wire, 101, uri).await,
        "completed request 1 must be removed from the supersession tracker"
    );
    wire.send_request(2, "textDocument/completion", params)
        .await;
    let next = wire.response(2).await;
    assert!(offers(&next, "algae"), "{next}");
    assert!(
        !first_cancel.is_cancelled(),
        "a subsequent completion must leave the completed request's handle uncancelled"
    );
}

/// REQ-1355: a completion still queued for a busy thread is superseded
/// without one: it answers `-32800 RequestCancelled` while every thread is
/// still busy, and the newer one answers once a thread is free.
#[tokio::test(flavor = "multi_thread")]
async fn a_newer_completion_supersedes_a_queued_one() {
    let scheduler = Scheduler::new(1, 1).unwrap();
    let mut wire = Wire::serve_with_scheduler(scheduler.clone(), |_| {});
    wire.initialize_full(json!({})).await;
    let uri = "file:///comp/Queued.java";
    let text = "class Queued { int alpha; void f() { int y = al; } }\n";
    open(&mut wire, uri, "java", text).await;
    wire.wait_for_usage_collection().await;
    let release = occupy(&scheduler);

    let params = json!({"textDocument": {"uri": uri}, "position": after(text, "= al")});
    for id in [1, 2] {
        wire.send_request(id, "textDocument/completion", params.clone())
            .await;
    }
    let superseded = wire.response(1).await;
    let code = &superseded["error"]["code"];
    assert_eq!(code, &json!(ErrorCode::REQUEST_CANCELLED.0), "{superseded}");
    release.send(()).unwrap();
    let newer = wire.response(2).await;
    assert!(offers(&newer, "alpha"), "{newer}");
}

/// REQ-9818, REQ-9922: a completion that gets its thread only after an edit
/// cancelled its revision answers on the edited text.
#[tokio::test(flavor = "multi_thread")]
async fn a_completion_an_edit_overtakes_answers_on_the_edited_text() {
    let scheduler = Scheduler::new(1, 1).unwrap();
    let busy: Arc<Mutex<Option<mpsc::Sender<()>>>> = Arc::default();
    let release = busy.clone();
    let mut wire = Wire::serve_with_scheduler(scheduler.clone(), move |router| {
        router.state_mut().db = VlieDatabase::with_event_hook(move |event| {
            if matches!(event.kind, EventKind::DidSetCancellationFlag)
                && let Some(tx) = release.lock().take()
            {
                let _ = tx.send(());
            }
        });
    });
    wire.initialize_full(json!({})).await;
    let uri = "file:///comp/Overtaken.java";
    let text = "class Overtaken { int alpha; void f() { int x = al; } }\n";
    open(&mut wire, uri, "java", text).await;
    wire.wait_for_usage_collection().await;
    *busy.lock() = Some(occupy(&scheduler));

    let params = json!({"textDocument": {"uri": uri}, "position": after(text, "= al")});
    wire.send_request(1, "textDocument/completion", params)
        .await;
    let edit = json!({
        "textDocument": {"uri": uri, "version": 2},
        "contentChanges": [{"text": text.replace("alpha", "algae")}],
    });
    wire.notify("textDocument/didChange", edit).await;
    let answered = wire.response(1).await;
    assert!(offers(&answered, "algae"), "{answered}");
    assert!(!offers(&answered, "alpha"), "{answered}");
}

#[tokio::test]
async fn snippet_capability_member_imports_and_item_limit_shape_completion_lists() {
    use async_lsp::AnyRequest;
    use gen_lsp_types::{DidOpenTextDocumentParams, LanguageKind, TextDocumentItem};
    use std::fmt::Write as _;
    use tower::Service as _;

    async fn ask(router: &mut Router<ServerState>, uri: &str, pos: Value, dot: bool) -> Value {
        let mut params = json!({"textDocument": {"uri": uri}, "position": pos});
        if dot {
            params["context"] = json!({"triggerKind": 2, "triggerCharacter": "."});
        }
        let body = json!({"id": 1, "method": "textDocument/completion", "params": params});
        let req: AnyRequest = serde_json::from_value(body).unwrap();
        std::future::poll_fn(|cx| router.poll_ready(cx))
            .await
            .unwrap();
        router.call(req).await.unwrap()
    }
    fn open_buf(router: &mut Router<ServerState>, uri: gen_lsp_types::Uri, kt: bool, text: &str) {
        let lang = if kt {
            LanguageKind::Custom("kotlin".into())
        } else {
            LanguageKind::Java
        };
        let item = TextDocumentItem {
            uri,
            language_id: lang,
            version: 1,
            text: text.to_owned(),
        };
        router.state_mut().did_open(DidOpenTextDocumentParams {
            text_document: item,
        });
    }

    let root = std::path::Path::new("/virtual/completion-list");
    let app = root.join("app");
    let remote_java = concat!(
        "package pkg;\npublic class RemoteBox {\n",
        "    public int count;\n    public void step(int n) {}\n}\n",
    );
    let remote_kt =
        "package pkg\nclass KtRemote {\n    val total = 1\n    fun bump(n: Int) {}\n}\n";

    for snippets in [false, true] {
        let client = vlie_lsp_tests::state::closed_client();
        client.filter().set_client(json!({
            "textDocument": {"completion": {"completionItem": {"snippetSupport": snippets}}}
        }));
        let mut router = vlie_lsp::router(client);
        vlie_lsp_tests::state::seed_in_memory_workspace(
            router.state_mut(),
            root,
            &[
                ("pkg/RemoteBox.java", remote_java),
                ("pkg/KtRemote.kt", remote_kt),
            ],
            vlie_salsa::AvailabilityLevel::FullSemantic,
        );

        let java_src = concat!(
            "package app;\nimport pkg.;\n",
            "class Use {\n    void call(pkg.RemoteBox box) { box.; RemoteBo }\n}\n",
        );
        let java_uri = vlie_lsp::uri::from_path(&app.join("Use.java"));
        open_buf(&mut router, java_uri.clone(), false, java_src);

        let members = ask(&mut router, &java_uri.0, after(java_src, "box."), true).await;
        assert_eq!(members["isIncomplete"], json!(false));
        let step = members["items"]
            .as_array()
            .and_then(|items| items.iter().find(|i| i["label"] == "step"))
            .unwrap();
        let expected_fmt = if snippets { json!(2) } else { json!(1) };
        assert_eq!(step["insertTextFormat"], expected_fmt, "{step}");
        assert_eq!(
            step["textEdit"]["newText"].as_str().unwrap().contains('$'),
            snippets,
        );

        let imports = ask(
            &mut router,
            &java_uri.0,
            after(java_src, "import pkg."),
            true,
        )
        .await;
        assert!(
            imports["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["label"] == "RemoteBox")
        );

        let auto_src = "package app;\nclass AutoUse {\n    void call() { RemoteBo }\n}\n";
        let auto_uri = vlie_lsp::uri::from_path(&app.join("AutoUse.java"));
        open_buf(&mut router, auto_uri.clone(), false, auto_src);
        let auto_import = ask(&mut router, &auto_uri.0, after(auto_src, "RemoteBo"), false).await;
        let remote_item = auto_import["items"]
            .as_array()
            .and_then(|items| items.iter().find(|i| i["label"] == "RemoteBox"))
            .unwrap();
        assert!(remote_item["additionalTextEdits"].as_array().is_some());

        let kt_src = "package app\nimport pkg.\nfun call(r: pkg.KtRemote) { r.\n    KtRemo }\n";
        let kt_uri = vlie_lsp::uri::from_path(&app.join("Use.kt"));
        open_buf(&mut router, kt_uri.clone(), true, kt_src);
        let kt_members = ask(&mut router, &kt_uri.0, after(kt_src, "r."), true).await;
        let bump = kt_members["items"]
            .as_array()
            .and_then(|items| items.iter().find(|i| i["label"] == "bump"))
            .unwrap();
        assert_eq!(bump["insertTextFormat"], expected_fmt, "{bump}");

        if !snippets {
            let mut many = String::from("class Crowd {\n");
            for idx in 0..110 {
                let _ = writeln!(many, "    int m{idx:03} = {idx};");
            }
            many.push_str("    void f() { this.m }\n}\n");
            let crowd_uri = vlie_lsp::uri::from_path(&app.join("Crowd.java"));
            open_buf(&mut router, crowd_uri.clone(), false, &many);
            let capped = ask(&mut router, &crowd_uri.0, after(&many, "this.m"), false).await;
            assert_eq!(capped["isIncomplete"], json!(true), "{capped}");
            assert_eq!(capped["items"].as_array().map(Vec::len), Some(100));
        }
    }
}
