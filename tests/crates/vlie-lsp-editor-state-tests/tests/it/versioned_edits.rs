// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whole-document edits of open buffers, each bound to the version the
//! editor reported (REQ-0650).

use std::error::Error as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::time::Instant;
use vlie_lsp_editor_state::overlays::Overlays;
use vlie_lsp_editor_state::versioned_edits::{ApplyFailure, OpenBuffer};
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_lsp_protocol::position::Encoding;
use vlie_test_mocks::lsp::Wire;

use crate::support::document;

/// How long an editor may take to answer an edit.
const ANSWER_BOUND: Duration = Duration::from_secs(5);

fn capabilities() -> Value {
    json!({"workspace": {
        "applyEdit": true,
        "workspaceEdit": {"documentChanges": true},
    }})
}

/// As [`capabilities`], for a client that stops at the first change that
/// fails and keeps those before it.
fn aborting() -> Value {
    json!({"workspace": {
        "applyEdit": true,
        "workspaceEdit": {"documentChanges": true, "failureHandling": "abort"},
    }})
}

fn connect(capabilities: Value) -> (Client, Wire) {
    let (client, wire) = Wire::capture();
    client.filter().set_client(capabilities);
    (client, wire)
}

/// What `owner` holds open at `name`.
fn capture(overlays: &Overlays, owner: u64, name: &str, client: &Client) -> OpenBuffer {
    let path = PathBuf::from(name);
    let (_, _, buffer) = overlays
        .documents()
        .find(|(held_by, held, _)| (*held_by, *held) == (owner, path.as_path()))
        .unwrap();
    OpenBuffer::capture(
        owner,
        path,
        buffer,
        format!("editor {owner}"),
        client.clone(),
    )
}

fn open(overlays: &mut Overlays, owner: u64, name: &str, text: &str, version: i32) {
    let path = PathBuf::from(name);
    let coordinates = document(&path, version, Encoding::Utf16);
    overlays.set(owner, path, Arc::from(text), coordinates);
}

/// An open buffer of editor 1 with `text`, whose positions are `encoding`'s.
fn buffer(client: &Client, name: &str, text: &str, encoding: Encoding) -> OpenBuffer {
    let mut overlays = Overlays::default();
    let path = PathBuf::from(name);
    let coordinates = document(&path, 3, encoding);
    overlays.set(1, path, Arc::from(text), coordinates);
    capture(&overlays, 1, name, client)
}

/// Replace the text of two documents, and answer the request with `answer`,
/// a `result` or an `error`.
async fn answered(capabilities: Value, answer: Value) -> Result<(), ApplyFailure> {
    let (client, mut wire) = connect(capabilities);
    let edits = ["/w/A.java", "/w/B.java"]
        .map(|name| (buffer(&client, name, "old", Encoding::Utf16), "new".into()));
    let (applied, ()) = tokio::join!(OpenBuffer::apply(&edits), async {
        let mut reply = answer;
        let request = wire.next().await;
        reply["jsonrpc"] = json!("2.0");
        reply["id"] = request["id"].clone();
        wire.send(reply).await;
    });
    applied
}

/// The error of the connection under a failure to send or to hear back.
fn transport_error(failure: &ApplyFailure) -> Option<&async_lsp::Error> {
    failure.source()?.source()?.downcast_ref()
}

#[test]
fn a_capture_is_what_one_connection_holds_open() {
    let (client, _) = disconnected();
    let mut overlays = Overlays::default();
    open(&mut overlays, 1, "/w/A.java", "one", 4);
    open(&mut overlays, 2, "/w/A.java", "two", 9);
    for (owner, text, version) in [(1, "one", 4), (2, "two", 9)] {
        let held = capture(&overlays, owner, "/w/A.java", &client);
        assert_eq!(held.owner, owner);
        assert_eq!((&*held.text, held.version), (text, version));
        assert_eq!(held.path, PathBuf::from("/w/A.java"));
        assert_eq!(held.session, format!("editor {owner}"));
    }
}

