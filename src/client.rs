// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Running a command through the user's daemon (`SPC-0755`): which commands
//! use one, what a call tells it, and what the client reports when it ends.

mod connect;
mod management;
pub(crate) use management::manage;
mod relay;

use std::ffi::{OsStr, OsString};
use std::io::Write as _;
use std::path::Path;

use vlie::cli::{Cli, Commands};
use vlie::daemon::{Call, Method};
use vlie::terminal::TerminalState;

use self::connect::Unavailable;
use self::relay::End;
use crate::engine;

/// Set to run every command without a daemon, as `--no-daemon` does.
const NO_DAEMON_VAR: &str = "VLIE_NO_DAEMON";

/// Names a daemon elsewhere, in place of a local one.
const ADDRESS_VAR: &str = "VLIE_DAEMON_ADDR";

/// How the daemon runs a command, and what the client does meanwhile.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Forwarding {
    method: Method,
    /// Whether the command reads standard input. The client reads its own only
    /// then, because it may belong to the script around it.
    reads_input: bool,
    /// Whether an interrupt is the command's normal end, as a watch's is.
    ends_on_interrupt: bool,
    /// Whether a closed protocol output is an I/O failure instead of SIGPIPE.
    reports_broken_pipe: bool,
}

impl Forwarding {
    /// How `cli` goes through a daemon, or `None` for a command that runs
    /// without one: the caller opted out, or it does too little to need one.
    pub(crate) fn of(cli: &Cli) -> Option<Self> {
        // Set to anything, it says that no daemon is to be started here.
        let elsewhere = std::env::var_os(ADDRESS_VAR).is_some();
        if cli.no_daemon || opts_out(std::env::var_os(NO_DAEMON_VAR).as_deref()) || elsewhere {
            return None;
        }
        Self::of_command(cli.command.as_ref()?)
    }

    fn of_command(command: &Commands) -> Option<Self> {
        let forwarding = |method, reads_input, ends_on_interrupt| {
            Some(Self {
                method,
                reads_input,
                ends_on_interrupt,
                reports_broken_pipe: false,
            })
        };
        match command {
            Commands::Check { watch, .. } => forwarding(Method::Command, false, *watch),
            Commands::Bench {
                scenario: vlie::cli::BenchScenario::Query { .. },
            } => forwarding(Method::Command, false, false),
            Commands::Fmt { stdin, .. } => forwarding(Method::Command, *stdin, false),
            Commands::Mcp { .. } => Some(Self {
                method: Method::Command,
                reads_input: true,
                ends_on_interrupt: false,
                reports_broken_pipe: true,
            }),
            Commands::Run { .. }
            | Commands::Eval { .. }
            | Commands::Sync { .. }
            | Commands::Trust { .. } => forwarding(Method::Command, false, false),
            Commands::Lsp {
                settings_schema: false,
            } => forwarding(Method::Lsp, true, false),
            Commands::Lsp {
                settings_schema: true,
            }
            | Commands::Daemon { .. }
            | Commands::Init { .. }
            | Commands::Doctor { .. }
            | Commands::Version { .. }
            | Commands::Bench { .. }
            | Commands::PanicProbe { .. } => None,
        }
    }

    /// The exit code of a run that failed on the client's side: `1` for a
    /// language server, whose protocol gives it, and `2` for any other.
    fn failed(self) -> i32 {
        match self.method {
            Method::Lsp | Method::LspReconnect => 1,
            Method::Command => 2,
        }
    }
}

/// Whether the value of [`NO_DAEMON_VAR`] turns the daemon off. Empty and `0`
/// leave it on.
fn opts_out(value: Option<&OsStr>) -> bool {
    value.is_some_and(|value| !value.is_empty() && value != "0")
}

/// Runs the command line `args`, without the program name, in the daemon,
/// which it starts when none runs (`REQ-0761`).
///
/// Returns the exit code, or `None` when no daemon ran any of it, so the
/// caller runs it without one. `quiet` keeps the reason to itself.
pub(crate) fn run(
    args: &[OsString],
    forwarding: Forwarding,
    terminal: TerminalState,
    quiet: bool,
) -> Option<i32> {
    // Read before the runtime or any other thread exists.
    let umask = vlie::daemon::umask();
    // A broken installation or a missing working directory is reported by the
    // run without a daemon, which meets the same failure. A running daemon says
    // nothing about the engine beside this client, which it may have to start
    // (REQ-0768).
    let engine = engine::sibling().ok()?;
    engine::check_build(&engine).ok()?;
    let call = Call {
        engine: engine.clone().into_os_string(),
        args: args.to_vec(),
        directory: std::env::current_dir().ok()?.into_os_string(),
        environment: std::env::vars_os().collect(),
        umask,
        stdout_terminal: terminal.stdout_tty,
        one_stream: outputs_are_one_file(),
    };
    match through_daemon(&engine, &call, forwarding) {
        Ok(End::Exited(code)) => Some(code),
        #[cfg(unix)]
        Ok(End::Signaled(signal)) => Some(die(signal)),
        Ok(End::Failed(message)) => {
            report(&message);
            Some(forwarding.failed())
        }
        Ok(End::Unstarted(reason)) | Err(Unavailable(reason)) => {
            if !quiet {
                report(&format!(
                    "vlie: running without the daemon, which is unavailable: {reason}"
                ));
            }
            None
        }
    }
}

