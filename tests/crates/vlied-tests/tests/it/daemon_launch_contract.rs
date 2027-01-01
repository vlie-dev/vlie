// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::process::{Command, Stdio};
use std::time::Instant;
use vlie_ipc::Endpoint;
use vlied::daemon::launch::wait_until_live;

#[test]
fn startup_reports_early_exit_and_expired_deadline() {
    let _cache = crate::engine_test_cache();
    const CHILD: &str = "VLIE_TEST_STARTUP_CHILD";
    if let Ok(mode) = std::env::var(CHILD) {
        if mode == "wait" {
            use std::io::Read as _;
            std::io::stdin().read_to_end(&mut Vec::new()).unwrap();
        }
        return;
    }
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
    let endpoint =
        Endpoint::in_directory("startup-test", &dir.path().canonicalize().unwrap()).unwrap();
    endpoint.create_run_dir().unwrap();
    let child = |mode: &str| {
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "daemon_launch_contract::startup_reports_early_exit_and_expired_deadline",
            ])
            .env(CHILD, mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut exited = child("exit");
    exited.wait().unwrap();
    let error = runtime
        .block_on(wait_until_live(&endpoint, &mut exited, Instant::now()))
        .unwrap_err();
    assert!(error.to_string().contains("it ended with"), "{error}");
    let mut waiting = child("wait");
    let error = runtime
        .block_on(wait_until_live(&endpoint, &mut waiting, Instant::now()))
        .unwrap_err();
    waiting.wait().unwrap();
    assert!(
        error.to_string().contains("it didn't listen in time"),
        "{error}"
    );
    assert!(
        error
            .to_string()
            .contains(&vlie::daemon::log_path(&endpoint).display().to_string()),
        "{error}"
    );
}
