// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Running a command through the user's daemon (`SPC-0755`): which commands
//! use one, what a call tells it, and what the client reports when it ends.

pub mod connect;
pub mod management;
pub use management::manage;
pub mod relay;

use std::borrow::Cow;
use std::ffi::OsString;
use std::io::Write as _;
use std::path::Path;
use std::sync::LazyLock;

use crate::cli::{Cli, Commands, LogFormat};
use crate::daemon::{self, Call, Method, RequestId};
use crate::terminal::TerminalState;
use vlie_ipc::Address;

use self::connect::Unavailable;
use self::relay::End;
use crate::engine;

/// How the daemon runs a command, and what the client does meanwhile.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Forwarding {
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
    /// A transport policy for an embedding that already knows its command.
    pub fn new(
        method: Method,
        reads_input: bool,
        ends_on_interrupt: bool,
        reports_broken_pipe: bool,
    ) -> Self {
        Self {
            method,
            reads_input,
            ends_on_interrupt,
            reports_broken_pipe,
        }
    }

    /// Whether this command consumes standard input.
    pub fn reads_input(&self) -> bool {
        self.reads_input
    }

    /// How `cli` goes through a daemon, or `None` for a command that runs
    /// without one: the caller opted out, or it does too little to need one.
    pub fn of(cli: &Cli) -> Option<Self> {
        let forwarding = Self::of_command(cli.command.as_ref()?)?;
        if cli.no_daemon || daemon_config().enabled == Some(false) {
            return None;
        }
        Some(forwarding)
    }

    /// Transport policy for a command, independent of daemon configuration.
    pub fn of_command(command: &Commands) -> Option<Self> {
        let forwarding = |method, reads_input, ends_on_interrupt| {
            Some(Self::new(method, reads_input, ends_on_interrupt, false))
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
                scenario: crate::cli::BenchScenario::Query { .. },
            } => forwarding(Method::Command, false, false),
            Commands::Fmt { stdin, .. } => forwarding(Method::Command, *stdin, false),
            Commands::Fix { .. } => forwarding(Method::Command, false, false),
            Commands::Mcp { .. } => Some(Self::new(Method::Command, true, false, true)),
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
pub fn address(flag: Option<&str>) -> Option<String> {
    flag.map(str::to_owned)
        .or_else(|| daemon_config().address.clone())
}

/// Resolve directory mappings for the selected command. Explicit flags win
/// over the environment. Agent setup and update may carry mappings to install
/// for a later command.
///
/// # Errors
/// Rejects invalid environment mappings and mappings on local-only commands.
pub fn path_map<'a>(
    cli: &'a Cli,
    forwarding: Option<Forwarding>,
    environment: impl FnOnce() -> Option<OsString>,
) -> Result<Cow<'a, [String]>, &'static str> {
    if forwarding.is_none() {
        let agent_passthrough = matches!(
            cli.command,
            Some(Commands::Agent {
                command: vlie_agent_setup::cli::AgentCommand::Setup { .. }
                    | vlie_agent_setup::cli::AgentCommand::Update { .. },
            })
        );
        if !agent_passthrough && !cli.path_map.is_empty() {
            return Err("--path-map requires a daemon-forwarded command");
        }
        return Ok(Cow::Borrowed(&cli.path_map));
    }
    if cli.path_map.is_empty() {
        daemon::parse_env_path_map(environment().as_deref()).map(Cow::Owned)
    } else {
        Ok(Cow::Borrowed(&cli.path_map))
    }
}

/// Runs the command line `args`, without the program name, in the daemon at
/// `address`. Nothing is started here, and the command runs nowhere else.
pub fn run_at(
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

/// Run a command against an addressed daemon and return its outcome.
///
/// # Errors
/// Returns a connection, protocol or remote-command failure.
pub fn at_address(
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
    let token = crate::daemon::token(token_file).map_err(|e| unreachable(e.to_string()))?;
    let directory = std::env::current_dir().map_err(|e| unreachable(e.to_string()))?;
    let mut call = call_at(args, path_map, directory.into_os_string(), terminal);
    call.no_release_check = forwarding.method.is_lsp() && !vlie_release_check::enabled();
    let runtime = runtime().map_err(|e| unreachable(e.to_string()))?;
    let end = runtime.block_on(async {
        let channel = vlie_ipc::connect_at(&address, crate::BUILD_ID, token.as_ref()).await?;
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
/// Render an addressed daemon connection failure with client guidance.
pub fn format_connect_error(address: &Address, error: &vlie_ipc::Error) -> String {
    let detail = match error {
        vlie_ipc::Error::Closed => format!("{error}; is the token right?"),
        vlie_ipc::Error::NoToken => {
            format!("{error} in {} or --token-file", vlie_ipc::TOKEN_VAR)
        }
        other => other.to_string(),
    };
    format!("vlie: cannot connect to the daemon at {address}: {detail}")
}

/// The call a daemon at an address gets: nothing of this process but what
/// means the same there.
pub fn call_at(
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
pub fn run(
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
            .filter(|(name, _)| name != vlie_ipc::TOKEN_VAR)
            .collect(),
        umask,
        stdout_terminal: terminal.stdout_tty,
        stderr_terminal: terminal.stderr_tty,
        one_stream: outputs_are_one_file(),
        no_release_check: forwarding.method.is_lsp() && !vlie_release_check::enabled(),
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
    let (filter, _notice) = crate::logging::filter("warn", false);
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
    crate::handoff::console::outputs_are_one()
}

/// Inspect the current build's daemon without starting one.
pub fn daemon_state(flag: Option<&str>) -> &'static str {
    if address(flag).is_some() {
        return "remote";
    }
    let Ok(endpoint) = crate::daemon::endpoint() else {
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
