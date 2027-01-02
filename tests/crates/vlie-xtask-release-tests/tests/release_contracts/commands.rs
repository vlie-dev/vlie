// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Native and scripted command-port contracts.

use std::process::Command;
use std::time::Duration;

use vlie_xtask_release::release::commands::{Commands, SystemCommands, capture, run};

use super::ports::{ScriptedCommands, output};

#[cfg(unix)]
fn emit(code: u8) -> Command {
    let mut command = Command::new("/bin/sh");
    command.args([
        "-c",
        &format!("printf 'payload\\n'; printf 'diagnostic\\n' >&2; exit {code}"),
    ]);
    command
}

#[cfg(windows)]
fn emit(code: u8) -> Command {
    let mut command = Command::new("cmd.exe");
    command.args([
        "/d",
        "/c",
        &format!("echo payload&echo diagnostic 1>&2&exit /b {code}"),
    ]);
    command
}

fn contract(io: &mut impl Commands, timeout: Option<Duration>) {
    for code in [0, 7] {
        let result = io.output(&mut emit(code), timeout).unwrap();
        assert_eq!(result.status.code(), Some(i32::from(code)));
        assert_eq!(String::from_utf8(result.stdout).unwrap().trim(), "payload");
        assert_eq!(
            String::from_utf8(result.stderr).unwrap().trim(),
            "diagnostic"
        );
        assert_eq!(
            io.status(&mut emit(code), timeout).unwrap().code(),
            Some(i32::from(code))
        );
    }
}

#[test]
fn native_and_scripted_command_ports_preserve_output_and_exit_status() {
    for timeout in [None, Some(Duration::from_secs(15))] {
        contract(&mut SystemCommands, timeout);
        let mut scripted = ScriptedCommands::new(
            [0, 0, 7, 7].map(|code| output(code, "payload\n", "diagnostic\n")),
        );
        contract(&mut scripted, timeout);
        assert_eq!(scripted.calls().len(), 4);
        for (index, call) in scripted.calls().iter().enumerate() {
            assert_eq!(call.timeout, timeout);
            assert_eq!(call.capture, index % 2 == 0);
        }
    }
}

#[test]
fn native_command_helpers_distinguish_spawn_failure_nonzero_exit_and_utf8_output() {
    assert_eq!(
        capture(&mut SystemCommands, &mut emit(0)).unwrap(),
        "payload"
    );
    assert!(
        capture(&mut SystemCommands, &mut emit(7))
            .unwrap_err()
            .to_string()
            .contains("failed")
    );
    assert!(
        run(&mut SystemCommands, "operation", &mut emit(7))
            .unwrap_err()
            .to_string()
            .contains("operation failed")
    );
    run(&mut SystemCommands, "operation", &mut emit(0)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    for timeout in [None, Some(Duration::from_secs(15))] {
        let mut missing = Command::new(dir.path().join("missing-executable"));
        assert!(SystemCommands.status(&mut missing, timeout).is_err());
        let mut missing = Command::new(dir.path().join("missing-executable"));
        assert!(SystemCommands.output(&mut missing, timeout).is_err());
    }
    let mut never = Command::new(dir.path().join("missing-executable"));
    for error in [
        SystemCommands
            .status(&mut never, Some(Duration::MAX))
            .unwrap_err(),
        SystemCommands
            .output(&mut never, Some(Duration::MAX))
            .unwrap_err(),
    ] {
        assert!(error.to_string().contains("timeout is out of range"));
    }
}

#[cfg(unix)]
#[test]
fn native_command_deadline_terminates_running_children_and_bounds_inherited_pipes() {
    let deadline = Some(Duration::from_millis(100));
    for capture_stdout in [false, true] {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "exec sleep 60"]);
        let error = if capture_stdout {
            SystemCommands.output(&mut command, deadline).unwrap_err()
        } else {
            SystemCommands.status(&mut command, deadline).unwrap_err()
        };
        assert!(error.to_string().contains("timed out"), "{error:#}");
    }
    // The shell exits successfully but its short-lived background job has
    // inherited stdout and stderr. Capturing cannot wait for this job's EOF.
    let mut command = Command::new("/bin/sh");
    command.args(["-c", "sleep 4 & exit 0"]);
    let error = SystemCommands
        .output(&mut command, Some(Duration::from_secs(1)))
        .unwrap_err();
    assert!(error.to_string().contains("timed out"), "{error:#}");
}
