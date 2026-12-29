// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What `vlie` tells the engine it starts, ahead of the user's command line:
//! `vlied --oneshot [handoff]... <command>...` (`SPC-0750`).
//!
//! The client checks its sibling's `build_id` before it starts it, but the
//! file can be replaced in between, so the engine that runs checks the
//! client's `build_id` again (`REQ-0768`). On Windows, where the client
//! outlives the engine's start, the handoff also carries the client's process
//! and its interrupt event (`console`).
//!
//! The daemon starts its workers with the same handoff (`SPC-0755`), which
//! then carries what a worker can't see for itself: the client's umask,
//! whether the client writes to a terminal, and the daemon's own process.

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};

#[cfg(windows)]
pub mod console;

use crate::daemon::RequestId;

const BUILD_ID_ARG: &str = "--client-build-id=";
const PROCESS_ARG: &str = "--client-process=";
const EVENT_ARG: &str = "--interrupt-event=";
const DAEMON_ARG: &str = "--daemon-process=";
const LOG_ARG: &str = "--daemon-log=";
const UMASK_ARG: &str = "--client-umask=";
const TERMINAL_ARG: &str = "--client-terminal=";
const STDERR_TERMINAL_ARG: &str = "--client-stderr-terminal=";
const REQUEST_ID_ARG: &str = "--request-id=";

/// The handoff arguments of one engine run.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Handoff {
    /// The `build_id` of the client that started the engine.
    pub client_build_id: Option<String>,
    /// The handle of the client's process, inherited by the engine, on
    /// Windows.
    pub client_process: Option<usize>,
    /// The handle of the client's inherited interrupt event, on Windows.
    pub interrupt_event: Option<usize>,
    /// The process ID of the daemon a worker belongs to. The worker ends when
    /// that process does, and passes an interrupt on to the build tools it
    /// runs.
    pub daemon_process: Option<u32>,
    /// The log file of the daemon a worker belongs to, which the worker adds
    /// its session panics to. A foreground daemon has none.
    pub daemon_log: Option<PathBuf>,
    /// The file mode creation mask of the client a worker runs for, on Unix.
    pub umask: Option<u32>,
    /// Whether the client a worker runs for writes its standard output to a
    /// terminal. A worker's own is always a pipe.
    pub stdout_terminal: Option<bool>,
    /// Whether the client a worker runs for writes its standard error to a
    /// terminal. A worker's own is always a pipe.
    pub stderr_terminal: Option<bool>,
    /// Correlation identifier of the daemon request a worker executes.
    pub request_id: Option<RequestId>,
}

impl Handoff {
    /// The arguments that state the handoff.
    #[must_use]
    pub fn to_args(&self) -> Vec<OsString> {
        let id = self.client_build_id.as_ref();
        let process = self.client_process;
        let event = self.interrupt_event;
        let mut args: Vec<OsString> = id
            .map(|id| format!("{BUILD_ID_ARG}{id}"))
            .into_iter()
            .chain(process.map(|process| format!("{PROCESS_ARG}{process}")))
            .chain(event.map(|event| format!("{EVENT_ARG}{event}")))
            .chain(self.daemon_process.map(|id| format!("{DAEMON_ARG}{id}")))
            .chain(self.umask.map(|mask| format!("{UMASK_ARG}{mask}")))
            .chain(
                self.stdout_terminal
                    .map(|terminal| format!("{TERMINAL_ARG}{terminal}")),
            )
            .chain(
                self.stderr_terminal
                    .map(|terminal| format!("{STDERR_TERMINAL_ARG}{terminal}")),
            )
            .chain(
                self.request_id
                    .as_ref()
                    .map(|id| format!("{REQUEST_ID_ARG}{id}")),
            )
            .map(OsString::from)
            .collect();
        if let Some(log) = &self.daemon_log {
            // A path needn't be Unicode.
            let mut arg = OsString::from(LOG_ARG);
            arg.push(log);
            args.push(arg);
        }
        args
    }

