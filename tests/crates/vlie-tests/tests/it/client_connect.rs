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
