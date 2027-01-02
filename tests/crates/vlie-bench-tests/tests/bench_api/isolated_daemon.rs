// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;

use std::path::Path;
#[cfg(unix)]
use std::time::Duration;
use vlie_bench::bench::isolated_daemon::IsolatedDaemon;

#[test]
fn a_daemon_no_command_reached_needs_no_stop() {
    let daemon = IsolatedDaemon::new(Path::new("/nonexistent/vlie")).unwrap();
    daemon.stop().unwrap();
}

/// `false` and `yes` stand in for a binary whose `daemon stop` fails and
/// one where it never returns.
#[cfg(unix)]
#[test]
fn a_daemon_that_does_not_stop_is_an_error_within_the_limit() {
    let failing = IsolatedDaemon::new(Path::new("false")).unwrap();
    let _ = failing.command();
    let error = failing.stop().unwrap_err();
    assert!(error.to_string().contains("failed with"), "{error:#}");

    let hanging = IsolatedDaemon::new(Path::new("yes")).unwrap();
    let _ = hanging.command();
    let error = hanging.stop_within(Duration::from_millis(100)).unwrap_err();
    assert!(error.to_string().contains("didn't stop"), "{error:#}");
}

#[test]
fn a_command_reaches_only_the_benchmark_s_own_daemon() {
    let daemon = IsolatedDaemon::new(Path::new("/nonexistent/vlie")).unwrap();
    let command = daemon.command();
    let envs: Vec<(&OsStr, Option<&OsStr>)> = command.get_envs().collect();
    for removed in [
        "VLIE_NO_DAEMON",
        "VLIE_DAEMON_ADDRESS",
        "VLIE_DAEMON_ADDR",
        "VLIE_DAEMON_IDLE_SECS",
        "VLIE_DAEMON_LOG_LEVEL",
        "VLIE_DAEMON_MAX_MEMORY_MB",
        "VLIE_DAEMON_PRESSURE_FILE",
        "VLIE_DAEMON_TOKEN",
        "VLIE_DAEMON_TOKEN_FILE",
        "VLIE_PATH_MAP",
    ] {
        assert!(
            envs.contains(&(OsStr::new(removed), None)),
            "expected {removed} to be removed: {envs:?}"
        );
    }
    for (set, value) in [
        ("VLIE_DAEMON_DIR", daemon.directory().as_os_str()),
        ("VLIE_DAEMON_ENABLED", OsStr::new("true")),
        ("VLIE_DAEMON_IDLE_TIMEOUT_SECS", OsStr::new("600")),
    ] {
        assert!(
            envs.contains(&(OsStr::new(set), Some(value))),
            "expected {set} to be {value:?}: {envs:?}"
        );
    }
}