    /// Removes the handoff arguments from the front of `args` and returns
    /// them. A malformed value is left in place for the command line's parser
    /// to reject.
    pub fn take(args: &mut Vec<OsString>) -> Self {
        let mut handoff = Self::default();
        let mut taken = 0;
        for arg in args.iter() {
            if let Some(log) = arg.as_encoded_bytes().strip_prefix(LOG_ARG.as_bytes()) {
                handoff.daemon_log = Some(path_from_encoded(arg, log.len()));
                taken += 1;
                continue;
            }
            let Some(arg) = arg.to_str() else { break };
            if let Some(id) = arg.strip_prefix(BUILD_ID_ARG) {
                handoff.client_build_id = Some(id.to_owned());
            } else if let Some(process) = arg.strip_prefix(PROCESS_ARG).and_then(|v| v.parse().ok())
            {
                handoff.client_process = Some(process);
            } else if let Some(event) = arg.strip_prefix(EVENT_ARG).and_then(|v| v.parse().ok()) {
                handoff.interrupt_event = Some(event);
            } else if let Some(id) = arg.strip_prefix(DAEMON_ARG).and_then(|v| v.parse().ok()) {
                handoff.daemon_process = Some(id);
            } else if let Some(mask) = arg.strip_prefix(UMASK_ARG).and_then(|v| v.parse().ok()) {
                handoff.umask = Some(mask);
            } else if let Some(terminal) =
                arg.strip_prefix(TERMINAL_ARG).and_then(|v| v.parse().ok())
            {
                handoff.stdout_terminal = Some(terminal);
            } else if let Some(terminal) = arg
                .strip_prefix(STDERR_TERMINAL_ARG)
                .and_then(|v| v.parse().ok())
            {
                handoff.stderr_terminal = Some(terminal);
            } else if let Some(id) = arg.strip_prefix(REQUEST_ID_ARG).and_then(RequestId::parse) {
                handoff.request_id = Some(id);
            } else {
                break;
            }
            taken += 1;
        }
        args.drain(..taken);
        handoff
    }
}

/// The last `length` encoded bytes of `arg`, which follow an ASCII prefix.
fn path_from_encoded(arg: &OsString, length: usize) -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        let bytes = arg.as_bytes();
        PathBuf::from(std::ffi::OsStr::from_bytes(&bytes[bytes.len() - length..]))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
        // The prefix is ASCII, one UTF-16 unit for each of its bytes.
        let skip = arg.as_encoded_bytes().len() - length;
        let wide: Vec<u16> = arg.encode_wide().skip(skip).collect();
        PathBuf::from(OsString::from_wide(&wide))
    }
}

/// The report of an installation whose engine can't run the command, for
/// stderr. `reason` names the engine's path.
pub fn broken_installation(reason: impl fmt::Display) -> String {
    format!(
        "vlie: broken installation: {reason}\n\
         Install vlie and vlied from the same build into one directory."
    )
}

/// Why an engine of build `engine` at `path` refuses a client of build
/// `client`.
#[must_use]
pub fn mismatch(path: &Path, engine: &str, client: &str) -> String {
    broken_installation(format_args!(
        "the engine at {} is build {engine}, and vlie is build {client}",
        path.display()
    ))
}

/// How often a worker looks whether its daemon is still there.
#[cfg(unix)]
const DAEMON_POLL: std::time::Duration = std::time::Duration::from_millis(500);

/// In the engine, follows the process that `handoff` names. On Windows that
/// is the client or the daemon, as `console::follow_client` describes.
/// Elsewhere `vlie` becomes the engine, so there is only a daemon to follow:
/// its worker ends with it, and takes the build tools it runs along.
///
/// # Errors
///
/// Fails when the waiting thread or Windows console handler cannot be installed.
pub fn follow_client(handoff: &Handoff, survives_interrupt: bool) -> std::io::Result<()> {
    #[cfg(windows)]
    return console::follow_client(handoff, survives_interrupt);
    #[cfg(unix)]
    {
        // The daemon signals its workers, which end or not as for a terminal.
        let _ = survives_interrupt;
        if let Some(daemon) = handoff.daemon_process {
            std::thread::Builder::new()
                .name("daemon".to_owned())
                .spawn(move || follow_daemon(daemon))?;
        }
        Ok(())
    }
}

/// Waits until this process's parent is no longer `daemon`, then ends its
/// process group, which the daemon gave it.
#[cfg(unix)]
fn follow_daemon(daemon: u32) {
    while std::os::unix::process::parent_id() == daemon {
        std::thread::sleep(DAEMON_POLL);
    }
    // It fails only without the right to signal the group, and this process
    // is in it.
    let _ = rustix::process::kill_current_process_group(rustix::process::Signal::TERM);
}

/// Whether the client reported an interrupt the engine may not have received
/// itself. Always `false` outside Windows.
#[must_use]
pub fn client_interrupted() -> bool {
    #[cfg(windows)]
    return console::client_interrupted();
    #[cfg(not(windows))]
    false
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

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
}
