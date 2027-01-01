// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The thin `vlie` client (`SPC-0750`): it parses the command line and answers
//! help and `vlie version` itself. It sends `check`, `fmt`, `sync`, `trust`
//! and `lsp` to the user's daemon (`SPC-0755`), handles `daemon` and agent
//! configuration locally, and runs every other engine command,
//! or any the caller keeps from the daemon, as its sibling `vlied --oneshot`.

#[cfg(test)]
use vlie_test_support as _;

mod client;
mod engine;
mod hook;

use std::ffi::OsString;
use std::io::{IsTerminal as _, Write as _};

use vlie::cli::{Commands, LogFormat, OutputFormat};
use vlie::terminal::TerminalState;
use vlie_agent_setup::agents::HostEnv;
use vlie_agent_setup::cli::AgentCommand;
use vlie_agent_setup::command::{self, Console, DaemonEnv, Host};

use crate::client::Forwarding;

fn main() {
    let args: Vec<OsString> = std::env::args_os().collect();
    let code = run(&args);
    #[cfg(windows)]
    if code == vlie::handoff::console::INTERRUPTED_EXIT {
        // The daemon relay may still have a thread blocked in stdin.
        vlie::handoff::console::end(code);
    }
    std::process::exit(code);
}

fn run(args: &[OsString]) -> i32 {
    let terminal = TerminalState::detect();
    let cli = match vlie::cli::parse(args, terminal) {
        Ok(invocation) => invocation.cli,
        Err(code) => {
            if code == 0 && args.len() == 2 && (args[1] == "--version" || args[1] == "-V") {
                vlie::release_notice::launch_terminal_worker(std::path::Path::new("."), None);
            }
            return code;
        }
    };
    let notice = terminal
        .stderr_tty
        .then(|| vlie::cli::release_notice_root(&cli))
        .flatten()
        .map(|root| (root.to_owned(), cli.config.clone()));
    let code = run_cli(args, terminal, cli);
    if matches!(code, 0 | 1)
        && let Some((root, config)) = notice
    {
        vlie::release_notice::launch_terminal_worker(&root, config.as_deref());
    }
    code
}

fn run_cli(args: &[OsString], terminal: TerminalState, cli: vlie::cli::Cli) -> i32 {
    let stdin_terminal = std::io::stdin().is_terminal();
    match vlie::cli::terminal_input_error(args, &cli, stdin_terminal) {
        Ok(Some(error)) => return error.report(),
        Ok(None) => {}
        Err(code) => return code,
    }
    let command_line = args.get(1..).unwrap_or_default();
    let forwarding = Forwarding::of(&cli);
    let agent_passthrough = matches!(
        cli.command,
        Some(Commands::Agent {
            command: AgentCommand::Setup { .. } | AgentCommand::Update { .. },
        })
    );
    if forwarding.is_none() && !agent_passthrough && !cli.path_map.is_empty() {
        return vlie::cli::report_usage_error(
            args,
            "--path-map requires a daemon-forwarded command",
        );
    }
    if let Some(forwarding) = forwarding {
        let env_path_map;
        let path_map: &[String] = if cli.path_map.is_empty() {
            let raw = std::env::var_os(vlie_ipc::PATH_MAP_VAR);
            env_path_map = match parse_env_path_map(raw.as_deref()) {
                Ok(entries) => entries,
                Err(message) => return vlie::cli::report_usage_error(args, message),
            };
            &env_path_map
        } else {
            &cli.path_map
        };
        if let Some(address) = &client::address(cli.daemon_addr.as_deref()) {
            let token_file = cli.token_file.as_deref();
            return client::run_at(
                address,
                token_file,
                path_map,
                command_line,
                forwarding,
                terminal,
            );
        }
        if let Some(code) = client::run(
            command_line,
            path_map,
            forwarding,
            terminal,
            cli.quiet,
            cli.log_format,
        ) {
            return code;
        }
        if !path_map.is_empty() {
            return vlie::cli::report_usage_error(
                args,
                "a mapped command requires a reachable daemon",
            );
        }
    }
    if matches!(cli.command, None | Some(Commands::Version { .. })) {
        init_local_log(cli.verbose, cli.log_format);
    }
    match cli.command {
        // The same line clap prints for `--version`, so a plugin parses one
        // format whichever it runs (REQ-9962).
        None => vlie::cli::print_version(false, None, "unknown"),
        Some(Commands::Version { json }) => {
            if json || cli.format == OutputFormat::Json {
                vlie::cli::print_version(
                    true,
                    engine::editor_protocol().as_ref(),
                    client::daemon_state(cli.daemon_addr.as_deref()),
                );
            } else {
                vlie::cli::print_version(false, None, "unknown");
            }
        }
        Some(Commands::Agent {
            command: AgentCommand::Hook { timeout_ms, agent },
        }) => {
            return if cli.no_daemon {
                0
            } else {
                hook::run(timeout_ms, agent.as_deref())
            };
        }
        Some(Commands::Agent { command }) => {
            return run_agent(
                &command,
                cli.daemon_addr.as_deref(),
                &cli.path_map,
                cli.token_file.as_deref(),
            );
        }
        Some(Commands::Daemon { command }) => {
            let token_file = cli.token_file.as_deref();
            let elsewhere = client::address(cli.daemon_addr.as_deref()).is_some();
            return client::manage(
                command,
                cli.format,
                elsewhere,
                token_file,
                cli.verbose,
                cli.log_format,
            );
        }
        Some(command) => {
            let watch = matches!(command, Commands::Check(check) if check.watch);
            return engine::run(command_line, watch);
        }
    }
    0
}