/// A client with no connection behind it, as after the editor left.
fn disconnected() -> (Client, Arc<CapabilityFilter>) {
    let filter = Arc::new(CapabilityFilter::new());
    filter.set_client(capabilities());
    (Client::closed(Arc::clone(&filter)), filter)
}

/// A transaction commits only over the buffers it read. Any change since, by
/// its version, its text or an edit that restored both, is another revision.
#[test]
fn a_changed_or_reopened_buffer_is_another_revision() {
    let (client, _) = disconnected();
    let name = "/w/A.java";
    let mut overlays = Overlays::default();
    open(&mut overlays, 1, name, "text", 1);
    let before = capture(&overlays, 1, name, &client);
    open(&mut overlays, 2, name, "text", 1);
    open(&mut overlays, 1, "/w/B.java", "text", 1);
    let now = |overlays: &Overlays, owner, name| {
        before.same_revision(&capture(overlays, owner, name, &client))
    };
    assert!(now(&overlays, 1, name), "only other buffers changed");
    assert!(!now(&overlays, 2, name), "another connection");
    assert!(!now(&overlays, 1, "/w/B.java"), "another file");
    open(&mut overlays, 1, name, "text", 2);
    assert!(!now(&overlays, 1, name), "a new version");
    open(&mut overlays, 1, name, "text", 1);
    assert!(!now(&overlays, 1, name), "an edit that restored the text");
    overlays.remove(1, &before.path);
    open(&mut overlays, 1, name, "text", 1);
    assert!(!now(&overlays, 1, name), "closed and opened again");
}

/// The edit names a version, so the client must take `documentChanges`.
#[test]
fn a_versioned_edit_needs_both_capabilities() {
    for (workspace, supported) in [
        (json!({}), false),
        (json!({"applyEdit": true}), false),
        (json!({"workspaceEdit": {"documentChanges": true}}), false),
        (
            json!({"applyEdit": true, "workspaceEdit": {"documentChanges": false}}),
            false,
        ),
        (
            json!({"applyEdit": false, "workspaceEdit": {"documentChanges": true}}),
            false,
        ),
        (
            json!({"applyEdit": true, "workspaceEdit": {"documentChanges": true}}),
            true,
        ),
    ] {
        let filter = Arc::new(CapabilityFilter::new());
        let case = workspace.to_string();
        filter.set_client(json!({"workspace": workspace}));
        let buffer = buffer(&Client::closed(filter), "/w/A.java", "", Encoding::Utf16);
        assert_eq!(buffer.supports_versioned_edit(), supported, "{case}");
    }
}

#[tokio::test(start_paused = true)]
async fn nothing_to_edit_succeeds_without_a_request() {
    let started = Instant::now();
    assert!(OpenBuffer::apply(&[]).await.is_ok());
    assert_eq!(started.elapsed(), Duration::ZERO);
}

/// One request carries every document, each replaced from its start to its
/// end in the encoding its editor counts positions in.
#[tokio::test]
async fn one_request_replaces_each_whole_document_at_its_version() {
    let text = "a\n\u{1f600}b";
    for (encoding, character) in [
        (Encoding::Utf8, 5),
        (Encoding::Utf16, 3),
        (Encoding::Utf32, 2),
    ] {
        let (client, mut wire) = connect(capabilities());
        let edits = [
            (
                buffer(&client, "/w/A.java", text, encoding),
                "\u{1f600}new".to_owned(),
            ),
            (
                buffer(&client, "/w/B.java", "", encoding),
                "filled".to_owned(),
            ),
            (
                buffer(&client, "/w/C.java", "line\n", encoding),
                String::new(),
            ),
        ];
        let (applied, request) = tokio::join!(OpenBuffer::apply(&edits), async {
            let request = wire.next().await;
            wire.send(json!({
                "jsonrpc": "2.0",
                "id": request["id"],
                "result": {"applied": true},
            }))
            .await;
            request
        });
        assert!(applied.is_ok(), "{encoding:?}");
        assert_eq!(request["method"], "workspace/applyEdit", "{encoding:?}");
        let change = |uri: &str, line: u32, character: u32, new: &str| {
            json!({
                "textDocument": {"uri": uri, "version": 3},
                "edits": [{
                    "range": {
                        "start": {"line": 0, "character": 0},
                        "end": {"line": line, "character": character},
                    },
                    "newText": new,
                }],
            })
        };
        assert_eq!(
            request["params"]["edit"],
            json!({"documentChanges": [
                change("file:///w/A.java", 1, character, "\u{1f600}new"),
                change("file:///w/B.java", 0, 0, "filled"),
                change("file:///w/C.java", 1, 0, ""),
            ]}),
            "{encoding:?}"
        );
    }
}

