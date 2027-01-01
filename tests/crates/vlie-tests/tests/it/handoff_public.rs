// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use proptest::prelude::*;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use vlie::daemon::RequestId;
use vlie::handoff::{Handoff, mismatch};

fn args(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

/// REQ-0768: what the client states, the engine reads back, and the user's
/// command line stays whole.
#[test]
fn a_handoff_round_trips_ahead_of_the_command_line() {
    let handoff = Handoff {
        client_build_id: Some("1.0+abc.debug.store1".to_owned()),
        client_process: Some(7),
        interrupt_event: Some(92),
        daemon_process: Some(4),
        daemon_log: Some(PathBuf::from("/state/vlie/a b.log")),
        umask: Some(0o027),
        stdout_terminal: Some(true),
        stderr_terminal: Some(true),
        request_id: RequestId::parse("abc-123-1"),
    };
    let mut line = handoff.to_args();
    line.extend(args(&["check", "--client-process=1"]));

    assert_eq!(Handoff::take(&mut line), handoff);
    assert_eq!(line, args(&["check", "--client-process=1"]));
}

#[test]
fn a_malformed_handoff_stays_on_the_command_line() {
    let mut line = args(&["--client-process=x", "check"]);

    assert_eq!(Handoff::take(&mut line), Handoff::default());
    assert_eq!(line.len(), 2);
}

#[test]
fn mismatch_and_broken_installation_name_path_and_builds() {
    let msg = mismatch(Path::new("/opt/vlied"), "1.0+aaa", "1.0+bbb");
    assert!(msg.contains("/opt/vlied"), "{msg}");
    assert!(msg.contains("1.0+aaa"), "{msg}");
    assert!(msg.contains("1.0+bbb"), "{msg}");
    assert!(msg.starts_with("vlie: broken installation:"), "{msg}");
}

#[cfg(unix)]
#[test]
fn daemon_log_handoff_preserves_non_unicode_bytes() {
    use std::os::unix::ffi::OsStringExt as _;

    let raw = PathBuf::from(OsString::from_vec(vec![b'/', b't', b'm', b'p', b'/', 0xff]));
    let handoff = Handoff {
        daemon_log: Some(raw.clone()),
        ..Handoff::default()
    };
    let mut line = handoff.to_args();
    assert_eq!(Handoff::take(&mut line).daemon_log, Some(raw));
    assert!(line.is_empty());
}

proptest! {
    #[test]
    fn handoff_to_args_and_take_round_trip(
        client_build_id in proptest::option::of("[A-Za-z0-9.+_-]{0,48}"),
        client_process in proptest::option::of(any::<usize>()),
        interrupt_event in proptest::option::of(any::<usize>()),
        daemon_process in proptest::option::of(any::<u32>()),
        daemon_log in proptest::option::of(proptest::collection::vec(1u8..=255u8, 0..32)),
        umask in proptest::option::of(any::<u32>()),
        stdout_terminal in proptest::option::of(any::<bool>()),
        stderr_terminal in proptest::option::of(any::<bool>()),
        request_id in proptest::option::of("[A-Za-z0-9_-]{1,32}"),
        trailing in proptest::collection::vec("[a-z0-9_./-]{1,16}", 0..4),
    ) {
        let daemon_log = daemon_log.map(|bytes| {
            #[cfg(unix)]
            {
                use std::os::unix::ffi::OsStringExt as _;
                PathBuf::from(OsString::from_vec(bytes))
            }
            #[cfg(not(unix))]
            {
                PathBuf::from(String::from_utf8_lossy(&bytes).into_owned())
            }
        });
        let handoff = Handoff {
            client_build_id,
            client_process,
            interrupt_event,
            daemon_process,
            daemon_log,
            umask,
            stdout_terminal,
            stderr_terminal,
            request_id: request_id.and_then(|s| RequestId::parse(&s)),
        };
        let mut rest: Vec<OsString> = vec![OsString::from("check")];
        rest.extend(trailing.into_iter().map(OsString::from));
        let mut line = handoff.to_args();
        line.extend(rest.iter().cloned());
        prop_assert_eq!(Handoff::take(&mut line), handoff);
        prop_assert_eq!(line, rest);
    }
}
