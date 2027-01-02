// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::process::Command;

use vlie_ipc::{Endpoint, EndpointState, Message, StreamKind};

#[tokio::test]
async fn deep_workspace_round_trips_all_messages() {
    let workspace = tempfile::tempdir().unwrap();
    // Leave room for the Windows process API's trailing separator and NUL.
    const WORKSPACE_PATH_UNITS: usize = 240;
    #[cfg(windows)]
    const WINDOWS_WORKING_DIRECTORY_LIMIT: usize = 258;
    let base_units = working_directory_units(workspace.path().as_os_str());
    let padding = WORKSPACE_PATH_UNITS.saturating_sub(base_units + 1).max(1);
    let deep = workspace.path().join("a".repeat(padding));
    #[cfg(windows)]
    assert!(
        working_directory_units(deep.as_os_str()) <= WINDOWS_WORKING_DIRECTORY_LIMIT,
        "temporary directory is too long to spawn a child: {}",
        deep.display()
    );
    assert!(deep.as_os_str().len() > 200);
    std::fs::create_dir(&deep).unwrap();

    let build = format!("test-deep-{}", std::process::id());
    let endpoint = Endpoint::for_build(&build).unwrap();
    assert_eq!(endpoint.probe().await.unwrap(), EndpointState::Absent);
    let listener = endpoint.bind().unwrap();
    assert!(endpoint.bind().is_err());
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "local::workspace_client"])
        .env("VLIE_IPC_TEST_BUILD", &build)
        .current_dir(deep)
        .spawn()
        .unwrap();

    let result = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        let (mut output, mut input) = listener
            .accept()
            .await
            .unwrap()
            .handshake()
            .await
            .unwrap()
            .split();
        for message in request() {
            assert_eq!(input.receive().await.unwrap(), Some(message));
        }
        for message in response() {
            output.send(&message).await.unwrap();
        }
    })
    .await;
    if result.is_err() {
        child.kill().unwrap_or_default();
    }
    let status = child.wait().unwrap();
    drop(listener);
    #[cfg(unix)]
    std::fs::remove_file(super::directories::socket_of(&endpoint)).unwrap();
    result.unwrap();
    assert!(status.success());
}

/// REQ-0761: a service, a remote shell and a terminal of one user differ in the variables that
/// name runtime, temporary and home directories, and still meet at one address.
#[test]
fn callers_with_other_environments_reach_one_endpoint() {
    let build = format!("test-environments-{}", std::process::id());
    let here = Endpoint::for_build(&build).unwrap().lock_path();
    let elsewhere = tempfile::tempdir().unwrap();
    for name in [
        "XDG_RUNTIME_DIR",
        "TMPDIR",
        "TEMP",
        "TMP",
        "HOME",
        "LOCALAPPDATA",
    ] {
        for value in [None, Some(elsewhere.path())] {
            let mut caller = Command::new(std::env::current_exe().unwrap());
            caller
                .args(["--exact", "local::print_lock_path", "--nocapture"])
                .env("VLIE_IPC_TEST_LOCK_OF", &build)
                .env_remove(name);
            if let Some(value) = value {
                caller.env(name, value);
            }
            let output = caller.output().unwrap();
            let stdout = String::from_utf8(output.stdout).unwrap();
            assert!(
                stdout.contains(&format!("lock={}\n", here.display())),
                "{name}={value:?}: {stdout}"
            );
        }
    }
}

/// The caller of the test above.
#[test]
fn print_lock_path() {
    if let Ok(build) = std::env::var("VLIE_IPC_TEST_LOCK_OF") {
        let endpoint = Endpoint::for_build(&build).unwrap();
        println!("\nlock={}", endpoint.lock_path().display());
    }
}

#[cfg(windows)]
fn working_directory_units(path: &OsStr) -> usize {
    use std::os::windows::ffi::OsStrExt as _;

    path.encode_wide().count()
}

#[cfg(unix)]
fn working_directory_units(path: &OsStr) -> usize {
    path.len()
}

#[tokio::test]
async fn workspace_client() {
    let Ok(build) = std::env::var("VLIE_IPC_TEST_BUILD") else {
        return;
    };
    assert!(std::env::current_dir().unwrap().as_os_str().len() > 200);
    let endpoint = Endpoint::for_build(&build).unwrap();
    let mut client = endpoint.connect().await.unwrap();
    for message in request() {
        client.send(&message).await.unwrap();
    }
    for message in response() {
        assert_eq!(client.receive().await.unwrap(), Some(message));
    }
}

fn request() -> [Message; 4] {
    [
        Message::Request {
            id: 8,
            method: "check".into(),
            payload: vec![0, 255],
        },
        Message::Cancel { id: 8 },
        Message::Stream {
            id: 8,
            kind: StreamKind::Stdin,
            bytes: vec![0, 128, 255],
        },
        Message::StreamEnd {
            id: 8,
            kind: StreamKind::Stdin,
        },
    ]
}

fn response() -> [Message; 3] {
    [
        Message::Progress {
            id: 8,
            payload: vec![50],
        },
        Message::Stream {
            id: 8,
            kind: StreamKind::Stdout,
            bytes: vec![42],
        },
        Message::Response {
            id: 8,
            payload: vec![0],
        },
    ]
}

#[cfg(unix)]
#[tokio::test]
async fn dead_unix_listener_leaves_a_stale_endpoint() {
    const BUILD_ENV: &str = "VLIE_IPC_TEST_STALE_BUILD";
    if let Ok(build) = std::env::var(BUILD_ENV) {
        let endpoint = Endpoint::for_build(&build).unwrap();
        let _listener = endpoint.bind().unwrap();
        assert_eq!(endpoint.probe().await.unwrap(), EndpointState::Live);
        return;
    }

    let build = format!("test-stale-{}", std::process::id());
    let endpoint = Endpoint::for_build(&build).unwrap();
    // Keep the listener in a separate process so concurrent tests that spawn
    // children cannot inherit its descriptor while it is being created.
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "local::dead_unix_listener_leaves_a_stale_endpoint",
        ])
        .env(BUILD_ENV, &build)
        .status()
        .unwrap();
    assert!(status.success());

    assert_eq!(endpoint.probe().await.unwrap(), EndpointState::Stale);
    assert!(endpoint.bind().is_err());
    std::fs::remove_file(super::directories::socket_of(&endpoint)).unwrap();
    assert_eq!(endpoint.probe().await.unwrap(), EndpointState::Absent);
}
