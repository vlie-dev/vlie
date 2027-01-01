// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;
use std::io;
use std::time::Duration;
use vlie::daemon::{CALL_ID, ControlReply, to_payload};
use vlie_ipc::{Endpoint, Message};
use vlie_workspace_writes::write::UnsavedBuffer;
use vlied_edit_commands::editor_session::*;

#[test]
fn unsaved_path_selection_preserves_spelling_and_visits_each_buffer_once() {
    let _cache = crate::engine_test_cache();
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let paths: Vec<OsString> = (0..64)
        .map(|index| {
            root.join(".")
                .join(format!("F{index}.java"))
                .into_os_string()
        })
        .chain(std::iter::once(root.join("F63.java").into_os_string()))
        .collect();
    let held = vec![
        UnsavedBuffer {
            path: root.join("F63.java"),
            session: "first".into(),
        },
        UnsavedBuffer {
            path: root.join("F0.java"),
            session: "first".into(),
        },
        UnsavedBuffer {
            path: root.join("F63.java"),
            session: "second".into(),
        },
        UnsavedBuffer {
            path: root.join("Other.java"),
            session: "third".into(),
        },
    ];
    PATH_LOOKUPS.with(|count| count.set(0));
    assert_eq!(
        among(held, &paths),
        [
            (paths[63].clone(), "first".into()),
            (paths[0].clone(), "first".into()),
            (paths[63].clone(), "second".into()),
        ]
    );
    assert_eq!(PATH_LOOKUPS.with(std::cell::Cell::get), 4);
}

/// What a fake daemon does with the query.
#[derive(Clone, Copy)]
enum Fault {
    Error,
    Hangup,
    Silence,
}

/// Ask a daemon that serves its endpoint and then fails as `fault` says.
fn ask_failing(fault: Fault) -> io::Error {
    // A socket's path is short, and so is this one, with every ancestor
    // of it trusted.
    #[cfg(unix)]
    let dir = {
        use std::os::unix::fs::PermissionsExt as _;
        tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(std::path::Path::new("/tmp").canonicalize().unwrap())
            .unwrap()
    };
    #[cfg(not(unix))]
    let dir = tempfile::tempdir().unwrap();
    let endpoint = Endpoint::in_directory("test", dir.path()).unwrap();
    endpoint.create_run_dir().unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let listener = {
        let _entered = runtime.enter();
        endpoint.bind().unwrap()
    };
    runtime.spawn(async move {
        let incoming = listener.accept().await.unwrap();
        let mut channel = incoming.handshake().await.unwrap();
        let _request = channel.receive().await.unwrap();
        match fault {
            Fault::Error => {
                let reply = ControlReply::Error("a session is stuck".to_owned());
                let payload = to_payload(&reply).unwrap();
                channel
                    .send(&Message::Response {
                        id: CALL_ID,
                        payload,
                    })
                    .await
                    .unwrap();
            }
            Fault::Hangup => return,
            Fault::Silence => {}
        }
        std::future::pending::<()>().await;
    });
    let patience = Duration::from_secs(2);
    ask(&endpoint, vec!["/a".into()], patience).expect_err("the check fails closed")
}

#[test]
fn a_daemon_that_answers_with_an_error_fails_the_check() {
    let _cache = crate::engine_test_cache();
    let error = ask_failing(Fault::Error).to_string();
    assert!(error.contains("a session is stuck"), "{error}");
}

#[test]
fn a_daemon_that_drops_the_query_fails_the_check() {
    let _cache = crate::engine_test_cache();
    let error = ask_failing(Fault::Hangup).to_string();
    assert!(error.contains("did not answer the request"), "{error}");
}

#[test]
fn a_daemon_that_stays_silent_fails_the_check() {
    let _cache = crate::engine_test_cache();
    let error = ask_failing(Fault::Silence).to_string();
    assert!(error.contains("in time"), "{error}");
}
