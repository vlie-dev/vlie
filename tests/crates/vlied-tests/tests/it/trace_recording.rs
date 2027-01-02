// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use tracing_subscriber::layer::SubscriberExt as _;

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Instant;
use tracing::level_filters::LevelFilter;
use tracing_subscriber::layer::Filter;
use vlie::daemon::RequestId;
use vlied_logging::trace::{
    RequestTraceGuard, TraceFilter, TraceGuard, TraceQueue, is_recording, layer, span_micros,
};

#[test]
fn trace_finish_delivers_the_loss_marker_after_a_full_queue() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("trace.json");
    let (queue, drain) = TraceQueue::bounded(1);
    // No receiver runs until the producer closes its full queue. Every
    // subsequent event is lost, and the final marker must still arrive.
    for tid in 0..10 {
        queue.thread_name(1, tid, "test".into());
    }
    drop(queue);
    drain.write(File::create(&output).unwrap()).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(output).unwrap()).unwrap();
    let events = json["traceEvents"].as_array().unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["name"], "thread_name");
    assert_eq!(events[0]["tid"], 0);
    assert_eq!(events[1]["name"], "vlie_trace_dropped");
    assert_eq!(events[1]["args"]["dropped_events"], 9);
}

#[test]
fn a_child_span_never_ends_after_its_parent_once_truncated() {
    let origin = Instant::now();
    let at = |nanos| origin + std::time::Duration::from_nanos(nanos);
    let (outer_ts, outer_dur) = span_micros(origin, at(900), at(3_000));
    let (inner_ts, inner_dur) = span_micros(origin, at(2_000), at(3_000));
    assert_eq!((outer_ts, outer_dur), (0, 3));
    assert_eq!((inner_ts, inner_dur), (2, 1));
}

#[test]
fn inactive_trace_layer_keeps_max_level_off_and_records_when_active() {
    let _serial = crate::TEST_TRACE_LOCK.lock();
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("trace.json");
    let subscriber = tracing_subscriber::registry().with(layer());
    let max_level =
        || <TraceFilter as Filter<tracing_subscriber::Registry>>::max_level_hint(&TraceFilter);
    tracing::subscriber::with_default(subscriber, || {
        assert!(!is_recording());
        assert_eq!(max_level(), Some(LevelFilter::OFF));

        assert_eq!(
            TraceGuard::start(Path::new("relative.json"))
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert!(TraceGuard::start(dir.path()).is_err());
        let guard = TraceGuard::start(&output).unwrap();
        assert_eq!(
            TraceGuard::start(&output).err().unwrap().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert!(is_recording());
        assert_eq!(max_level(), Some(LevelFilter::DEBUG));

        let req_guard = RequestTraceGuard::start();
        let req = req_guard.handle();
        req.begin_phase("handshake", None, None);
        req.end_phase("ok");
        let id = RequestId::parse("req-1").unwrap();
        req.set_method("command");
        req.set_request(&id, 1234);
        req.set_session_kind("check");
        req.set_workspace("/tmp/ws".to_owned());
        req.begin_phase("slot_wait", None, None);
        req.end_phase("ok");
        req.begin_phase("work", Some("check"), None);
        {
            let scope = vlie_lsp_protocol::logging::Scope::for_command_with_request_id(
                io::sink(),
                "check",
                PathBuf::from("/tmp/ws"),
                id.as_str(),
            );
            let _ctx = scope.context().enter();
            let _stage =
                vlie_runtime::stage_spans::stage_span("parse", "diet_cst", || ("A.java", None));
        }
        req.end_phase("ok");
        req.finish("ok", Some(0), None);
        drop(req_guard);

        guard.finish().unwrap();
        assert!(!is_recording());
        assert_eq!(max_level(), Some(LevelFilter::OFF));
    });

    let text = std::fs::read_to_string(&output).unwrap();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    let events = json["traceEvents"].as_array().unwrap();
    let names: Vec<_> = events.iter().filter_map(|e| e["name"].as_str()).collect();
    assert!(names.contains(&"daemon_request"), "{names:?}");
    assert!(names.contains(&"handshake"), "{names:?}");
    assert!(names.contains(&"slot_wait"), "{names:?}");
    assert!(names.contains(&"work"), "{names:?}");
    assert!(names.contains(&"analysis_stage"), "{names:?}");
    let req_event = events
        .iter()
        .find(|e| e["name"] == "daemon_request")
        .unwrap();
    assert_eq!(req_event["args"]["request_id"], "req-1");
    assert_eq!(req_event["args"]["status"], "ok");
    assert_eq!(req_event["args"]["client"], 1234);
    let handshake_event = events.iter().find(|e| e["name"] == "handshake").unwrap();
    assert_eq!(handshake_event["args"]["request_id"], "req-1");
    assert_eq!(handshake_event["tid"], req_event["tid"]);
    let stage_event = events
        .iter()
        .find(|e| e["name"] == "analysis_stage")
        .unwrap();
    assert_eq!(stage_event["args"]["request_id"], "req-1");
    assert_eq!(stage_event["args"]["stage"], "parse");
    assert_eq!(stage_event["args"]["file"], "A.java");
}

#[test]
fn stopping_and_finishing_a_request_share_one_recording_boundary() {
    let _serial = crate::TEST_TRACE_LOCK.lock();
    let dir = tempfile::tempdir().unwrap();
    for round in 0..8 {
        let output = dir.path().join(format!("trace-{round}.json"));
        let recording = TraceGuard::start(&output).unwrap();
        let workers = 8usize;
        let barrier = std::sync::Barrier::new(workers + 1);
        std::thread::scope(|scope| {
            let mut guards = Vec::with_capacity(workers);
            for idx in 0..workers {
                let req = RequestTraceGuard::start();
                let trace = req.handle();
                trace.set_request(&RequestId::parse(&format!("cutoff-{idx}")).unwrap(), 99);
                trace.begin_phase("work", Some("check"), None);
                guards.push(req);
            }
            let barrier_ref = &barrier;
            let stop = scope.spawn(move || {
                barrier_ref.wait();
                recording.finish().unwrap();
            });
            for req in guards {
                scope.spawn(move || {
                    let trace = req.handle();
                    barrier_ref.wait();
                    trace.end_phase("ok");
                    trace.finish("ok", Some(0), None);
                    drop(req);
                });
            }
            stop.join().unwrap();
        });

        let json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&output).unwrap()).unwrap();
        let events = json["traceEvents"].as_array().unwrap();
        for idx in 0..workers {
            let id = format!("cutoff-{idx}");
            for name in ["daemon_request", "work"] {
                let count = events
                    .iter()
                    .filter(|event| event["name"] == name && event["args"]["request_id"] == id)
                    .count();
                assert_eq!(
                    count, 1,
                    "round {round} missing or duplicate {name} for {id}: {events:?}"
                );
            }
        }
    }
}

