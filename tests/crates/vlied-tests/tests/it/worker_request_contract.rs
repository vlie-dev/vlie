// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use std::sync::Arc;
use vlie::daemon::{Control, ControlReply};
use vlie_ipc::Endpoint;
use vlied_check::worker_client::*;

fn with_reply<T>(reply: Option<ControlReply>, call: impl FnOnce(&Endpoint) -> T) -> T {
    #[cfg(unix)]
    let dir = {
        use std::os::unix::fs::PermissionsExt as _;
        tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(Path::new("/tmp").canonicalize().unwrap())
            .unwrap()
    };
    #[cfg(not(unix))]
    let dir = tempfile::tempdir().unwrap();
    let endpoint =
        Endpoint::in_directory("worker-client-test", &dir.path().canonicalize().unwrap())
            .unwrap();
    endpoint.create_run_dir().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let listener = runtime.block_on(async { endpoint.bind().unwrap() });
    std::thread::scope(|scope| {
        let server = scope.spawn(move || {
            runtime.block_on(async {
                tokio::time::timeout(std::time::Duration::from_secs(5), async {
                    let mut channel =
                        listener.accept().await.unwrap().handshake().await.unwrap();
                    let Some(vlie_ipc::Message::Request {
                        id,
                        method,
                        payload,
                    }) = channel.receive().await.unwrap()
                    else {
                        panic!("expected a control request");
                    };
                    assert_eq!(id, vlie::daemon::CALL_ID);
                    assert_eq!(method, vlie::daemon::CONTROL_METHOD);
                    assert!(matches!(
                        vlie::daemon::from_payload::<Control>(&payload).unwrap(),
                        Control::BufferPaths { .. } | Control::EditorBuffers { .. }
                    ));
                    if let Some(reply) = reply {
                        channel
                            .send(&vlie_ipc::Message::Response {
                                id,
                                payload: vlie::daemon::to_payload(&reply).unwrap(),
                            })
                            .await
                            .unwrap();
                    }
                })
                .await
                .unwrap();
                listener.close().unwrap();
            });
        });
        let result = call(&endpoint);
        server.join().unwrap();
        result
    })
}

#[test]
fn worker_buffer_requests_distinguish_success_refusal_and_unexpected_replies() {
    let _cache = crate::engine_test_cache();
    let root = tempfile::tempdir().unwrap();
    let path = root.path().canonicalize().unwrap().join("A.java");
    let sources = with_reply(
        Some(ControlReply::BufferPaths(vec![
            path.clone().into_os_string(),
        ])),
        |endpoint| buffer_paths(endpoint, 1, root.path()),
    )
    .unwrap();
    assert_eq!(
        sources,
        [(PathBuf::from("A.java"), vlie_lsp_protocol::text_source::TextSource::Disk)]
    );
    let buffers = with_reply(
        Some(ControlReply::EditorBuffers(vec![(
            path.clone().into_os_string(),
            "class A {}".into(),
        )])),
        |endpoint| editor_buffers(endpoint, 1, root.path()),
    )
    .unwrap();
    assert_eq!(buffers, [(path, Arc::<str>::from("class A {}"))]);
    let error = with_reply(Some(ControlReply::Done), |endpoint| {
        buffer_paths(endpoint, 1, root.path())
    })
    .unwrap_err();
    assert_eq!(error, "invalid buffer provenance response");
    let error = with_reply(Some(ControlReply::Done), |endpoint| {
        editor_buffers(endpoint, 1, root.path())
    })
    .unwrap_err();
    assert_eq!(error, "invalid editor buffer response");
    let error = with_reply(Some(ControlReply::Error("refused".into())), |endpoint| {
        editor_buffers(endpoint, 1, root.path())
    })
    .unwrap_err();
    assert_eq!(error, "refused");
    let error =
        with_reply(None, |endpoint| buffer_paths(endpoint, 1, root.path())).unwrap_err();
    assert!(error.contains("did not answer"), "{error}");
}
