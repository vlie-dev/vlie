// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API contract tests for `vlied_logging::trace` covering exclusion,
//! workspace/LSP-root resolution, worker PID, guard drops, `on_record`,
//! inherited `request_id`, field allowlisting, `span_micros` clamping, and
//! zero-capacity queue drops.

use std::fs::File;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde_json::Value;
use tracing_subscriber::layer::SubscriberExt as _;
use vlie::daemon::RequestId;
use vlied_logging::trace::{
    RequestTraceGuard, TraceGuard, TraceQueue, is_recording, layer, span_micros,
};

#[test]
fn request_trace_covers_exclusion_workspace_resolution_lsp_roots_worker_pid_and_drop() {
    let _serial = crate::TEST_TRACE_LOCK.lock();
    let dir = tempfile::tempdir().expect("tempdir");
    let ws_a = dir.path().join("ws-a");
    let ws_b = dir.path().join("ws-b");
    std::fs::create_dir_all(&ws_a).expect("ws_a");
    std::fs::create_dir_all(&ws_b).expect("ws_b");
    let trace_path = dir.path().join("lifecycle.json");

    {
        // Guard stopped via Drop (without explicit `finish()`) must still flush valid JSON.
        let _drop_guard = TraceGuard::start(&trace_path).expect("start trace");
        assert!(is_recording());

        // 1. Excluded request emits no events even after phases and finish.
        let excluded_guard = RequestTraceGuard::start();
        let excluded = excluded_guard.handle();
        excluded.exclude_from_trace();
        excluded.set_request(&RequestId::parse("excluded-req").unwrap(), 10);
        excluded.begin_phase("work", Some("control"), None);
        excluded.end_phase("ok");
        excluded.finish("ok", Some(0), None);
        drop(excluded_guard);

        // 2. Request with `set_workspace_raw`, `set_worker_pid`, no-op `end_phase` before
        //    any active phase, and idempotent second `finish` call.
        let raw_guard = RequestTraceGuard::start();
        let raw = raw_guard.handle();
        raw.end_phase("ignored-no-active-phase");
        raw.set_method("command");
        raw.set_request(&RequestId::parse("raw-ws-req").unwrap(), 20);
        raw.set_workspace_raw(ws_a.clone());
        raw.set_worker_pid(4321);
        raw.finish("ok", Some(0), Some(15));
        // Second finish is a no-op and must not overwrite or duplicate the span.
        raw.finish("error", Some(9), None);
        drop(raw_guard);

        // 3. Request with empty `lsp_roots` falls back to `workspace_raw`; non-empty `lsp_roots`
        //    joins multiple roots, and dropping `RequestTraceGuard` auto-finishes with `"closed"`
        //    plus any open phase.
        let lsp_guard = RequestTraceGuard::start();
        let lsp = lsp_guard.handle();
        let roots = Arc::new(Mutex::new(vec![ws_a.clone(), ws_b]));
        lsp.set_lsp_roots(roots);
        lsp.set_session_kind("lsp");
        lsp.begin_phase("work", Some("lsp"), Some(777));
        // Intentionally drop without calling `end_phase` or `finish`.
        drop(lsp_guard);

        // 4. Empty `lsp_roots` falls back to `set_workspace_raw` (non-existent path keeps raw).
        let empty_roots_guard = RequestTraceGuard::start();
        let empty_roots = empty_roots_guard.handle();
        empty_roots.set_request(&RequestId::parse("fallback-raw").unwrap(), 30);
        empty_roots.set_lsp_roots(Arc::new(Mutex::new(Vec::new())));
        empty_roots.set_workspace_raw(PathBuf::from("/nonexistent/vlie-raw-ws"));
        empty_roots.finish("ok", Some(0), None);
        drop(empty_roots_guard);
    }

    assert!(!is_recording(), "TraceGuard::drop must disable recording");
    let json: Value =
        serde_json::from_str(&std::fs::read_to_string(&trace_path).expect("read trace"))
            .expect("valid JSON after drop");
    let events = json["traceEvents"].as_array().expect("traceEvents array");

    // Excluded request must not appear.
    assert!(
        !events
            .iter()
            .any(|e| e["args"]["request_id"] == "excluded-req"),
        "excluded request must emit no events: {events:?}"
    );

    // Raw workspace request emits exactly once with canonicalized workspace, worker_pid, signal.
    let raw_events: Vec<_> = events
        .iter()
        .filter(|e| e["name"] == "daemon_request" && e["args"]["request_id"] == "raw-ws-req")
        .collect();
    assert_eq!(raw_events.len(), 1, "{raw_events:?}");
    let canon_a = ws_a.canonicalize().unwrap().to_string_lossy().into_owned();
    assert_eq!(raw_events[0]["args"]["workspace"], canon_a);
    assert_eq!(raw_events[0]["args"]["worker_pid"], 4321);
    assert_eq!(raw_events[0]["args"]["signal"], 15);
    assert_eq!(raw_events[0]["args"]["status"], "ok");

    // Auto-closed LSP request emits both its open `work` phase and `daemon_request` with `"closed"`
    // and joined workspace roots.
    let lsp_req = events
        .iter()
        .find(|e| e["name"] == "daemon_request" && e["args"]["session_kind"] == "lsp")
        .expect("dropped RequestTraceGuard must emit daemon_request");
    assert_eq!(lsp_req["args"]["status"], "closed");
    let joined = lsp_req["args"]["workspace"].as_str().unwrap();
    assert!(
        joined.contains("ws-a") && joined.contains("ws-b"),
        "joined lsp roots: {joined}"
    );
    let lsp_work = events
        .iter()
        .find(|e| e["name"] == "work" && e["args"]["worker_pid"] == 777)
        .expect("dropped open phase must be emitted");
    assert_eq!(lsp_work["args"]["status"], "closed");

    // Fallback request resolved non-existent raw workspace when lsp_roots was empty.
    let fb = events
        .iter()
        .find(|e| e["name"] == "daemon_request" && e["args"]["request_id"] == "fallback-raw")
        .expect("fallback-raw request");
    assert_eq!(fb["args"]["workspace"], "/nonexistent/vlie-raw-ws");
}