/// Parses `VLIE_PATH_MAP` into semicolon-separated client:daemon root mappings.
fn parse_env_path_map(raw: Option<&std::ffi::OsStr>) -> Result<Vec<String>, &'static str> {
    let Some(raw) = raw else {
        return Ok(Vec::new());
    };
    let Some(value) = raw.to_str() else {
        return Err("VLIE_PATH_MAP must be Unicode");
    };
    if value.is_empty() {
        Ok(Vec::new())
    } else {
        Ok(value.split(';').map(str::to_owned).collect())
    }
}

/// Run `vlie agent` on the process's environment and standard streams.
fn run_agent(
    command: &AgentCommand,
    daemon_addr: Option<&str>,
    path_map: &[String],
    token_file: Option<&std::path::Path>,
) -> i32 {
    // `current_dir()` fails only when the process's working directory was
    // removed or lacks search permission; parallel unit tests cannot mutate
    // the process-wide cwd to induce this safely.
    let project_root = match std::env::current_dir() {
        Ok(directory) => directory,
        Err(error) => {
            let _ = writeln!(
                std::io::stderr(),
                "vlie: cannot read the current directory: {error}"
            );
            return 2;
        }
    };
    let daemon = DaemonEnv::from_process(&project_root, daemon_addr, path_map, token_file);
    let host = Host {
        env: HostEnv::from_process(),
        project_root,
        daemon,
        build_id: vlie::BUILD_ID,
    };
    let stdin = std::io::stdin();
    let interactive = stdin.is_terminal();
    command::run(
        command,
        &host,
        &mut Console {
            input: &mut stdin.lock(),
            interactive,
            output: &mut std::io::stdout().lock(),
            errors: &mut std::io::stderr(),
        },
    )
}

/// Install the subscriber for a command executed by the thin client.
fn init_local_log(verbose: bool, format: LogFormat) {
    let (filter, notice) = vlie::logging::filter("warn", verbose);
    let builder = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_env_filter(filter);
    let result = match format {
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
    if let Err(error) = result {
        // Re-initializing an already-installed global subscriber logs once.
        let _ = writeln!(std::io::stderr(), "The log isn't installed: {error}");
    }
    if let Some(notice) = notice {
        let _ = writeln!(std::io::stderr(), "{notice}");
    }
    tracing::info!("running command");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_env_path_map_splits_entries_and_rejects_non_unicode() {
        use std::ffi::OsStr;

        assert!(parse_env_path_map(None).unwrap().is_empty());
        assert!(parse_env_path_map(Some(OsStr::new(""))).unwrap().is_empty());
        assert_eq!(
            parse_env_path_map(Some(OsStr::new("/a:/b;/c:/d"))).unwrap(),
            vec!["/a:/b".to_owned(), "/c:/d".to_owned()]
        );
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt as _;
            assert_eq!(
                parse_env_path_map(Some(OsStr::from_bytes(&[0xff]))).unwrap_err(),
                "VLIE_PATH_MAP must be Unicode"
            );
        }
    }
}
