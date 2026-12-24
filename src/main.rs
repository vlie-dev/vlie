// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The thin `vlie` client (`SPC-0750`): it parses the command line, answers
//! help and `vlie version` itself, and runs every other command as its sibling
//! `vlied --oneshot`.

mod engine;

use std::ffi::OsString;

use vlie::cli::{Commands, OutputFormat};

fn main() {
    let args: Vec<OsString> = std::env::args_os().collect();
    std::process::exit(run(&args));
}

fn run(args: &[OsString]) -> i32 {
    let cli = match vlie::cli::parse(args) {
        Ok(invocation) => invocation.cli,
        Err(code) => return code,
    };
    match cli.command {
        // The same line clap prints for `--version`, so a plugin parses one
        // format whichever it runs (REQ-9962).
        None => vlie::cli::print_version(false),
        Some(Commands::Version { json }) => {
            vlie::cli::print_version(json || cli.format == OutputFormat::Json);
        }
        Some(command) => {
            let watch = matches!(command, Commands::Check { watch: true, .. });
            return engine::run(args.get(1..).unwrap_or_default(), watch);
        }
    }
    0
}
