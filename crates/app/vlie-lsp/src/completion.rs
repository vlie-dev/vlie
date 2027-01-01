// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Completion, adapted from `vlie-ide-completion` (SPC-0300).
//!
//! Each item replaces the typed prefix through a text edit and carries its
//! import as an additional edit. A postfix template also deletes the
//! expression before its dot through an additional edit, so its text edit
//! stays on the cursor's line and matches its filter text. Its
//! [`ResolveData`](crate::resolve::ResolveData) names the symbol it
//! inserts, or a local's declaration in the same text, so
//! `completionItem/resolve` fills the documentation lazily, in the
//! requesting document's language.
//!
//! A newer completion request for a document supersedes the one in flight
//! for it (REQ-1355), through the executor's `Superseding` tracker that
//! `ServerState::completions` holds.
//!
//! Inline completion offers the first-ranked candidate as inline text
//! (REQ-9836), through `vlie_ide_completion::inline_suggestion` on the same boosted list.

use gen_lsp_types::Range;

use crate::router::Router;
use crate::server::ServerState;

mod inline;
mod list;
mod resolve;

/// LSP text edits can touch at either end, but they cannot overlap or
/// insert two strings at the same position. Normalize ranges returned by
/// the client before checking either case.
fn overlaps(a: Range, b: Range) -> bool {
    let a = Range::new(a.start.min(a.end), a.start.max(a.end));
    let b = Range::new(b.start.min(b.end), b.start.max(b.end));
    a == b || (a.start < b.end && b.start < a.end)
}

