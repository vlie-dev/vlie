// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Running a command through the user's daemon (`SPC-0755`): which commands
//! use one, what a call tells it, and what the client reports when it ends.

mod connect;
mod management;
pub(crate) use management::manage;
mod relay;

use std::ffi::OsString;
use std::io::Write as _;
use std::path::Path;
use std::sync::LazyLock;

use vlie::cli::{Cli, Commands, LogFormat};
use vlie::daemon::{self, Call, Method, RequestId};
use vlie::terminal::TerminalState;
use vlie_ipc::Address;

use self::connect::Unavailable;
use self::relay::End;
use crate::engine;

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
        let forwarding = Self::of_command(cli.command.as_ref()?)?;
        if cli.no_daemon || daemon_config().enabled == Some(false) {
            return None;
        }
        Some(forwarding)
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
            // It reads only the configuration, so no daemon is worth starting.
            Commands::Check(check) if check.list_groups => None,
            Commands::Check(check) => forwarding(
                Method::Command,
                check.stdin || check.overlay.iter().any(|(_, file)| file == Path::new("-")),
                check.watch,
            ),
            Commands::Bench {
                scenario: vlie::cli::BenchScenario::Query { .. },
            } => forwarding(Method::Command, false, false),
            Commands::Fmt { stdin, .. } => forwarding(Method::Command, *stdin, false),
            Commands::Fix { .. } => forwarding(Method::Command, false, false),
            Commands::Mcp { .. } => Some(Self {
                method: Method::Command,
                reads_input: true,
                ends_on_interrupt: false,
                reports_broken_pipe: true,
            }),
            Commands::Run { .. }
            | Commands::Eval { .. }
            | Commands::Def(_)
            | Commands::TypeDef(_)
            | Commands::Impls(_)
            | Commands::Refs(_)
            | Commands::Hierarchy { .. }
            | Commands::Symbols(_)
            | Commands::Outline(_)
            | Commands::Hover(_)
            | Commands::TypeAt(_)
            | Commands::Sync { .. }
            | Commands::Trust { .. } => forwarding(Method::Command, false, false),
            Commands::Lsp {
                settings_schema: false,
            } => forwarding(Method::Lsp, true, false),
            Commands::Lsp {
                settings_schema: true,
            }
            | Commands::Daemon { .. }
            | Commands::Agent { .. }
            | Commands::Rename { .. }
            | Commands::Init { .. }
            | Commands::Doctor { .. }
            | Commands::Refactor { .. }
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

/// What the user file and the environment say about the daemon, read once so
/// that a warning about them is printed once.
fn daemon_config() -> &'static vlie_config::DaemonConfig {
    static CONFIG: LazyLock<vlie_config::DaemonConfig> =
        LazyLock::new(|| vlie_config::DaemonConfig::effective(|warning| report(&warning)));
    &CONFIG
}

/// The daemon `flag`, the environment or else the user configuration names, in
/// place of the local one. Set to anything, even nothing, it says that no
/// daemon is to be started here.
pub(crate) fn address(flag: Option<&str>) -> Option<String> {
    flag.map(str::to_owned)
        .or_else(|| daemon_config().address.clone())
}

/// Runs the command line `args`, without the program name, in the daemon at
/// `address`. Nothing is started here, and the command runs nowhere else.
pub(crate) fn run_at(
    address: &str,
    token_file: Option<&Path>,
    path_map: &[String],
    args: &[OsString],
    forwarding: Forwarding,
    terminal: TerminalState,
) -> i32 {
    match at_address(address, token_file, path_map, args, forwarding, terminal) {
        Ok(code) => code,
        Err(message) => {
            report(&message);
            forwarding.failed()
        }
    }
}

