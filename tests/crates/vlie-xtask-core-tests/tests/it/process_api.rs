// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use vlie_test_mocks::xtask_external::ScriptedCalls;
use vlie_xtask_core::process::find_in_path;

#[test]
fn executable_search_checks_candidates_in_path_order() {
    let paths = std::env::join_paths(["first", "second", "third"]).unwrap();
    let mut calls = ScriptedCalls::new([false, true]);
    let executable = find_in_path("tool", &paths, ".EXE", |candidate| {
        calls.call(candidate.to_path_buf()).unwrap()
    });
    let executable_name = if cfg!(windows) { "tool.EXE" } else { "tool" };
    assert_eq!(
        executable,
        Some(PathBuf::from("second").join(executable_name))
    );
    assert_eq!(
        calls.calls(),
        [
            PathBuf::from("first").join(executable_name),
            PathBuf::from("second").join(executable_name)
        ]
    );
}

#[test]
fn executable_search_reports_no_candidate() {
    let paths = std::env::join_paths(["first", "second"]).unwrap();
    let mut calls = ScriptedCalls::new([false, false]);
    assert_eq!(
        find_in_path("absent", &paths, ".EXE", |candidate| {
            calls.call(candidate.to_path_buf()).unwrap()
        }),
        None
    );
    assert_eq!(calls.calls().len(), 2);
}

#[cfg(windows)]
#[test]
fn executable_search_accepts_case_insensitive_extension() {
    let paths = std::env::join_paths(["first"]).unwrap();
    let mut calls = ScriptedCalls::new([true]);
    let result = find_in_path("tool.exe", &paths, ";.EXE;.CMD;", |candidate| {
        calls.call(candidate.to_path_buf()).unwrap()
    });
    assert_eq!(result, Some(PathBuf::from("first").join("tool.exe")));
    assert_eq!(calls.calls().len(), 1);
}

#[test]
fn a_completed_process_wins_even_at_its_deadline() {
    use vlie_test_mocks::xtask_wait::{ScriptedWait, WaitEvent};
    use vlie_xtask_core::process::wait;

    let mut context = ScriptedWait::new([Ok(Some(7))], []);
    assert_eq!(wait(&mut context).unwrap(), 7);
    assert_eq!(context.events(), [WaitEvent::Poll]);
}

#[test]
fn bounded_wait_clamps_backoff_to_the_deadline_and_kills_then_reaps() {
    use std::time::Duration;
    use vlie_test_mocks::xtask_wait::{ScriptedWait, WaitEvent};
    use vlie_xtask_core::process::wait;

    let millis = Duration::from_millis;
    let mut context = ScriptedWait::<i32>::new(
        [Ok(None), Ok(None), Ok(None), Ok(None)],
        [
            Some(millis(100)),
            Some(millis(90)),
            Some(millis(1)),
            Some(Duration::ZERO),
        ],
    );
    assert!(
        wait(&mut context)
            .unwrap_err()
            .to_string()
            .contains("timed out")
    );
    assert_eq!(
        context.events(),
        [
            WaitEvent::Poll,
            WaitEvent::Remaining,
            WaitEvent::Sleep(millis(1)),
            WaitEvent::Poll,
            WaitEvent::Remaining,
            WaitEvent::Sleep(millis(2)),
            WaitEvent::Poll,
            WaitEvent::Remaining,
            WaitEvent::Sleep(millis(1)),
            WaitEvent::Poll,
            WaitEvent::Remaining,
            WaitEvent::Terminate
        ]
    );
}

#[test]
fn a_poll_error_is_returned_without_waiting() {
    use std::io;
    use vlie_test_mocks::xtask_wait::{ScriptedWait, WaitEvent};
    use vlie_xtask_core::process::wait;

    let mut context = ScriptedWait::<i32>::new([Err(io::Error::other("poll failed"))], []);
    assert_eq!(wait(&mut context).unwrap_err().to_string(), "poll failed");
    assert_eq!(context.events(), [WaitEvent::Poll]);
}

#[test]
fn completed_channel_messages_win_at_deadline_without_waiting() {
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::{Duration, Instant};
    use vlie_xtask_core::process::receive_until;

    let (sender, receiver) = mpsc::channel();
    sender.send(7).unwrap();
    sender.send(8).unwrap();
    let past = Instant::now() - Duration::from_secs(1);
    assert_eq!(receive_until(&receiver, past), Ok(7));
    assert_eq!(receive_until(&receiver, Instant::now()), Ok(8));
    assert_eq!(
        receive_until(&receiver, past),
        Err(RecvTimeoutError::Timeout)
    );
    sender.send(9).unwrap();
    drop(sender);
    assert_eq!(receive_until(&receiver, past), Ok(9));
    assert_eq!(
        receive_until(&receiver, past),
        Err(RecvTimeoutError::Disconnected)
    );
}
