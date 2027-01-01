// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use tempfile::{Builder, TempDir};
use tokio::io::AsyncReadExt;

use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use tokio::net::UnixStream;
use vlie_ipc::{EndpointState, Error};
use vlie_ipc::test_utils::*;

fn runtime_parent() -> TempDir {
    Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")
        .unwrap()
}

#[tokio::test]
async fn rejected_peer_gets_no_answer() {
    let temp = runtime_parent();
    let address = Address::in_directory("reject", temp.path()).unwrap();
    let mut listener = address.bind().unwrap();
    listener.test_flip_peer_uid();
    let mut client = UnixStream::connect(address.path()).await.unwrap();
    assert!(matches!(
        listener.accept().await.unwrap_err(),
        Error::Peer(error) if error.kind() == ErrorKind::PermissionDenied
    ));
    assert_eq!(client.read(&mut [0]).await.unwrap(), 0);
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn full_backlog_is_live_and_connect_retries() {
    let temp = runtime_parent();
    let address = Address::in_directory("backlog", temp.path()).unwrap();
    let listener = address.bind().unwrap();
    // On Linux a backlog of zero leaves one pending connection slot.
    rustix::net::listen(listener.test_socket(), 0).unwrap();
    let queued = UnixStream::connect(address.path()).await.unwrap();
    let error = UnixStream::connect(address.path()).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::WouldBlock);
    assert_eq!(address.probe().await.unwrap(), EndpointState::Live);

    let mut waiting = std::pin::pin!(address.connect());
    assert!(futures_util::poll!(waiting.as_mut()).is_pending());
    let _first = listener.accept().await.unwrap();
    let _second = tokio::time::timeout(std::time::Duration::from_secs(2), waiting)
        .await
        .unwrap()
        .unwrap();
    drop(queued);
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn addressed_socket_retries_a_full_backlog() {
    let temp = runtime_parent();
    let path = temp.path().join("addressed.sock");
    let listener = listen_at_path(&path).await.unwrap();
    rustix::net::listen(listener.test_socket(), 0).unwrap();
    let queued = UnixStream::connect(&path).await.unwrap();
    let mut waiting = std::pin::pin!(connect_to_path(&path));
    assert!(futures_util::poll!(waiting.as_mut()).is_pending());
    let _first = listener.accept().await.unwrap();
    let _second = tokio::time::timeout(std::time::Duration::from_secs(2), waiting)
        .await
        .unwrap()
        .unwrap();
    drop(queued);
}
