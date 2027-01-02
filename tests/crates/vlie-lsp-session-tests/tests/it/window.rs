// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use gen_lsp_types::{LspNotificationMethod, MessageDirection, Notification, ProgressToken};
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use vlie_lsp_delivery::window::{Progress, ProgressReady, Window, prompt_sync, start_progress};
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::sync::FirstSyncAccepted;
use vlie_lsp_session::window::{
    SyncAccepted, Trace, ask_to_first_sync, clear_condition, log_debug, log_error, log_info,
    log_warning, show_error, show_once, show_warning, trace,
};

use crate::support::wire::{ServeWire as _, Wire};

/// A window whose client reports progress, and the work it starts.
fn reporting() -> (Window, Client, Wire, UnboundedReceiver<ProgressReady<()>>) {
    let (sender, ready) = unbounded_channel();
    let mut router = async_lsp::router::Router::new(sender);
    router.event::<ProgressReady<()>>(|sender, event| {
        let _ = sender.send(event);
        ControlFlow::Continue(())
    });
    let (client, wire) = Wire::capture_with(router);
    let mut window = Window::default();
    window.configure(None, false, true);
    (window, client, wire, ready)
}

/// A progress the client created, and its token.
async fn created(
    window: &mut Window,
    client: &Client,
    wire: &mut Wire,
    ready: &mut UnboundedReceiver<ProgressReady<()>>,
) -> (Progress, String) {
    start_progress(window, client, "Indexing", ());
    let request = wire
        .until(|message| message["method"] == "window/workDoneProgress/create")
        .await;
    wire.send(json!({"jsonrpc": "2.0", "id": request["id"], "result": null}))
        .await;
    let token = request["params"]["token"].as_str().unwrap().to_owned();
    (ready.recv().await.unwrap().progress, token)
}

#[tokio::test]
async fn completed_and_abandoned_progress_release_their_flags() {
    let set = |flag: &AtomicBool| flag.load(Ordering::SeqCst);
    let (mut window, client, mut wire, mut ready) = reporting();
    for _ in 0..100 {
        let (progress, token) = created(&mut window, &client, &mut wire, &mut ready).await;
        let worker = progress.clone();
        progress.end("Done");
        window.cancel_token(&ProgressToken::String(token));
        assert!(!set(&worker.cancel_flag()));
    }
    let (silent, _) = created(&mut window, &client, &mut wire, &mut ready).await;
    window.cancel_progress();
    assert!(silent.is_cancelled());
    let flag = silent.cancel_flag();
    flag.store(false, Ordering::SeqCst);
    drop(silent);
    window.cancel_progress();
    assert!(!set(&flag));
}

