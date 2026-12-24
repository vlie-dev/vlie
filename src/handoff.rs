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

use std::ffi::OsString;
use std::fmt;
use std::path::Path;

#[cfg(windows)]
pub mod console;

const BUILD_ID_ARG: &str = "--client-build-id=";
const PROCESS_ARG: &str = "--client-process=";
const EVENT_ARG: &str = "--interrupt-event=";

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
}

impl Handoff {
    /// The arguments that state the handoff.
    #[must_use]
    pub fn to_args(&self) -> Vec<OsString> {
        let id = self.client_build_id.as_ref();
        let process = self.client_process;
        let event = self.interrupt_event;
        id.map(|id| format!("{BUILD_ID_ARG}{id}"))
            .into_iter()
            .chain(process.map(|process| format!("{PROCESS_ARG}{process}")))
            .chain(event.map(|event| format!("{EVENT_ARG}{event}")))
            .map(OsString::from)
            .collect()
    }

    /// Removes the handoff arguments from the front of `args` and returns
    /// them. A malformed number is left in place for the command line's parser
    /// to reject.
    pub fn take(args: &mut Vec<OsString>) -> Self {
        let mut handoff = Self::default();
        let mut taken = 0;
        for arg in args.iter() {
            let Some(arg) = arg.to_str() else { break };
            if let Some(id) = arg.strip_prefix(BUILD_ID_ARG) {
                handoff.client_build_id = Some(id.to_owned());
            } else if let Some(process) = arg.strip_prefix(PROCESS_ARG).and_then(|v| v.parse().ok())
            {
                handoff.client_process = Some(process);
            } else if let Some(event) = arg.strip_prefix(EVENT_ARG).and_then(|v| v.parse().ok()) {
                handoff.interrupt_event = Some(event);
            } else {
                break;
            }
            taken += 1;
        }
        args.drain(..taken);
        handoff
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

/// In the engine, follows the client that `handoff` names, as
/// `console::follow_client` describes. Does nothing outside Windows, where
/// `vlie` becomes the engine.
///
/// # Errors
///
/// Fails when the waiting thread can't start.
pub fn follow_client(handoff: &Handoff, survives_interrupt: bool) -> std::io::Result<()> {
    #[cfg(windows)]
    return console::follow_client(handoff, survives_interrupt);
    #[cfg(not(windows))]
    {
        let _ = (handoff, survives_interrupt);
        Ok(())
    }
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
}