#[test]
fn trace_layer_covers_on_record_inherited_request_id_field_allowlist_and_dropped_queue() {
    let _serial = crate::TEST_TRACE_LOCK.lock();

    // 1. `span_micros` clamps start < origin and end < start cleanly.
    let base = Instant::now();
    let origin = base + Duration::from_micros(500);
    assert_eq!(
        span_micros(origin, base, base + Duration::from_micros(100)),
        (0, 0)
    );
    assert_eq!(
        span_micros(
            origin,
            origin + Duration::from_micros(200),
            origin + Duration::from_micros(100)
        ),
        (200, 0)
    );

    // 2. `TraceQueue::bounded(0)` drops every event and emits only the loss marker.
    let dir = tempfile::tempdir().expect("tempdir");
    let dropped_path = dir.path().join("zero-cap.json");
    let (queue, drain) = TraceQueue::bounded(0);
    for tid in 0..5 {
        queue.thread_name(1, tid, "dropped".to_owned());
    }
    drop(queue);
    drain
        .write(File::create(&dropped_path).expect("create zero-cap"))
        .expect("write zero-cap");
    let dropped_json: Value =
        serde_json::from_str(&std::fs::read_to_string(&dropped_path).unwrap()).unwrap();
    let dropped_events = dropped_json["traceEvents"].as_array().unwrap();
    assert_eq!(dropped_events.len(), 1);
    assert_eq!(dropped_events[0]["name"], "vlie_trace_dropped");
    assert_eq!(dropped_events[0]["args"]["dropped_events"], 5);

    // 3. `TraceLayer`: `on_record`, `inherited_request_id`, and `FieldVisitor` allowlist across
    //    i64, u64, bool, str, debug, empty string, and disallowed secret fields.
    let layer_path = dir.path().join("layer.json");
    let subscriber = tracing_subscriber::registry().with(layer());
    tracing::subscriber::with_default(subscriber, || {
        let guard = TraceGuard::start(&layer_path).expect("start layer trace");

        let parent = tracing::debug_span!(
            target: vlie_runtime::stage_spans::TARGET,
            "parent_stage",
            request_id = "inherited-42",
            stage = "parse",
            query = tracing::field::Empty,
            secret_source = "DO_NOT_RECORD",
            exit_code = -1i64,
            worker_pid = 99u64,
            status = true,
            file = "",
            function = ?("debug_fn"),
        );
        parent.record("query", "recorded_later");
        {
            let _enter_parent = parent.enter();
            let child = tracing::debug_span!(
                target: vlie_runtime::stage_spans::TARGET,
                "child_stage",
                stage = "typecheck",
            );
            let _enter_child = child.enter();
        }
        drop(parent);

        guard.finish().expect("finish layer trace");
    });

    let layer_json: Value =
        serde_json::from_str(&std::fs::read_to_string(&layer_path).unwrap()).unwrap();
    let events = layer_json["traceEvents"].as_array().unwrap();

    let parent_ev = events
        .iter()
        .find(|e| e["name"] == "parent_stage")
        .expect("parent_stage recorded");
    assert_eq!(parent_ev["args"]["request_id"], "inherited-42");
    assert_eq!(parent_ev["args"]["query"], "recorded_later");
    assert_eq!(parent_ev["args"]["exit_code"], -1);
    assert_eq!(parent_ev["args"]["worker_pid"], 99);
    assert_eq!(parent_ev["args"]["status"], true);
    assert_eq!(parent_ev["args"]["function"], "debug_fn");
    assert!(
        parent_ev["args"].get("secret_source").is_none(),
        "disallowed field must be filtered out"
    );
    assert!(
        parent_ev["args"].get("file").is_none(),
        "empty string field must be omitted"
    );

    let child_ev = events
        .iter()
        .find(|e| e["name"] == "child_stage")
        .expect("child_stage recorded");
    assert_eq!(
        child_ev["args"]["request_id"], "inherited-42",
        "child span must inherit request_id from ancestor span"
    );
}
