// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::sync::Arc;

use gen_lsp_types::{MessageType, TraceValue};
use serde_json::json;
use tracing::Level;
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_lsp_protocol::logging::Scope;
use vlie_lsp_protocol::transport::WIRE_TARGET;
use vlie_lsp_protocol::window_log::{
    CLIENT_LOG_TARGET, SharedTrace, Trace, log_error, log_info, log_warning, send_log, show_error,
    show_warning,
};

use crate::log::{Sink, heard};
use crate::peer::Peer;

/// LSP 3.18, `TraceValue`. A value the protocol doesn't know traces nothing.
#[test]
fn trace_values_map_to_levels() {
    for (value, trace) in [
        ("off", Trace::Off),
        ("messages", Trace::Messages),
        ("verbose", Trace::Verbose),
        ("Verbose", Trace::Off),
        ("compact", Trace::Off),
        ("", Trace::Off),
    ] {
        let parsed: TraceValue = serde_json::from_value(json!(value)).unwrap();
        assert_eq!(Trace::from_value(&parsed), trace, "{value:?}");
    }
}

/// REQ-9821: nothing is traced until the client asks for it. Its level then holds for every holder
/// of the same session's, and for no other session.
#[test]
fn a_level_is_shared_within_one_session() {
    let (own, other) = (SharedTrace::default(), SharedTrace::default());
    assert_eq!(own.get(), Trace::Off);
    let held = own.clone();
    for level in [Trace::Messages, Trace::Verbose, Trace::Off] {
        own.set(level);
        assert_eq!(held.get(), level);
        assert_eq!(other.get(), Trace::Off);
    }
    assert!(own.is(&held));
    assert!(!own.is(&other), "an equal level is another session's");
}

type Say = fn(&Client, String);

/// Each function, with the level of its event, and the type and method of each message the client
/// gets.
const FUNCTIONS: [(&str, Say, Level, i64, &[&str]); 5] = [
    (
        "log_error",
        log_error,
        Level::ERROR,
        1,
        &["window/logMessage"],
    ),
    (
        "log_warning",
        log_warning,
        Level::WARN,
        2,
        &["window/logMessage"],
    ),
    ("log_info", log_info, Level::INFO, 3, &["window/logMessage"]),
    (
        "show_error",
        show_error,
        Level::ERROR,
        1,
        &["window/logMessage", "window/showMessage"],
    ),
    (
        "show_warning",
        show_warning,
        Level::WARN,
        2,
        &["window/logMessage", "window/showMessage"],
    ),
];

/// REQ-9822: what the server says goes to the client at its severity. Whatever is shown is in the
/// log too, and each is one event for a process that has no client attached.
#[test]
fn each_function_sends_its_severity() {
    for (name, say, level, kind, methods) in FUNCTIONS {
        let mut peer = Peer::start();
        let mut events = heard(|| say(&peer.client, "a {text}".to_owned()));
        // The transport logs what it is given to send.
        events.retain(|event| event.target != WIRE_TARGET);
        let expected: Vec<_> = methods
            .iter()
            .map(|method| {
                let params = json!({"type": kind, "message": "a {text}"});
                json!({"jsonrpc": "2.0", "method": method, "params": params})
            })
            .collect();
        assert_eq!(peer.received(), expected, "{name}");
        assert_eq!(events.len(), 1, "{name}: {events:?}");
        assert_eq!(events[0].level, level, "{name}");
        assert_eq!(events[0].target, CLIENT_LOG_TARGET, "{name}");
        assert_eq!(events[0].message, "a {text}", "{name}");
    }
}

/// REQ-9822: a message its client can't take is written to the session's stderr, in one line that
/// keeps the severity, so it isn't lost.
#[test]
fn a_message_the_client_cannot_take_is_written_to_stderr() {
    let client = Client::closed(Arc::new(CapabilityFilter::new()));
    for (kind, name) in [
        (MessageType::Error, "Error"),
        (MessageType::Warning, "Warning"),
        (MessageType::Info, "Info"),
        (MessageType::Log, "Log"),
        (MessageType::Debug, "Debug"),
    ] {
        let stderr = Sink::default();
        let _entered = Scope::new(stderr.clone()).context().enter();
        send_log(&client, kind, "lost");
        let text = stderr.text();
        assert!(text.starts_with(&format!("{name} lost (")), "{text}");
        assert!(text.ends_with(")\n"), "{text}");
        assert_eq!(text.lines().count(), 1, "{text}");
    }
    for (name, say, ..) in FUNCTIONS {
        let stderr = Sink::default();
        let _entered = Scope::new(stderr.clone()).context().enter();
        say(&client, "lost".to_owned());
        assert_eq!(stderr.text().lines().count(), 1, "{name}");
    }
}

/// A message the client takes leaves the stderr of its session alone.
#[test]
fn a_sent_message_is_not_written_to_stderr() {
    let mut peer = Peer::start();
    let stderr = Sink::default();
    let _entered = Scope::new(stderr.clone()).context().enter();
    send_log(&peer.client, MessageType::Info, "sent");
    assert_eq!(peer.received().len(), 1);
    assert_eq!(stderr.text(), "");
}