/// Register the completion handlers.
pub fn register(router: &mut Router<ServerState>) {
    inline::register(router);
    list::register(router);
    resolve::register(router);
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use async_lsp::ErrorCode;
    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
    use parking_lot::Mutex;
    use salsa::Database;
    use serde_json::{Value, json};
    use tokio::sync::oneshot;

    use crate::cancellation::SERVER_CANCELLED;
    use vlie_lsp_scheduling::superseding::CancelHandle;
    use crate::router::Router;
    use crate::server::ServerState;
    use crate::wire_tests::Wire;

    #[test]
    fn overlapping_completion_edits_normalize_reversed_endpoints() {
        let at = |character| gen_lsp_types::Position::new(0, character);
        let forward = gen_lsp_types::Range::new(at(1), at(3));
        let reversed = gen_lsp_types::Range::new(at(3), at(1));
        let interior = gen_lsp_types::Range::new(at(2), at(2));
        let boundary = gen_lsp_types::Range::new(at(1), at(1));
        assert!(super::overlaps(reversed, interior));
        assert!(super::overlaps(interior, reversed));
        assert!(super::overlaps(reversed, forward));
        assert!(!super::overlaps(reversed, boundary));
        assert!(super::overlaps(boundary, boundary));
    }

    /// How long a test waits for the held completion to reach its thread.
    const ENTERED_WITHIN: Duration = Duration::from_secs(10);

    /// How long the held completion holds its thread at most, so a broken
    /// supersede fails the test instead of hanging it.
    const HELD_AT_MOST: Duration = Duration::from_secs(30);

    /// How many documents have a completion in flight.
    enum InFlight {}

    impl Request for InFlight {
        type Params = Value;
        type Result = usize;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/inFlight");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    /// Hold the next real completion on this server until it sees cancellation.
    fn register_held(router: &mut Router<ServerState>, entered: oneshot::Sender<CancelHandle>) {
        router.state_mut().completions.hold_next = Some(entered);
        router.request::<InFlight, _>(|state, _| {
            std::future::ready(Ok(state.completions.in_flight()))
        });
    }

    pub(super) fn hold_first_run(
        entered: &Mutex<Option<oneshot::Sender<CancelHandle>>>,
        db: &vlie_salsa::VlieDatabase,
        cancel: &CancelHandle,
    ) {
        // Only take the sender once. Release the lock before Salsa can unwind.
        let sender = entered.lock().take();
        let Some(sender) = sender else { return };
        let _ = sender.send(cancel.clone());
        let deadline = Instant::now() + HELD_AT_MOST;
        while !cancel.is_cancelled() && Instant::now() < deadline {
            db.unwind_if_revision_cancelled();
            std::thread::sleep(Duration::from_millis(1));
        }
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

    async fn entered(receiver: oneshot::Receiver<CancelHandle>) -> CancelHandle {
        tokio::time::timeout(ENTERED_WITHIN, receiver)
            .await
            .expect("the held completion reaches its thread")
            .expect("the held completion signals once")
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
    /// itself, and leaves nothing tracked. Java and Kotlin alike.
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
            let (sender, receiver) = oneshot::channel();
            let mut wire = Wire::serve(move |router| register_held(router, sender));
            wire.initialize_full(json!({"textDocument": {"diagnostic": {}}}))
                .await;
            open(&mut wire, uri_a, language, text_a).await;
            open(&mut wire, uri_b, language, text_b).await;
            wire.wait_for_usage_collection().await;

            let completing_a =
                json!({"textDocument": {"uri": uri_a}, "position": after(text_a, "= al")});
            wire.send_request(1, "textDocument/completion", completing_a.clone())
                .await;
            let held = entered(receiver).await;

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
            assert!(
                !held.is_cancelled(),
                "{language}: other requests left it alone"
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
                held.is_cancelled(),
                "{language}: its worker was told to stop"
            );
            let newer = wire.response(6).await;
            assert!(offers(&newer, "alpha"), "{language}: {newer}");

            wire.send_request(7, "test/inFlight", Value::Null).await;
            let tracked = wire.response(7).await;
            assert_eq!(tracked["result"], json!(0), "{language}: {tracked}");
        }
    }

    /// The database's revision and write count, and the recency size.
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
                "class A { val abAlpha = 1; val abBeta = 2; fun f() { val abLocal = 0; val x = ab } }\n",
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
                    "remembered": state.recency.remembered_count(),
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
        assert_eq!(after_accept["remembered"], json!(1), "{language}");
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
        let params = json!({"textDocument": {"uri": "file:///comp/P.kt"}, "position": after(text, "flag.re")});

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
        wire.send_request(
            1,
            "textDocument/completion",
            json!({"textDocument": {"uri": "file:///comp/A.java"}, "position": after(text, "public ru")}),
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
        let (sender, receiver) = oneshot::channel();
        let mut wire = Wire::serve(move |router| register_held(router, sender));
        wire.initialize_full(json!({})).await;
        let text = "class Alias { int alpha; void f() { int y = al; } }\n";
        open(&mut wire, "file:///comp/Alias.java", "java", text).await;
        wire.wait_for_usage_collection().await;

        wire.send_request(
            1,
            "textDocument/completion",
            json!({"textDocument": {"uri": "file:///comp/Alias.java"}, "position": after(text, "= al")}),
        )
        .await;
        entered(receiver).await;
        let respelled = json!({
            "textDocument": {"uri": "file://localhost/comp/Alias.java"},
            "position": after(text, "= al"),
        });
        wire.send_request(2, "textDocument/completion", respelled)
            .await;
        let superseded = wire.response(1).await;
        let code = &superseded["error"]["code"];
        assert_eq!(code, &json!(ErrorCode::REQUEST_CANCELLED.0), "{superseded}");
        let newer = wire.response(2).await;
        assert!(offers(&newer, "alpha"), "{newer}");
    }

    /// REQ-1355: closing the document ends its completion in flight, which
    /// answers `-32800 RequestCancelled` rather than running on, so after
    /// the document reopens, a second completion for it starts with
    /// nothing earlier left to supersede and answers.
    #[tokio::test(flavor = "multi_thread")]
    async fn closing_the_document_ends_its_completion_in_flight() {
        let (sender, receiver) = oneshot::channel();
        let mut wire = Wire::serve(move |router| register_held(router, sender));
        wire.initialize_full(json!({})).await;
        let uri = "file:///comp/Closed.java";
        let text = "class Closed { int alpha; void f() { int y = al; } }\n";
        open(&mut wire, uri, "java", text).await;
        wire.wait_for_usage_collection().await;

        let params = json!({"textDocument": {"uri": uri}, "position": after(text, "= al")});
        wire.send_request(1, "textDocument/completion", params)
            .await;
        let held = entered(receiver).await;
        wire.notify(
            "textDocument/didClose",
            json!({"textDocument": {"uri": uri}}),
        )
        .await;
        let closed = wire.response(1).await;
        let code = &closed["error"]["code"];
        assert_eq!(code, &json!(ErrorCode::REQUEST_CANCELLED.0), "{closed}");
        assert!(held.is_cancelled());

        open(&mut wire, uri, "java", text).await;
        let completing = json!({"textDocument": {"uri": uri}, "position": after(text, "= al")});
        wire.send_request(2, "textDocument/completion", completing)
            .await;
        let reopened = wire.response(2).await;
        assert!(offers(&reopened, "alpha"), "{reopened}");
        wire.send_request(3, "test/inFlight", Value::Null).await;
        let tracked = wire.response(3).await;
        assert_eq!(tracked["result"], json!(0), "{tracked}");
    }

    /// REQ-9818: an edit with no newer completion behind it cancels the
    /// tracked completion's run, which runs again on the edited text and
    /// answers from it.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_edit_alone_reruns_the_completion_in_flight() {
        let (sender, receiver) = oneshot::channel();
        let mut wire = Wire::serve(move |router| register_held(router, sender));
        wire.initialize_full(json!({})).await;
        let uri = "file:///comp/Edit.java";
        let text = "class Edit { int alpha; void f() { int x = al; } }\n";
        open(&mut wire, uri, "java", text).await;
        wire.wait_for_usage_collection().await;
        let params = json!({"textDocument": {"uri": uri}, "position": after(text, "= al")});
        wire.send_request(1, "textDocument/completion", params)
            .await;
        let held = entered(receiver).await;
        let edit = json!({
            "textDocument": {"uri": uri, "version": 2},
            "contentChanges": [{"text": text.replace("alpha", "algae")}],
        });
        wire.notify("textDocument/didChange", edit).await;
        let answered = wire.response(1).await;
        assert!(offers(&answered, "algae"), "{answered}");
        assert!(!offers(&answered, "alpha"), "{answered}");
        assert!(!held.is_cancelled(), "an edit is no supersede");
    }
}
