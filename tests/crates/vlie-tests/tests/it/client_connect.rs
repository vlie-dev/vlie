// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::time::Duration;
use vlie::client::connect::{Unavailable, connect_with_patience};
use vlie::daemon;
use vlie_ipc::Endpoint;

#[tokio::test]
async fn connect_reports_when_another_client_holds_the_startup_lock() {
    let dir = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(
        dir.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    let endpoint = Endpoint::in_directory("connect-lock", dir.path()).unwrap();
    let result = daemon::while_locked(&endpoint, Duration::ZERO, async || {
        connect_with_patience(
            &endpoint,
            Path::new("no-such-vlied"),
            Duration::from_millis(20),
        )
        .await
    })
    .await
    .unwrap()
    .expect("outer lock acquired");
    let Err(Unavailable(reason)) = result else {
        panic!("connect must report unavailability while startup lock is held");
    };
    assert_eq!(reason, "another vlie is still starting it");
}

#[tokio::test]
async fn connect_reuses_a_running_daemon_without_launching_an_engine() {
    let dir = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(
        dir.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    let endpoint = Endpoint::in_directory("existing-daemon", dir.path()).unwrap();
    endpoint.create_run_dir().unwrap();
    let listener = endpoint.bind().unwrap();
    let missing_engine = dir.path().join("absent-engine");
    let (result, server) = tokio::join!(
        connect_with_patience(&endpoint, &missing_engine, Duration::ZERO),
        async { listener.accept().await.unwrap().handshake().await.unwrap() }
    );
    // Both endpoints completed the actual daemon handshake, with no executable
    // available to launch.
    let Ok(client) = result else {
        panic!("a running daemon must be reused")
    };
    drop(client);
    drop(server);
}

#[tokio::test]
async fn a_missing_daemon_and_engine_report_unavailability() {
    use vlie::client::connect::running;
    let dir = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(
        dir.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();
    let endpoint = Endpoint::in_directory("no-daemon", dir.path()).unwrap();
    assert!(running(&endpoint).await.unwrap().is_none());
    let result =
        connect_with_patience(&endpoint, &dir.path().join("absent-engine"), Duration::ZERO).await;
    let Err(Unavailable(reason)) = result else {
        panic!("an absent engine must fail to launch")
    };
    assert!(!reason.is_empty());
    assert!(running(&endpoint).await.unwrap().is_none());
}