fn through_daemon(engine: &Path, call: &Call, forwarding: Forwarding) -> Result<End, Unavailable> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(Unavailable::from)?;
    let end = runtime.block_on(async {
        let channel = connect::connect(engine).await?;
        Ok(if forwarding.method.is_lsp() {
            relay::relay_lsp(channel, engine, call, forwarding).await
        } else {
            relay::relay(channel, call, forwarding).await
        })
    });
    runtime.shutdown_background();
    end
}

/// Ends this process by `signal`, which ended the call, so the caller's shell
/// sees what it would without a daemon. Returns the shell's exit code for that
/// signal should the process outlive it.
#[cfg(unix)]
fn die(signal: i32) -> i32 {
    // It fails only for a signal the platform doesn't know.
    let _ = signal_hook::low_level::emulate_default_handler(signal);
    128 + signal
}

/// A broken stderr must not turn the exit code into a panic.
fn report(line: &str) {
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// Whether standard output and standard error lead to one open file, pipe or
/// terminal.
#[cfg(unix)]
fn outputs_are_one_file() -> bool {
    use std::fs::File;
    use std::os::fd::{AsFd, BorrowedFd};
    use std::os::unix::fs::MetadataExt as _;

    let identity = |stream: BorrowedFd<'_>| {
        let metadata = File::from(stream.try_clone_to_owned()?).metadata()?;
        std::io::Result::Ok((metadata.dev(), metadata.ino()))
    };
    let stdout = identity(std::io::stdout().as_fd());
    let stderr = identity(std::io::stderr().as_fd());
    matches!((stdout, stderr), (Ok(stdout), Ok(stderr)) if stdout == stderr)
}

#[cfg(windows)]
fn outputs_are_one_file() -> bool {
    vlie::handoff::console::outputs_are_one()
}

/// Inspect the current build's daemon without starting one.
pub(crate) fn daemon_state() -> &'static str {
    if std::env::var_os(ADDRESS_VAR).is_some() {
        return "remote";
    }
    let Ok(endpoint) = vlie::daemon::endpoint() else {
        return "unknown";
    };
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return "unknown";
    };
    match runtime.block_on(connect::running(&endpoint)) {
        Ok(Some(_)) => "local",
        Ok(None) => "none",
        Err(_) => "unknown",
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser as _;

    use super::*;

    fn forwarding(args: &[&str]) -> Option<Forwarding> {
        let cli = Cli::try_parse_from(args).expect("a valid command line");
        Forwarding::of_command(cli.command.as_ref().expect("a command"))
    }

    /// Input that belongs to the surrounding script, as in
    /// `while read f; do vlie check "$f"; done`, stays unread.
    #[test]
    fn only_a_command_that_reads_input_takes_it() {
        for (args, reads_input) in [
            (&["vlie", "check"][..], false),
            (&["vlie", "fmt"], false),
            (&["vlie", "fmt", "--stdin", "--language", "java"], true),
            (&["vlie", "run", "deprecated-callers"], false),
            (&["vlie", "eval", "1"], false),
            (&["vlie", "sync"], false),
            (&["vlie", "trust"], false),
            (&["vlie", "lsp"], true),
            (&["vlie", "mcp"], true),
        ] {
            let forwarding = forwarding(args).unwrap_or_else(|| panic!("{args:?} is forwarded"));
            assert_eq!(forwarding.reads_input, reads_input, "{args:?}");
        }
    }

    #[test]
    fn a_command_without_analysis_starts_no_daemon() {
        for args in [
            &["vlie", "init"][..],
            &["vlie", "doctor"],
            &["vlie", "version"],
            &["vlie", "lsp", "--settings-schema"],
        ] {
            assert_eq!(forwarding(args), None, "{args:?}");
        }
    }

    /// REQ-0762.
    #[test]
    fn the_variable_opts_out_unless_empty_or_zero() {
        for (value, off) in [
            (None, false),
            (Some(""), false),
            (Some("0"), false),
            (Some("1"), true),
            (Some("true"), true),
        ] {
            assert_eq!(opts_out(value.map(OsStr::new)), off, "{value:?}");
        }
    }
}