/// An edit that one client can't take, or that reaches into another editor's
/// buffer, is refused as a whole before anything is sent.
#[tokio::test(start_paused = true)]
async fn an_edit_outside_one_capable_connection_is_not_sent() {
    let (client, mut wire) = connect(capabilities());
    let plain = Client::closed(Arc::new(CapabilityFilter::new()));
    let own = || buffer(&client, "/w/A.java", "old", Encoding::Utf16);
    let mut foreign = buffer(&client, "/w/B.java", "old", Encoding::Utf16);
    foreign.owner = 2;
    let incapable = || buffer(&plain, "/w/B.java", "old", Encoding::Utf16);
    for (case, buffers) in [
        ("another owner", vec![own(), foreign]),
        ("only incapable", vec![incapable()]),
        ("a later incapable", vec![own(), incapable()]),
    ] {
        let edits: Vec<_> = buffers
            .into_iter()
            .map(|buffer| (buffer, "new".to_owned()))
            .collect();
        let started = Instant::now();
        let failure = OpenBuffer::apply(&edits).await.unwrap_err();
        assert_eq!(started.elapsed(), Duration::ZERO, "{case}");
        assert_eq!(failure.applied_prefix, 0, "{case}");
        assert!(transport_error(&failure).is_none(), "{case}");
        assert!(failure.to_string().starts_with("editor 1: "), "{case}");
    }
    vlie_lsp_protocol::window_log::log_warning(&client, "end");
    assert_eq!(wire.next().await["method"], "window/logMessage");
}

/// LSP 3.18, `ApplyWorkspaceEditResult`: `failedChange` is the index of the
/// change that failed, which an aborting client applied those before of.
/// Another client may not say what it kept.
#[tokio::test]
async fn a_rejection_counts_the_changes_an_aborting_client_kept() {
    let rejection = |failed: Value| {
        json!({"result": {
            "applied": false,
            "failureReason": "stale version",
            "failedChange": failed,
        }})
    };
    for (client, failed, kept) in [
        (aborting(), json!(0), 0),
        (aborting(), json!(1), 1),
        (aborting(), json!(2), 2),
        (aborting(), json!(3), 2),
        (capabilities(), json!(1), 0),
        (capabilities(), Value::Null, 0),
    ] {
        let case = format!("{client} failed at {failed}");
        let failure = answered(client, rejection(failed)).await.unwrap_err();
        assert_eq!(failure.applied_prefix, kept, "{case}");
        let message = failure.to_string();
        assert!(message.starts_with("editor 1: "), "{case}: {message}");
        assert!(message.contains("stale version"), "{case}: {message}");
        assert!(transport_error(&failure).is_none(), "{case}");
    }
    // An aborting client that doesn't tell where it stopped may have kept
    // some changes, which the message must not pass over.
    let told = answered(aborting(), rejection(json!(0))).await.unwrap_err();
    let silent = answered(aborting(), rejection(Value::Null))
        .await
        .unwrap_err();
    assert_eq!(silent.applied_prefix, 0);
    assert!(silent.to_string().contains("stale version"), "{silent}");
    assert_ne!(silent.to_string(), told.to_string());
}