#[test]
fn in_flight_request_clamps_across_recordings_and_emits_unfinished_at_stop() {
    let _serial = crate::TEST_TRACE_LOCK.lock();
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first.json");
    let second = dir.path().join("second.json");

    // Request starts before recording 1 and stays in slot_wait across both recordings.
    let req_guard = RequestTraceGuard::start();
    let req = req_guard.handle();
    let id = RequestId::parse("in-flight-1").unwrap();
    req.set_method("command");
    req.set_request(&id, 99);
    req.set_session_kind("check");
    req.begin_phase("slot_wait", None, None);
    std::thread::sleep(std::time::Duration::from_millis(15));

    let g1 = TraceGuard::start(&first).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(15));
    g1.finish().unwrap();

    let g2 = TraceGuard::start(&second).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(15));
    req.end_phase("ok");
    req.begin_phase("work", Some("check"), None);
    std::thread::sleep(std::time::Duration::from_millis(10));
    req.end_phase("ok");
    req.finish("ok", Some(0), None);
    drop(req_guard);
    g2.finish().unwrap();

    let first_json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&first).unwrap()).unwrap();
    let first_events = first_json["traceEvents"].as_array().unwrap();
    let wait1 = first_events
        .iter()
        .find(|e| e["name"] == "slot_wait")
        .expect("in-flight slot_wait missing from recording 1");
    assert_eq!(wait1["ts"], 0);
    assert_eq!(wait1["args"]["status"], "in_progress");

    let second_json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&second).unwrap()).unwrap();
    let second_events = second_json["traceEvents"].as_array().unwrap();
    let wait2 = second_events
        .iter()
        .find(|e| e["name"] == "slot_wait")
        .expect("slot_wait missing from recording 2");
    let work2 = second_events
        .iter()
        .find(|e| e["name"] == "work")
        .expect("work missing from recording 2");
    assert_eq!(wait2["ts"], 0);
    let wait2_end = wait2["ts"].as_u64().unwrap() + wait2["dur"].as_u64().unwrap();
    let work2_start = work2["ts"].as_u64().unwrap();
    assert!(
        wait2_end <= work2_start,
        "clamped slot_wait ({wait2_end}) overlapped work ({work2_start})"
    );
}
