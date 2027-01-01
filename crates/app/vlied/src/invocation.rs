// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The forms the engine can be started in (`SPC-0750`).

use std::ffi::OsString;
use std::path::PathBuf;

use vlie::handoff::Handoff;

use crate::BUILD_ID;
use crate::daemon::SERVE_ARG;
use crate::streams::{emit, report};
use vlied_logging::log::RELAY_ARG;
use vlied_transport::listen::{Listen, RootPolicy};

/// The engine's own line when it is started without a command to run.
const USAGE: &str = concat!(
    "usage: vlied --oneshot <command> ... | ",
    "vlied --background [--listen <addr> [--token-file <path>]] ",
    "[--allow-root <dir>] [--token-root <dir>] [--allow-library-root <dir>] | ",
    "vlied --foreground [--verbose] [--log-format json] ",
    "[--listen <addr> [--token-file <path>]] ",
    "[--allow-root <dir>] [--token-root <dir>] [--allow-library-root <dir>] | ",
    "vlied --build-id | vlied --editor-protocol"
);

/// Reports [`USAGE`] and returns the exit code of a usage error.
pub(crate) fn refuse() -> i32 {
    report(format_args!("{USAGE}"));
    2
}

/// Report the editor wire contract and build identity before starting the engine.
pub(crate) fn report_editor_protocol() -> i32 {
    let identity = serde_json::json!({
        "build_id": BUILD_ID,
        "editor_protocol": vlie_lsp::protocol::EDITOR_PROTOCOL,
        "editor_features": vlie_lsp::protocol::experimental()["vlie"],
    });
    match emit(format_args!("{identity}\n")) {
        Ok(()) => 0,
        Err(code) => code,
    }
}

/// What the engine was started to do.
pub(crate) enum Invocation {
    /// Print the build identity.
    BuildId,
    /// Print the editor-facing protocol version.
    EditorProtocol,
    /// Run one command: its command line, with `vlie` as the program, and what
    /// the client states about itself.
    Oneshot(Vec<OsString>, Handoff),
    /// Start the daemon.
    Background(Handoff, Option<Listen>),
    /// Be the daemon. Only [`Background`](Self::Background) starts this form,
    /// so the usage line leaves it out.
    Serve(Option<Listen>),
    /// Copy standard input into the daemon's log. Only the daemon starts this
    /// form.
    LogRelay(PathBuf),
    /// Serve attached to the terminal.
    Foreground {
        verbose: bool,
        log_format: vlie::cli::LogFormat,
        listen: Option<Listen>,
    },
}

impl Invocation {
    /// Reads this process's arguments, or reports what is wrong with them and
    /// returns the exit code.
    pub(crate) fn of_this_process() -> Result<Self, i32> {
        let mut args: Vec<OsString> = std::env::args_os().skip(1).collect();
        let form = if args.is_empty() {
            return Err(refuse());
        } else {
            args.remove(0)
        };
        match form.to_str() {
            Some("--build-id") if args.is_empty() => Ok(Self::BuildId),
            Some("--editor-protocol") if args.is_empty() => Ok(Self::EditorProtocol),
            Some(SERVE_ARG) => Ok(Self::Serve(options(&mut args, false)?.0)),
            Some(RELAY_ARG) if args.len() == 1 => Ok(Self::LogRelay(args.remove(0).into())),
            Some("--oneshot") => {
                let handoff = Handoff::take(&mut args);
                if args.is_empty() {
                    return Err(refuse());
                }
                refuse_other_build(&handoff)?;
                // Help, usage errors and re-runs all name the command the user
                // typed, which is `vlie`'s.
                args.insert(0, OsString::from("vlie"));
                Ok(Self::Oneshot(args, handoff))
            }
            Some("--background" | "--foreground") => {
                let handoff = Handoff::take(&mut args);
                // The rest of a handoff is about a command, and there is none.
                let identity = Handoff {
                    client_build_id: handoff.client_build_id.clone(),
                    ..Handoff::default()
                };
                if handoff != identity {
                    return Err(refuse());
                }
                refuse_other_build(&handoff)?;
                let (listen, verbose, log_format) = options(&mut args, form == "--foreground")?;
                if form == "--foreground" {
                    Ok(Self::Foreground {
                        verbose,
                        log_format,
                        listen,
                    })
                } else {
                    Ok(Self::Background(handoff, listen))
                }
            }
            _ => Err(refuse()),
        }
    }
}

