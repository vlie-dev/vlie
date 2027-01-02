// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#[cfg(unix)]
use vlie_ipc::{Address, Endpoint, Listener};
use vlied_transport::listen::RootPolicy;
#[cfg(unix)]
use vlied_transport::listen::{Listeners, MAX_PENDING_HANDSHAKES, Origin};

#[cfg(unix)]
#[tokio::test]
async fn handshake_admission_is_bounded_independently_for_each_listener() {
    use std::os::unix::fs::PermissionsExt as _;
    use std::time::Duration;
    use tokio::net::UnixStream;

    let directory = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")
        .unwrap();
    let endpoint = Endpoint::in_directory("handshakes", directory.path()).unwrap();
    // The socket lies beside its lock, under the same name.
    let local = endpoint.lock_path().with_extension("sock");
    let addressed = directory.path().join("remote.sock");
    let listeners = Listeners::new(
        endpoint.bind().unwrap(),
        Some(
            Listener::bind_at(&Address::Unix(addressed.clone()), None)
                .await
                .unwrap(),
        ),
    );
    let mut peers = Vec::new();
    let mut admitted = Vec::new();
    for _ in 0..MAX_PENDING_HANDSHAKES {
        peers.push(UnixStream::connect(&local).await.unwrap());
        let (incoming, origin) = listeners.accept().await;
        assert_eq!(origin, Origin::Local);
        admitted.push(incoming.unwrap());
    }
    peers.push(UnixStream::connect(&local).await.unwrap());
    assert!(
        tokio::time::timeout(Duration::from_millis(50), listeners.accept())
            .await
            .is_err(),
        "a full handshake budget leaves the next peer queued"
    );

    let remote = UnixStream::connect(&addressed).await.unwrap();
    let (incoming, origin) = tokio::time::timeout(Duration::from_secs(2), listeners.accept())
        .await
        .unwrap();
    assert_eq!(origin, Origin::Address);
    drop(incoming.unwrap());
    drop(remote);

    drop(admitted.pop());
    let (incoming, origin) = tokio::time::timeout(Duration::from_secs(2), listeners.accept())
        .await
        .unwrap();
    assert_eq!(origin, Origin::Local);
    drop(incoming.unwrap());

    // A completed handshake releases the permit even while both admitted
    // channels remain live.
    let (server, client) = tokio::join!(
        async {
            let (incoming, origin) = listeners.accept().await;
            assert_eq!(origin, Origin::Local);
            incoming.unwrap().handshake().await.unwrap()
        },
        endpoint.connect()
    );
    let client = client.unwrap();
    peers.push(UnixStream::connect(&local).await.unwrap());
    let (incoming, origin) = tokio::time::timeout(Duration::from_secs(2), listeners.accept())
        .await
        .unwrap();
    assert_eq!(origin, Origin::Local);
    drop(incoming.unwrap());
    drop((server, client, admitted, peers));
    listeners.close().unwrap();
}

#[test]
fn root_policy_canonicalizes_deduplicates_and_requires_directories() {
    let root = tempfile::tempdir().unwrap();
    let canonical = root.path().canonicalize().unwrap();
    let mut policy = RootPolicy {
        allow: vec![root.path().to_path_buf(), root.path().join(".")],
        ..RootPolicy::default()
    };
    policy.canonicalize().unwrap();
    assert_eq!(policy.allow, [canonical]);
    let file = root.path().join("file");
    std::fs::write(&file, "").unwrap();
    policy.libraries.push(file);
    assert!(
        policy
            .canonicalize()
            .unwrap_err()
            .to_string()
            .contains("not a directory")
    );
}