#[tokio::test]
async fn a_rejection_without_a_reason_is_still_a_rejection() {
    let failure = answered(capabilities(), json!({"result": {"applied": false}}))
        .await
        .unwrap_err();
    assert_eq!(failure.applied_prefix, 0);
    assert!(transport_error(&failure).is_none());
}

/// An error, or a result that isn't one, doesn't tell whether the edit
/// landed.
#[tokio::test]
async fn an_answer_that_is_no_result_leaves_the_edit_unconfirmed() {
    let error = json!({"error": {"code": -32603, "message": "extension failed"}});
    let failure = answered(aborting(), error).await.unwrap_err();
    let Some(async_lsp::Error::Response(response)) = transport_error(&failure) else {
        panic!("{failure:?}");
    };
    assert_eq!(response.code, async_lsp::ErrorCode::INTERNAL_ERROR);
    assert_eq!(failure.applied_prefix, 0);

    let failure = answered(aborting(), json!({"result": null}))
        .await
        .unwrap_err();
    assert!(transport_error(&failure).is_some(), "{failure:?}");
}

#[tokio::test(start_paused = true)]
async fn an_editor_that_left_before_the_edit_fails_it_at_once() {
    let (client, _) = disconnected();
    let edits = [(
        buffer(&client, "/w/A.java", "old", Encoding::Utf16),
        "new".to_owned(),
    )];
    let started = Instant::now();
    let failure = OpenBuffer::apply(&edits).await.unwrap_err();
    assert_eq!(started.elapsed(), Duration::ZERO);
    assert!(
        matches!(
            transport_error(&failure),
            Some(async_lsp::Error::ServiceStopped)
        ),
        "{failure:?}"
    );
}

/// The commit doesn't wait out its bound for an editor that is gone.
#[tokio::test(start_paused = true)]
async fn an_editor_that_leaves_with_the_edit_fails_it_at_once() {
    let (client, mut wire) = connect(capabilities());
    let edits = [(
        buffer(&client, "/w/A.java", "old", Encoding::Utf16),
        "new".to_owned(),
    )];
    let started = Instant::now();
    let (applied, ()) = tokio::join!(OpenBuffer::apply(&edits), async {
        wire.next().await;
        drop(wire);
    });
    let failure = applied.unwrap_err();
    assert!(started.elapsed() < ANSWER_BOUND, "{:?}", started.elapsed());
    assert!(transport_error(&failure).is_some(), "{failure:?}");
}

/// An answer at the last moment counts, and one that comes later reaches
/// nobody.
#[tokio::test(start_paused = true)]
async fn an_editor_has_five_seconds_to_answer() {
    let moment = Duration::from_millis(10);
    for (delay, in_time) in [
        (ANSWER_BOUND - moment, true),
        (ANSWER_BOUND + moment, false),
    ] {
        let (client, mut wire) = connect(capabilities());
        let edits = [(
            buffer(&client, "/w/A.java", "old", Encoding::Utf16),
            "new".to_owned(),
        )];
        let started = Instant::now();
        let apply = async {
            let applied = OpenBuffer::apply(&edits).await;
            (applied, started.elapsed())
        };
        let ((applied, elapsed), ()) = tokio::join!(apply, async {
            let request = wire.next().await;
            tokio::time::sleep(delay).await;
            wire.send(json!({
                "jsonrpc": "2.0",
                "id": request["id"],
                "result": {"applied": true},
            }))
            .await;
        });
        assert_eq!(applied.is_ok(), in_time, "after {delay:?}");
        if let Err(failure) = applied {
            assert!(elapsed >= ANSWER_BOUND && elapsed < delay, "{elapsed:?}");
            assert!(transport_error(&failure).is_none(), "{failure:?}");
        }
    }
}