/// Parse the daemon listener address, bearer-token file, root grants, and
/// foreground log settings.
fn options(
    args: &mut Vec<OsString>,
    foreground: bool,
) -> Result<(Option<Listen>, bool, vlie::cli::LogFormat), i32> {
    use vlie::cli::LogFormat;
    let mut verbose = false;
    let mut log_format = LogFormat::Human;
    let mut address = None;
    let mut token_file = None;
    let mut roots = RootPolicy::default();
    let mut args = args.drain(..);
    while let Some(flag) = args.next() {
        let root_list = match flag.to_str() {
            Some("--allow-root") => Some(&mut roots.allow),
            Some("--token-root") => Some(&mut roots.token),
            Some("--allow-library-root") => Some(&mut roots.libraries),
            _ => None,
        };
        if let Some(root_list) = root_list {
            root_list.push(PathBuf::from(args.next().ok_or_else(refuse)?));
            continue;
        }
        let slot = match flag.to_str() {
            Some("--verbose") if foreground && !verbose => {
                verbose = true;
                continue;
            }
            Some("--log-format") if foreground && log_format == LogFormat::Human => {
                if args.next().is_none_or(|value| value != "json") {
                    return Err(refuse());
                }
                log_format = LogFormat::Json;
                continue;
            }
            Some("--listen") => &mut address,
            Some("--token-file") => &mut token_file,
            _ => return Err(refuse()),
        };
        if slot.is_some() {
            return Err(refuse());
        }
        *slot = Some(args.next().ok_or_else(refuse)?);
    }
    if address.is_none() && token_file.is_some() {
        return Err(refuse());
    }
    if address.is_none() && roots == RootPolicy::default() {
        return Ok((None, verbose, log_format));
    }
    Listen::new(address.as_deref(), token_file.as_deref(), roots)
        .map(|listen| (Some(listen), verbose, log_format))
        .map_err(|reason| {
            report(format_args!("vlied: the daemon didn't start: {reason}"));
            1
        })
}

/// Refuses to run for a client of another build, with the exit code of a
/// failed run. The client checked this file before starting it, and it may
/// have been replaced since (`REQ-0768`).
fn refuse_other_build(handoff: &Handoff) -> Result<(), i32> {
    let Some(client) = handoff.client_build_id.as_ref() else {
        return Ok(());
    };
    if client == BUILD_ID {
        return Ok(());
    }
    let engine = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("vlied"));
    report(format_args!(
        "{}",
        vlie::handoff::mismatch(&engine, BUILD_ID, client)
    ));
    Err(2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie::cli::LogFormat;

    #[test]
    fn foreground_options_are_order_independent_and_reject_duplicates() {
        for args in [
            &["--verbose", "--log-format", "json"][..],
            &["--log-format", "json", "--verbose"],
        ] {
            let mut args = args.iter().copied().map(OsString::from).collect();
            let (listen, verbose, format) = options(&mut args, true).unwrap();
            assert!(listen.is_none());
            assert!(verbose);
            assert_eq!(format, LogFormat::Json);
        }
        for args in [
            &["--verbose", "--verbose"][..],
            &["--log-format", "json", "--log-format", "json"],
            &["--log-format"],
            &["--log-format", "text"],
            &["--listen"],
            &["--allow-root"],
            &["--token-file", "token"],
        ] {
            let mut args = args.iter().copied().map(OsString::from).collect();
            assert!(matches!(options(&mut args, true), Err(2)));
        }
        let mut args = vec![OsString::from("--verbose")];
        assert!(matches!(options(&mut args, false), Err(2)));
    }

    #[test]
    fn options_rejects_duplicate_listen_and_token_file_and_handles_root_flags() {
        for args in [
            &[
                "--listen",
                "tcp://127.0.0.1:0",
                "--listen",
                "tcp://127.0.0.1:1",
            ][..],
            &[
                "--listen",
                "tcp://127.0.0.1:0",
                "--token-file",
                "a",
                "--token-file",
                "b",
            ][..],
            &["--token-root"][..],
            &["--allow-library-root"][..],
        ] {
            let mut args = args.iter().copied().map(OsString::from).collect();
            assert!(matches!(options(&mut args, false), Err(2)), "args rejected");
        }

        let dir = tempfile::tempdir().unwrap();
        let root_str = dir.path().to_str().unwrap();
        let token_path = dir.path().join("token");
        std::fs::write(&token_path, "secret-token\n").unwrap();
        let token_str = token_path.to_str().unwrap();

        // --allow-library-root alone is valid without a listener.
        let mut args = vec![
            OsString::from("--allow-library-root"),
            OsString::from(root_str),
        ];
        let (listen, verbose, format) = options(&mut args, false).unwrap();
        assert!(listen.is_some());
        assert!(!verbose);
        assert_eq!(format, LogFormat::Human);

        // --token-root without a TCP listener fails Listen::new with exit 1.
        let mut args = vec![OsString::from("--token-root"), OsString::from(root_str)];
        assert!(matches!(options(&mut args, false), Err(1)));

        // --token-root + --allow-library-root with a TCP listener and --token-file succeeds.
        let mut args = vec![
            OsString::from("--listen"),
            OsString::from("tcp://127.0.0.1:0"),
            OsString::from("--token-file"),
            OsString::from(token_str),
            OsString::from("--token-root"),
            OsString::from(root_str),
            OsString::from("--allow-library-root"),
            OsString::from(root_str),
        ];
        let (listen, _, _) = options(&mut args, false).unwrap();
        assert!(listen.is_some());
    }
}