/// A stderr that can't be written either costs the message and nothing else.
#[test]
fn a_broken_stderr_is_survived() {
    struct Gone;
    impl io::Write for Gone {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
    }
    let client = Client::closed(Arc::new(CapabilityFilter::new()));
    let _entered = Scope::new(Gone).context().enter();
    for (_, say, ..) in FUNCTIONS {
        say(&client, "lost".to_owned());
    }
}

#[test]
fn trace_enum_supports_default_copy_debug_equality_and_case_sensitive_parsing() {
    let default_trace = Trace::default();
    let copied = default_trace;
    assert_eq!(default_trace, Trace::Off);
    assert_eq!(copied, Trace::Off);
    assert_ne!(Trace::Off, Trace::Messages);
    assert_ne!(Trace::Messages, Trace::Verbose);
    assert_ne!(Trace::Off, Trace::Verbose);

    assert_eq!(format!("{:?}", Trace::Off), "Off");
    assert_eq!(format!("{:?}", Trace::Messages), "Messages");
    assert_eq!(format!("{:?}", Trace::Verbose), "Verbose");

    assert_eq!(Trace::from_value(&TraceValue::Off), Trace::Off);
    assert_eq!(Trace::from_value(&TraceValue::Messages), Trace::Messages);
    assert_eq!(Trace::from_value(&TraceValue::Verbose), Trace::Verbose);

    for unrecognized in [
        "OFF", "MESSAGES", "VERBOSE", "debug", "trace", "1", " none ",
    ] {
        let parsed: TraceValue = serde_json::from_value(json!(unrecognized)).unwrap();
        assert_eq!(Trace::from_value(&parsed), Trace::Off, "{unrecognized}");
    }
}

#[test]
fn shared_trace_propagates_updates_across_threads_without_bleeding_between_sessions() {
    let session_a = SharedTrace::default();
    let session_b = SharedTrace::default();
    assert!(format!("{session_a:?}").contains("SharedTrace"));
    assert!(session_a.is(&session_a));
    assert!(!session_a.is(&session_b));

    let worker_a = session_a.clone();
    let reader_a = session_a.clone();
    assert!(worker_a.is(&reader_a));

    session_b.set(Trace::Messages);
    let observed = std::thread::spawn(move || {
        assert_eq!(worker_a.get(), Trace::Off);
        worker_a.set(Trace::Verbose);
        worker_a.get()
    })
    .join()
    .unwrap();

    assert_eq!(observed, Trace::Verbose);
    assert_eq!(reader_a.get(), Trace::Verbose);
    assert_eq!(session_b.get(), Trace::Messages);

    // Matching levels still belong to distinct sessions.
    session_b.set(Trace::Verbose);
    assert_eq!(session_a.get(), session_b.get());
    assert!(!session_a.is(&session_b));
}

#[test]
fn send_log_delivers_all_five_lsp_message_types_in_order_without_stderr_noise() {
    let mut peer = Peer::start();
    let stderr = Sink::default();
    let _entered = Scope::new(stderr.clone()).context().enter();

    let payloads = [
        (MessageType::Error, 1, "fatal config"),
        (MessageType::Warning, 2, "stale lock"),
        (MessageType::Info, 3, "indexed 42 files"),
        (MessageType::Log, 4, "background sweep"),
        (MessageType::Debug, 5, "cache hit 99%"),
    ];

    for (kind, _, text) in payloads {
        send_log(&peer.client, kind, text);
    }

    let delivered = peer.received();
    assert_eq!(delivered.len(), 5);
    for ((_, expected_code, expected_text), actual) in payloads.into_iter().zip(delivered) {
        assert_eq!(
            actual,
            json!({
                "jsonrpc": "2.0",
                "method": "window/logMessage",
                "params": {
                    "type": expected_code,
                    "message": expected_text,
                }
            })
        );
    }
    assert_eq!(stderr.text(), "");
}

#[test]
fn abandoned_peer_falls_back_to_scoped_stderr_for_every_log_and_show_helper() {
    let mut peer = Peer::start();
    log_info(&peer.client, "before close");
    assert_eq!(peer.received().len(), 1);

    peer.abandon();

    type LogCase<'a> = (&'a str, fn(&Client, &str), &'a str, &'a str);
    let cases: [LogCase<'_>; 5] = [
        ("log_error", |c, m| log_error(c, m), "Error ", "err-msg"),
        (
            "log_warning",
            |c, m| log_warning(c, m),
            "Warning ",
            "warn-msg",
        ),
        ("log_info", |c, m| log_info(c, m), "Info ", "info-msg"),
        ("show_error", |c, m| show_error(c, m), "Error ", "popup-err"),
        (
            "show_warning",
            |c, m| show_warning(c, m),
            "Warning ",
            "popup-warn",
        ),
    ];

    for (label, helper, prefix, body) in cases {
        let stderr = Sink::default();
        let _entered = Scope::new(stderr.clone()).context().enter();
        let mut events = heard(|| helper(&peer.client, body));
        events.retain(|e| e.target == CLIENT_LOG_TARGET);

        assert_eq!(events.len(), 1, "{label} emits one client tracing event");
        assert_eq!(events[0].message, body, "{label}");

        let line = stderr.text();
        assert_eq!(line.lines().count(), 1, "{label}: {line}");
        assert!(
            line.starts_with(&format!("{prefix}{body} (not sent to the client: ")),
            "{label}: {line}"
        );
    }
}
