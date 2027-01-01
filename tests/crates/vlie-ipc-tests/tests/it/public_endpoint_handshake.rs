// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::wire_fixture::{Handshake, Hello, framed, raw_server, receive, send};
use vlie_ipc::{
    Endpoint, Error, IPC_PROTOCOL_VERSION, MIN_IPC_PROTOCOL_VERSION, Token, connect_at,
};

#[tokio::test]
async fn a_version_that_was_not_offered_is_rejected() {
    for accepted in [MIN_IPC_PROTOCOL_VERSION - 1, IPC_PROTOCOL_VERSION + 1] {
        let (listener, address) = raw_server().await;
        let token = Token::new("secret").unwrap();
        let daemon = async {
            let (socket, _) = listener.accept().await.unwrap();
            let mut frames = framed(socket);
            assert!(receive::<Hello>(&mut frames).await.unwrap().is_some());
            send(&mut frames, &Handshake::Accept(accepted))
                .await
                .unwrap();
            frames
        };
        let (client, _open) = tokio::join!(connect_at(&address, "build", Some(&token)), daemon);
        let error = client.err().unwrap();
        assert!(
            matches!(error, Error::Unoffered { accepted: found, .. } if found == accepted),
            "{error}"
        );
    }
}

/// A build ID holds a version, a commit and a profile, in any characters.
#[test]
fn build_id_cannot_change_endpoint_components() {
    let mut names = Vec::new();
    for id in [
        "0.0.1+abc.debug.store1",
        "../build",
        r"other\build",
        "å",
        &"b".repeat(500),
    ] {
        let lock = Endpoint::for_build(id).unwrap().lock_path();
        let name = lock.file_name().unwrap().to_str().unwrap().to_owned();
        let digest = name
            .strip_prefix("vlied-")
            .and_then(|name| name.strip_suffix(".lock"))
            .unwrap();
        assert_eq!(digest.len(), 32, "{id:?}: {name}");
        assert!(digest.bytes().all(|b| b.is_ascii_hexdigit()), "{id:?}");
        names.push(name);
    }
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 5);
}

/// A daemon that lost its socket path to a successor must not remove the successor's.
#[cfg(unix)]
#[tokio::test]
async fn closing_keeps_a_successors_socket() {
    let build = format!("test-successor-{}", std::process::id());
    let endpoint = Endpoint::for_build(&build).unwrap();
    let first = endpoint.bind().unwrap();
    std::fs::remove_file(endpoint.socket_path()).unwrap();
    let second = endpoint.bind().unwrap();
    first.close().unwrap();
    assert_eq!(
        endpoint.probe().await.unwrap(),
        vlie_ipc::EndpointState::Live
    );
    second.close().unwrap();
}