fn at_address(
    address: &str,
    token_file: Option<&Path>,
    path_map: &[String],
    args: &[OsString],
    forwarding: Forwarding,
    terminal: TerminalState,
) -> Result<i32, String> {
    let address: Address = address
        .parse()
        .map_err(|e: vlie_ipc::InvalidAddress| format!("vlie: {e}"))?;
    let unreachable = |e: String| format!("vlie: cannot connect to the daemon at {address}: {e}");
    let token = vlie::daemon::token(token_file).map_err(|e| unreachable(e.to_string()))?;
    let directory = std::env::current_dir().map_err(|e| unreachable(e.to_string()))?;
    let mut call = call_at(args, path_map, directory.into_os_string(), terminal);
    call.no_release_check = forwarding.method.is_lsp() && !vlie_config::release::enabled();
    let runtime = runtime().map_err(|e| unreachable(e.to_string()))?;
    let end = runtime.block_on(async {
        let channel = vlie_ipc::connect_at(&address, vlie::BUILD_ID, token.as_ref()).await?;
        let lost = format!(" at {address}");
        Ok(relay::relay(channel, &call, forwarding, &lost).await)
    });
    runtime.shutdown_background();
    let end = end.map_err(|e: vlie_ipc::Error| format_connect_error(&address, &e))?;
    match end {
        End::Exited(code) => Ok(code),
        #[cfg(unix)]
        End::Signaled(signal) => Ok(die(signal)),
        End::Failed(message) => Err(message),
        End::Unstarted(reason) => Err(format!(
            "vlie: the daemon at {address} didn't start the command: {reason}"
        )),
    }
}

/// Formats a remote daemon connection failure with token guidance where relevant.
fn format_connect_error(address: &Address, error: &vlie_ipc::Error) -> String {
    let detail = match error {
        vlie_ipc::Error::Closed => format!("{error}; is the token right?"),
        vlie_ipc::Error::NoToken => {
            format!("{error} in {} or --token-file", vlie::daemon::TOKEN_VAR)
        }
        other => other.to_string(),
    };
    format!("vlie: cannot connect to the daemon at {address}: {detail}")
}

/// The call a daemon at an address gets: nothing of this process but what
/// means the same there.
fn call_at(
    args: &[OsString],
    path_map: &[String],
    directory: OsString,
    terminal: TerminalState,
) -> Call {
    Call {
        request_id: RequestId::generate(),
        client_pid: std::process::id(),
        engine: OsString::new(),
        args: args.to_vec(),
        path_map: path_map.to_vec(),
        directory,
        environment: Vec::new(),
        umask: None,
        // The daemon doesn't see this process's `NO_COLOR`.
        stdout_terminal: terminal.stdout_tty && !terminal.no_color,
        stderr_terminal: terminal.stderr_tty,
        one_stream: outputs_are_one_file(),
        no_release_check: false,
    }
}

/// Runs the command line `args`, without the program name, in the daemon,
/// which it starts when none runs (`REQ-0761`).
///
/// Returns the exit code, or `None` when no daemon ran any of it, so the
/// caller runs it without one. `quiet` keeps the reason to itself.
pub(crate) fn run(
    args: &[OsString],
    path_map: &[String],
    forwarding: Forwarding,
    terminal: TerminalState,
    quiet: bool,
    log_format: LogFormat,
) -> Option<i32> {
    // Read before the runtime or any other thread exists.
    let umask = daemon::umask();
    // A broken installation or a missing working directory is reported by the
    // run without a daemon, which meets the same failure. A running daemon says
    // nothing about the engine beside this client, which it may have to start
    // (REQ-0768).
    let engine = engine::sibling().ok()?;
    engine::check_build(&engine).ok()?;
    init_client_log(log_format);
    let call = Call {
        request_id: RequestId::generate(),
        client_pid: std::process::id(),
        engine: engine.clone().into_os_string(),
        args: args.to_vec(),
        path_map: path_map.to_vec(),
        directory: std::env::current_dir().ok()?.into_os_string(),
        environment: std::env::vars_os()
            .filter(|(name, _)| name != vlie::daemon::TOKEN_VAR)
            .collect(),
        umask,
        stdout_terminal: terminal.stdout_tty,
        stderr_terminal: terminal.stderr_tty,
        one_stream: outputs_are_one_file(),
        no_release_check: forwarding.method.is_lsp() && !vlie_config::release::enabled(),
    };
    tracing::debug!(
        target: "vlie::client",
        request_id = %call.request_id,
        method = forwarding.method.name(),
        "sending daemon request"
    );
    let result = through_daemon(&engine, &call, forwarding);
    tracing::debug!(
        target: "vlie::client",
        request_id = %call.request_id,
        "daemon request finished"
    );
    match result {
        Ok(End::Exited(code)) => Some(code),
        #[cfg(unix)]
        Ok(End::Signaled(signal)) => Some(die(signal)),
        Ok(End::Failed(message)) => {
            report(&message);
            Some(forwarding.failed())
        }
        Ok(End::Unstarted(reason)) | Err(Unavailable(reason)) => {
            if !path_map.is_empty() {
                report(&format!(
                    "vlie: the mapped daemon command could not start: {reason}"
                ));
                return Some(forwarding.failed());
            }
            if !quiet {
                report(&format!(
                    "vlie: running without the daemon, which is unavailable: {reason}"
                ));
            }
            None
        }
    }
}

fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
}

fn through_daemon(engine: &Path, call: &Call, forwarding: Forwarding) -> Result<End, Unavailable> {
    let runtime = runtime()?;
    let end = runtime.block_on(async {
        let channel = connect::connect(engine).await?;
        Ok(if forwarding.method.is_lsp() {
            relay::relay_lsp(channel, engine, call, forwarding).await
        } else {
            relay::relay(channel, call, forwarding, &relay::daemon_log_hint()).await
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

/// Installs the client's subscriber for forwarded calls without repeating
/// invalid-filter notices that the engine reports on stderr.
fn init_client_log(format: LogFormat) {
    let (filter, _notice) = vlie::logging::filter("warn", false);
    let builder = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_env_filter(filter);
    let _ = match format {
        LogFormat::Human => tracing::subscriber::set_global_default(
            builder.with_target(false).without_time().finish(),
        ),
        LogFormat::Json => tracing::subscriber::set_global_default(
            builder
                .json()
                .with_current_span(true)
                .with_span_list(true)
                .finish(),
        ),
    };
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
pub(crate) fn daemon_state(flag: Option<&str>) -> &'static str {
    if address(flag).is_some() {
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
            (&["vlie", "check", "--stdin", "--language", "java"], true),
            (&["vlie", "fmt"], false),
            (&["vlie", "fmt", "--stdin", "--language", "java"], true),
            (&["vlie", "run", "deprecated-callers"], false),
            (&["vlie", "eval", "1"], false),
            (&["vlie", "def", "A"], false),
            (&["vlie", "type-def", "A"], false),
            (&["vlie", "impls", "A"], false),
            (&["vlie", "refs", "A"], false),
            (&["vlie", "hierarchy", "A", "--type"], false),
            (&["vlie", "symbols", "A"], false),
            (&["vlie", "outline", "A.java"], false),
            (&["vlie", "hover", "A"], false),
            (&["vlie", "type-at", "A"], false),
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
            &["vlie", "check", "--list-groups"][..],
            &["vlie", "init"],
            &["vlie", "doctor"],
            &["vlie", "version"],
            &["vlie", "lsp", "--settings-schema"],
        ] {
            assert_eq!(forwarding(args), None, "{args:?}");
        }
    }

    /// REQ-6222: a daemon elsewhere gets no environment, and `NO_COLOR`
    /// turns the terminal off.
    #[test]
    fn a_call_to_an_address_carries_no_environment() {
        for (stdout_tty, stderr_tty, no_color, terminal) in [
            (true, true, false, true),
            (true, false, true, false),
            (false, true, false, false),
        ] {
            let state = TerminalState {
                stdout_tty,
                stderr_tty,
                no_color,
            };
            let call = call_at(&["check".into()], &[], "/project".into(), state);
            assert_eq!(call.stdout_terminal, terminal, "{stdout_tty} {no_color}");
            assert_eq!(call.stderr_terminal, stderr_tty, "{stderr_tty}");
            assert!(call.environment.is_empty() && call.engine.is_empty());
            assert_eq!(call.umask, None);
        }
    }

    #[test]
    fn remote_connect_errors_surface_token_and_address_guidance() {
        let addr: Address = "tcp://127.0.0.1:9999".parse().unwrap();
        let closed = format_connect_error(&addr, &vlie_ipc::Error::Closed);
        assert!(closed.contains("is the token right?"), "{closed}");

        let no_token = format_connect_error(&addr, &vlie_ipc::Error::NoToken);
        assert!(
            no_token.contains(vlie::daemon::TOKEN_VAR) && no_token.contains("--token-file"),
            "{no_token}"
        );

        let invalid = format_connect_error(&addr, &vlie_ipc::Error::InvalidFrame);
        assert!(
            invalid.contains("cannot connect to the daemon"),
            "{invalid}"
        );

        let bad = at_address(
            "not-a-scheme://x",
            None,
            &[],
            &["check".into()],
            Forwarding::of_command(&Commands::Trust {
                revoke: None,
                grant: None,
            })
            .unwrap(),
            TerminalState::new(false, None),
        )
        .expect_err("invalid address must fail");
        assert!(bad.starts_with("vlie: "), "{bad}");
    }
}
