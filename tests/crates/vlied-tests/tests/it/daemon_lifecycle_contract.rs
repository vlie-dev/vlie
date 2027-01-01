// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use std::time::Duration;
use vlie_ipc::Endpoint;
use vlied::daemon::{accept_calls, bind, host::DaemonHost};
use vlied_transport::listen::{Listen, Listeners};

#[cfg(unix)]
#[tokio::test]
async fn failed_local_bind_closes_the_addressed_listener() {
    let _cache = crate::engine_test_cache();
    use std::ffi::OsStr;
    use std::os::unix::fs::PermissionsExt as _;
    let directory = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")
        .unwrap();
    let endpoint = Endpoint::in_directory("occupied", directory.path()).unwrap();
    let occupied = endpoint.bind().unwrap();
    let path = directory.path().join("addressed.sock");
    let address = format!("unix://{}", path.display());
    let listen = Listen::new(
        Some(OsStr::new(&address)),
        None,
        vlied_transport::listen::RootPolicy::default(),
    )
    .unwrap();
    assert!(bind(&endpoint, Some(&listen)).await.is_err());
    assert!(!path.exists());
    assert_eq!(
        endpoint.probe().await.unwrap(),
        vlie_ipc::EndpointState::Live
    );
    let replacement = listen.bind().await.unwrap().unwrap();
    replacement.close().unwrap();
    occupied.close().unwrap();
}

/// A warning from any platform's source ends a daemon with no client,
/// long before its idle time.
#[test]
fn a_warned_daemon_with_no_client_exits() {
    let _cache = crate::engine_test_cache();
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
    let host = Arc::new(DaemonHost::of_this_process(None).unwrap());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let why = runtime.block_on(async {
        let listeners = Listeners::new(endpoint.bind().unwrap(), None);
        host.signal_memory_pressure();
        let idle = Duration::from_secs(3600);
        let signal = None::<std::future::Ready<&'static str>>;
        accept_calls(&endpoint, listeners, idle, &host, signal).await
    });
    assert_eq!(why, "the system reports memory pressure");
}

/// A termination signal ends a daemon with its specific signal reason.
#[test]
fn a_termination_signal_records_its_reason() {
    let _cache = crate::engine_test_cache();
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
    let host = Arc::new(DaemonHost::of_this_process(None).unwrap());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let why = runtime.block_on(async {
        let listeners = Listeners::new(endpoint.bind().unwrap(), None);
        let idle = Duration::from_secs(3600);
        let signal = Some(std::future::ready("received SIGTERM"));
        accept_calls(&endpoint, listeners, idle, &host, signal).await
    });
    assert_eq!(why, "received SIGTERM");
}
