// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#[cfg(unix)]
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;
use vlie::daemon::*;
use vlie_ipc::{Endpoint, Message};

// Request identifiers are limited to 64 ASCII bytes on the daemon wire.
const MAX_REQUEST_ID_LEN: usize = 64;

/// Arguments, paths and variables needn't be Unicode.
#[cfg(unix)]
#[test]
fn a_call_keeps_bytes_that_are_not_unicode() {
    use std::os::unix::ffi::OsStringExt as _;

    let odd = || OsString::from_vec(vec![b'/', 0xff, 0xfe]);
    let call = Call {
        request_id: RequestId::generate(),
        client_pid: 42,
        engine: odd(),
        args: vec!["check".into(), odd()],
        directory: odd(),
        path_map: vec!["/workspace:/host/workspace".into()],
        environment: vec![(odd(), odd())],
        umask: Some(0o027),
        stdout_terminal: true,
        stderr_terminal: true,
        one_stream: false,
        no_release_check: true,
    };
    let payload = to_payload(&call).unwrap();
    assert_eq!(from_payload::<Call>(&payload).unwrap(), call);
}

#[cfg(unix)]
#[test]
fn a_status_keeps_a_log_path_that_is_not_unicode() {
    use std::os::unix::ffi::OsStringExt as _;

    let log = OsString::from_vec(vec![b'/', 0xff, b'l']);
    let status = ControlReply::Status(Status {
        pid: 1,
        uptime_secs: 0,
        rss_bytes: None,
        stub_memo_size: 0,
        sessions: Vec::new(),
        connected_clients: 0,
        log: Some(log.clone()),
        reconnects: 1,
    });
    let payload = to_payload(&status).unwrap();
    let ControlReply::Status(read) = from_payload(&payload).unwrap() else {
        panic!("another reply");
    };
    assert_eq!(read.log, Some(log));
    assert_eq!(read.reconnects, 1);
}

#[test]
fn a_payload_with_trailing_bytes_is_refused() {
    let mut payload = to_payload(&Outcome::Exited(1)).unwrap();
    payload.push(0);
    assert!(from_payload::<Outcome>(&payload).is_err());
}

#[test]
fn request_id_validates_ascii_tokens_and_length() {
    let generated = RequestId::generate();
    assert_eq!(RequestId::parse(generated.as_str()), Some(generated));
    assert!(RequestId::parse("").is_none());
    assert!(RequestId::parse("has space").is_none());
    assert!(RequestId::parse("has\nnewline").is_none());
    assert!(RequestId::parse(&"a".repeat(MAX_REQUEST_ID_LEN + 1)).is_none());
    assert!(RequestId::parse(&"a".repeat(MAX_REQUEST_ID_LEN)).is_some());
}

/// The lock keeps a second holder out, and a wait for it ends.
#[test]
fn the_startup_lock_admits_one_holder() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let id = format!("test-lock-{}", std::process::id());
    let endpoint = Endpoint::for_build(&id).unwrap();
    let second = runtime
        .block_on(while_locked(&endpoint, Duration::ZERO, async || {
            while_locked(&endpoint, Duration::from_millis(30), async || ())
                .await
                .unwrap()
        }))
        .unwrap();
    assert_eq!(second, Some(None), "the lock was free or taken twice");
    let released = runtime
        .block_on(while_locked(&endpoint, Duration::ZERO, async || ()))
        .unwrap();
    assert_eq!(released, Some(()));
    std::fs::remove_file(endpoint.lock_path()).unwrap();
}

#[test]
fn method_names_and_log_generations_round_trip() {
    for method in [Method::Command, Method::Lsp, Method::LspReconnect] {
        assert_eq!(Method::from_name(method.name()), Some(method));
        assert_eq!(method.is_lsp(), !matches!(method, Method::Command));
    }
    assert_eq!(Method::from_name("unknown"), None);

    let base = Path::new("/tmp/vlied.log");
    assert_eq!(log_generation(base, 0), PathBuf::from("/tmp/vlied.log"));
    assert_eq!(log_generation(base, 1), PathBuf::from("/tmp/vlied.log.1"));
    assert_eq!(log_generation(base, 2), PathBuf::from("/tmp/vlied.log.2"));

    let missing = tempfile::tempdir().unwrap().path().join("absent/vlied.log");
    assert!(share_log(&missing).unwrap().is_none());

    let Message::Progress { id, payload } = input_credit(INPUT_WINDOW).unwrap() else {
        panic!("expected progress message");
    };
    assert_eq!(id, CALL_ID);
    assert_eq!(from_payload::<usize>(&payload).unwrap(), INPUT_WINDOW);
}

#[test]
fn input_credit_window_refuses_excess_and_overflow_without_mutation() {
    let mut credit = InputCredit::default();
    assert!(!credit.available());
    assert!(!credit.take());
    assert!(matches!(
        credit.grant(0),
        Err(vlie_ipc::Error::InvalidFrame)
    ));
    assert!(matches!(
        credit.grant(INPUT_WINDOW + 1),
        Err(vlie_ipc::Error::InvalidFrame)
    ));
    credit.grant(INPUT_WINDOW).unwrap();
    assert!(credit.available());
    assert!(matches!(
        credit.grant(1),
        Err(vlie_ipc::Error::InvalidFrame)
    ));
    assert!(matches!(
        credit.grant(usize::MAX),
        Err(vlie_ipc::Error::InvalidFrame)
    ));
    assert!(credit.take());
    credit.grant(1).unwrap();
    for _ in 0..INPUT_WINDOW {
        assert!(credit.take());
    }
    assert!(!credit.take());
    assert!(!credit.available());
}
