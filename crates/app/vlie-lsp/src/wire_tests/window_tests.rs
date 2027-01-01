// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::window::*;

/// REQ-9829: an event serializes to a name, counts, durations and the
/// version, and nothing else.
#[test]
fn a_telemetry_event_holds_only_counts_durations_and_the_version() {
    let event = TelemetryEvent {
        event: "indexed",
        version: env!("CARGO_PKG_VERSION"),
        counts: BTreeMap::from([("files", 3)]),
        durations_ms: BTreeMap::from([("indexing", 12)]),
    };
    let value = serde_json::to_value(event).unwrap();
    let keys: Vec<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["counts", "durations_ms", "event", "version"]);
}

#[test]
fn completed_and_abandoned_progress_release_their_flags() {
    let state = ServerState::for_test();
    let mut window = Window::default();
    for _ in 0..100 {
        let (_, progress) = window.reserve_progress(state.client.clone());
        assert_eq!(window.progress.lock().len(), 1);
        let worker = progress.clone();
        progress.end("Done");
        assert!(window.progress.lock().is_empty());
        drop(worker);
    }
    let (_, silent) = window.reserve_progress(state.client.clone());
    window.cancel_progress();
    assert!(silent.is_cancelled());
    drop(silent);
    assert!(window.progress.lock().is_empty());
}

#[tokio::test]
async fn a_finished_progress_cannot_report_from_a_stale_worker() {
    use crate::wire_tests::Wire;

    let (client, mut wire) = Wire::capture();
    let mut window = Window::default();
    let (name, mut progress) = window.reserve_progress(client.clone());
    progress.token = Some(ProgressToken::String(name.clone()));
    let worker = progress.clone();
    progress.send(serde_json::to_value(WorkDoneProgressBegin {
        title: "Indexing".to_owned(),
        cancellable: Some(true),
        message: None,
        percentage: None,
    }));
    worker.report("Scanning", Some(10));
    progress.end("Superseded");
    worker.report("Stale", Some(20));
    worker.end("Stale end");
    log_info(&client, "barrier");
    wire.until(|message| message["method"] == "window/logMessage")
        .await;
    let kinds: Vec<_> = wire
        .seen()
        .iter()
        .filter(|message| {
            message["method"] == "$/progress" && message["params"]["token"] == name
        })
        .map(|message| message["params"]["value"]["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["begin", "report", "end"]);
}

#[test]
fn trace_values_map_to_levels() {
    assert_eq!(Trace::from_value(&TraceValue::Off), Trace::Off);
    assert_eq!(Trace::from_value(&TraceValue::Messages), Trace::Messages);
    assert_eq!(Trace::from_value(&TraceValue::Verbose), Trace::Verbose);
}
}

#[cfg(test)]
mod wire_tests {
use crate::window::*;
use crate::wire_tests::Wire;
use serde_json::json;

#[tokio::test]
async fn review_window_refused_progress_is_silent_and_telemetry_is_opt_in() {
    for telemetry in [false, true] {
        let mut wire = Wire::serve(|_| {});
        wire.initialize_with(
            json!({"processId": null, "rootUri": null, "trace": "messages",
                "initializationOptions": {"telemetry": telemetry},
                "capabilities": {"window": {"workDoneProgress": true}, "textDocument": {
                    "references": {"dynamicRegistration": true}
                }}
            }),
        )
        .await;
        let create = wire
            .until(|message| message["method"] == "window/workDoneProgress/create")
            .await;
        let token = create["params"]["token"].clone();
        assert!(
            token
                .as_str()
                .is_some_and(|token| token.starts_with("vlie/"))
        );
        assert_eq!(create["params"], json!({"token": token}));
        wire.send(json!({"jsonrpc": "2.0", "id": create["id"],
            "error": {"code": -32603, "message": "declined"}}))
            .await;
        // Full-semantic references registration follows the indexing
        // telemetry in the writer turn, establishing an output barrier.
        let registered = wire
            .until(|message| message["method"] == "client/registerCapability")
            .await;
        assert!(
            registered["params"]["registrations"]
                .as_array()
                .unwrap()
                .iter()
                .any(|registration| registration["method"] == "textDocument/references")
        );
        wire.send(json!({"jsonrpc": "2.0", "id": registered["id"], "result": null}))
            .await;
        assert!(
            !wire
                .seen()
                .iter()
                .any(|message| message["method"] == "$/progress"
                    && message["params"]["token"] == token)
        );
        let events: Vec<_> = wire
            .seen()
            .iter()
            .filter(|message| message["method"] == "telemetry/event")
            .collect();
        assert_eq!(events.len(), usize::from(telemetry), "{events:?}");
        if let Some(event) = events.first() {
            let params = &event["params"];
            assert_eq!(params.as_object().unwrap().len(), 4);
            assert_eq!(params["event"], "indexed");
            assert_eq!(params["version"], env!("CARGO_PKG_VERSION"));
            assert!(params["counts"]["files"].is_u64());
            assert!(params["durations_ms"]["indexing"].is_u64());
            assert!(event.get("id").is_none());
        }
    }
}

#[tokio::test]
async fn review_show_document_uses_focus_and_reports_client_failure() {
    let (client, mut wire) = Wire::capture();
    let uri = Uri("file:///workspace/pom.xml".to_owned());
    show_document(&client, uri.clone());
    let request = wire
        .until(|message| message["method"] == "window/showDocument")
        .await;
    assert_eq!(request["params"], json!({"uri": uri, "takeFocus": true}));
    wire.send(json!({"jsonrpc": "2.0", "id": request["id"], "result": {"success": false}}))
        .await;
    let warning = wire
        .until(|message| message["method"] == "window/logMessage")
        .await;
    assert_eq!(warning["params"]["type"], 2);
    assert!(
        warning["params"]["message"]
            .as_str()
            .unwrap()
            .contains("didn't show a document")
    );
}

#[tokio::test]
async fn review_set_trace_updates_message_and_verbose_delivery() {
    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
    use serde_json::Value;

    enum TraceProbe {}
    impl Request for TraceProbe {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/traceProbe");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }
    let mut wire = Wire::serve(|router| {
        router.request::<TraceProbe, _>(|state, _| {
            trace(state, "trace probe", || "verbose detail".to_owned());
            log_debug(state, "debug probe");
            log_info(&state.client, "trace barrier");
            std::future::ready(Ok(Value::Null))
        });
    });
    wire.initialize().await;
    for (index, level) in ["off", "messages", "verbose", "off"]
        .into_iter()
        .enumerate()
    {
        wire.notify("$/setTrace", json!({"value": level})).await;
        let id = (index as i64) + 1;
        wire.send_request(id, "test/traceProbe", Value::Null).await;
        wire.until(|message| {
            message["method"] == "window/logMessage"
                && message["params"]["message"] == "trace barrier"
        })
        .await;
        assert_eq!(wire.response(id).await["result"], Value::Null);
        let trace = wire.seen().iter().find(|message| {
            message["method"] == "$/logTrace" && message["params"]["message"] == "trace probe"
        });
        let debug = wire.seen().iter().find(|message| {
            message["method"] == "window/logMessage"
                && message["params"]["message"] == "debug probe"
        });
        assert_eq!(trace.is_some(), level != "off");
        assert_eq!(debug.is_some(), level != "off");
        if let Some(trace) = trace {
            assert_eq!(
                trace["params"].get("verbose"),
                (level == "verbose").then_some(&json!("verbose detail"))
            );
        }
        if let Some(debug) = debug {
            assert_eq!(debug["params"]["type"], 5);
        }
        wire.forget_seen();
    }
}