#[tokio::test]
async fn a_finished_progress_cannot_report_from_a_stale_worker() {
    let (mut window, client, mut wire, mut ready) = reporting();
    let (progress, name) = created(&mut window, &client, &mut wire, &mut ready).await;
    let worker = progress.clone();
    worker.report("Scanning", Some(10));
    progress.end("Superseded");
    worker.report("Stale", Some(20));
    worker.end("Stale end");
    log_info(&client, "barrier");
    wire.until(|message| message["params"]["message"] == "barrier")
        .await;
    let kinds: Vec<_> = wire
        .seen()
        .iter()
        .filter(|message| message["method"] == "$/progress" && message["params"]["token"] == name)
        .map(|message| message["params"]["value"]["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["begin", "report", "end"]);
}

#[tokio::test]
async fn set_trace_notification_controls_trace_output_and_lazy_verbose_evaluation() {
    enum EmitTrace {}
    impl Notification for EmitTrace {
        type Params = Value;
        const METHOD: LspNotificationMethod<'static> =
            LspNotificationMethod::Custom("test/emitTrace");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    let evaluated = Arc::new(AtomicUsize::new(0));
    let count = evaluated.clone();
    let mut wire = Wire::serve(move |router| {
        router.notification::<EmitTrace>(move |state, params| {
            let tag = params["tag"].as_str().unwrap_or("step").to_owned();
            let detail_tag = tag.clone();
            let counter = count.clone();
            trace(state, tag.clone(), move || {
                counter.fetch_add(1, Ordering::AcqRel);
                format!("detail:{detail_tag}")
            });
            log_debug(state, format!("debug:{tag}"));
            log_info(&state.client, format!("barrier:{tag}"));
            ControlFlow::Continue(())
        });
    });

    wire.initialize_with(json!({
        "processId": null,
        "capabilities": {},
        "trace": "off",
    }))
    .await;

    // Trace::Off suppresses `$/logTrace` and `MessageType::Debug` without evaluating `verbose`.
    wire.notify("test/emitTrace", json!({"tag": "off-1"})).await;
    wire.until(|m| m["params"]["message"] == "barrier:off-1")
        .await;
    assert_eq!(evaluated.load(Ordering::Acquire), 0);
    assert!(!wire.seen().iter().any(|m| m["method"] == "$/logTrace"));
    assert!(
        !wire
            .seen()
            .iter()
            .any(|m| m["method"] == "window/logMessage" && m["params"]["type"] == 5)
    );
    wire.forget_seen();

    // `$/setTrace` -> `Messages` sends `$/logTrace` without `verbose` and skips the closure.
    wire.notify("$/setTrace", json!({"value": "messages"}))
        .await;
    wire.notify("test/emitTrace", json!({"tag": "msg-1"})).await;
    let msg_trace = wire
        .until(|m| m["method"] == "$/logTrace" && m["params"]["message"] == "msg-1")
        .await;
    assert!(msg_trace["params"]["verbose"].is_null());
    let debug_msg = wire
        .until(|m| m["method"] == "window/logMessage" && m["params"]["message"] == "debug:msg-1")
        .await;
    assert_eq!(debug_msg["params"]["type"], 5);
    wire.until(|m| m["params"]["message"] == "barrier:msg-1")
        .await;
    assert_eq!(
        evaluated.load(Ordering::Acquire),
        0,
        "Messages trace level must not evaluate the lazy verbose closure"
    );
    wire.forget_seen();

    // `$/setTrace` -> `Verbose` evaluates the closure once and includes `verbose`.
    wire.notify("$/setTrace", json!({"value": "verbose"})).await;
    wire.notify("test/emitTrace", json!({"tag": "verb-1"}))
        .await;
    let verb_trace = wire
        .until(|m| m["method"] == "$/logTrace" && m["params"]["message"] == "verb-1")
        .await;
    assert_eq!(verb_trace["params"]["verbose"], "detail:verb-1");
    wire.until(|m| m["params"]["message"] == "barrier:verb-1")
        .await;
    assert_eq!(evaluated.load(Ordering::Acquire), 1);
    wire.forget_seen();

    // Returning to `off` stops trace emission and leaves the counter unchanged.
    wire.notify("$/setTrace", json!({"value": "off"})).await;
    wire.notify("test/emitTrace", json!({"tag": "off-2"})).await;
    wire.until(|m| m["params"]["message"] == "barrier:off-2")
        .await;
    assert_eq!(evaluated.load(Ordering::Acquire), 1);
    assert!(!wire.seen().iter().any(|m| m["method"] == "$/logTrace"));
}

#[tokio::test]
async fn log_and_show_helpers_emit_matching_severities_and_deduplicate_conditions() {
    let (client, mut wire) = Wire::capture();
    client
        .filter()
        .set_client(json!({"window": {"showMessage": {}}}));
    let mut state = ServerState::new(client);
    assert_eq!(state.window.trace(), Trace::Off);

    log_error(&state.client, "err-only");
    log_warning(&state.client, "warn-only");
    log_info(&state.client, "info-only");
    show_error(&state.client, "err-shown");
    show_warning(&state.client, "warn-shown");

    for (expected_text, expected_type) in [
        ("err-only", 1),
        ("warn-only", 2),
        ("info-only", 3),
        ("err-shown", 1),
        ("warn-shown", 2),
    ] {
        let log = wire
            .until(|m| {
                m["method"] == "window/logMessage" && m["params"]["message"] == expected_text
            })
            .await;
        assert_eq!(log["params"]["type"], expected_type, "{expected_text}");
    }
    let shown_err = wire
        .until(|m| m["method"] == "window/showMessage" && m["params"]["message"] == "err-shown")
        .await;
    assert_eq!(shown_err["params"]["type"], 1);
    let shown_warn = wire
        .until(|m| m["method"] == "window/showMessage" && m["params"]["message"] == "warn-shown")
        .await;
    assert_eq!(shown_warn["params"]["type"], 2);
    wire.forget_seen();

    show_once(&mut state, "feature-lost", "indexing fallback");
    show_once(&mut state, "feature-lost", "indexing fallback duplicate");
    show_once(&mut state, "second-key", "other warning");
    let first_once = wire
        .until(|m| {
            m["method"] == "window/showMessage" && m["params"]["message"] == "indexing fallback"
        })
        .await;
    assert_eq!(first_once["params"]["type"], 2);
    wire.until(|m| {
        m["method"] == "window/showMessage" && m["params"]["message"] == "other warning"
    })
    .await;
    clear_condition(&mut state, "feature-lost");
    show_once(&mut state, "feature-lost", "indexing fallback again");
    wire.until(|m| {
        m["method"] == "window/showMessage" && m["params"]["message"] == "indexing fallback again"
    })
    .await;
    assert!(
        !wire
            .seen()
            .iter()
            .any(|m| m["params"]["message"] == "indexing fallback duplicate")
    );
}

#[tokio::test]
async fn prompt_sync_emits_acceptance_only_on_sync_choice() {
    let (client, mut accepted, mut wire) = Wire::capture_events::<SyncAccepted>();
    let root = PathBuf::from("/workspace/app");
    for reply in [
        json!({"result": {"title": "Not now"}}),
        json!({"result": null}),
        json!({"error": {"code": -32603, "message": "dialog unavailable"}}),
    ] {
        prompt_sync(
            &client,
            "pom.xml changed. Sync?".to_owned(),
            SyncAccepted(root.clone()),
        );
        let req = wire
            .until(|m| m["method"] == "window/showMessageRequest")
            .await;
        assert_eq!(
            req["params"]["actions"],
            json!([{"title": "Sync"}, {"title": "Not now"}])
        );
        let mut frame = reply;
        frame["jsonrpc"] = json!("2.0");
        frame["id"] = req["id"].clone();
        wire.send(frame).await;
    }
    assert!(accepted.within(Duration::from_millis(20)).await.is_empty());

    prompt_sync(
        &client,
        "pom.xml changed. Sync?".to_owned(),
        SyncAccepted(root.clone()),
    );
    let req = wire
        .until(|m| m["method"] == "window/showMessageRequest")
        .await;
    wire.send(json!({"jsonrpc": "2.0", "id": req["id"], "result": {"title": "Sync"}}))
        .await;
    let events = accepted.within(Duration::from_millis(20)).await;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0, root);

    let (first_client, mut first_events, mut first_wire) =
        Wire::capture_events::<FirstSyncAccepted>();
    let first_state = ServerState::new(first_client);
    ask_to_first_sync(&first_state, root.clone());
    let first_req = first_wire
        .until(|m| m["method"] == "window/showMessageRequest")
        .await;
    first_wire
        .send(json!({"jsonrpc": "2.0", "id": first_req["id"], "result": {"title": "Sync"}}))
        .await;
    let first_accepted = first_events.within(Duration::from_millis(20)).await;
    assert_eq!(first_accepted.len(), 1);
    assert_eq!(first_accepted[0].0, root);
}
