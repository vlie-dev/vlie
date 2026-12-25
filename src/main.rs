// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The thin `vlie` client (`SPC-0750`): it parses the command line and answers
//! help and `vlie version` itself. It sends `check`, `fmt`, `sync`, `trust`
//! and `lsp` to the user's daemon (`SPC-0755`), handles `daemon` locally,
//! and runs every other command,
//! or any the caller keeps from the daemon, as its sibling `vlied --oneshot`.

mod client;
mod engine;

use std::ffi::OsString;

use vlie::cli::{Commands, OutputFormat};
use vlie::terminal::TerminalState;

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
        Err(code) => return code,
    };
    let command_line = args.get(1..).unwrap_or_default();
    if let Some(forwarding) = Forwarding::of(&cli)
        && let Some(code) = client::run(command_line, forwarding, terminal, cli.quiet)
    {
        return code;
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
                    client::daemon_state(),
                );
            } else {
                vlie::cli::print_version(false, None, "unknown");
            }
        }
        Some(Commands::Daemon { command }) => return client::manage(command, cli.format),
        Some(command) => {
            let watch = matches!(command, Commands::Check { watch: true, .. });
            return engine::run(command_line, watch);
        }
    }
    0
}
