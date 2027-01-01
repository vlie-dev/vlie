// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Run the current release crate's command APIs in a test child. Working
//! directory and environment changes never reach the other running tests.

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, ExitCode};

use anyhow::Result;
use clap::{Parser, Subcommand};
use vlie_xtask_release::release::{self, ReleaseArgs, notes, pgo_train};

#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    command: PublicCommand,
}

#[derive(Subcommand)]
enum PublicCommand {
    Release(ReleaseArgs),
    ReleaseNotes(notes::NotesArgs),
    PgoTrain(pgo_train::PgoTrainArgs),
}

const CHILD: &str = "VLIE_PUBLIC_RELEASE_CHILD";
const START: &str = "VLIE_PUBLIC_RELEASE_STDOUT_BEGIN";
const END: &str = "VLIE_PUBLIC_RELEASE_RESULT=";

/// The test harness itself reports whether the child ran without panicking.
/// The result marker carries the command's own exit status, independently of
/// the harness status, and bounds its standard output exactly.
pub(super) fn public_child() -> bool {
    let Some(arguments) = std::env::var_os(CHILD) else {
        return false;
    };
    let arguments: Vec<String> = serde_json::from_str(&arguments.to_string_lossy()).unwrap();
    writeln!(std::io::stdout(), "{START}").unwrap();
    let result = match Cli::parse_from(arguments).command {
        PublicCommand::Release(args) => release::run(args),
        PublicCommand::ReleaseNotes(args) => match notes::run(args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                writeln!(std::io::stderr(), "release: {error:#}").unwrap();
                ExitCode::FAILURE
            }
        },
        PublicCommand::PgoTrain(args) => pgo_train::run(&args).unwrap(),
    };
    let code = if result == ExitCode::SUCCESS {
        0
    } else {
        assert_eq!(result, ExitCode::FAILURE);
        1
    };
    writeln!(std::io::stdout(), "{END}{code}").unwrap();
    true
}

#[derive(Debug)]
pub(super) struct PublicOutput {
    pub(super) status: ExitCode,
    pub(super) stdout: Vec<u8>,
    pub(super) stderr: Vec<u8>,
}

pub(super) fn public_call(root: Option<&Path>, args: &[&str]) -> Result<PublicOutput> {
    let test = std::thread::current();
    let name = test.name().unwrap();
    let arguments: Vec<_> = std::iter::once("xtask")
        .chain(args.iter().copied())
        .collect();
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args(["--exact", name, "--nocapture"])
        .env(CHILD, serde_json::to_string(&arguments)?)
        .env("PGO", "false")
        .env("BOLT", "false")
        .env("MEASURE", "false")
        .env_remove("GITHUB_OUTPUT")
        .env_remove("GITHUB_REPOSITORY");
    if let Some(root) = root {
        command.current_dir(root);
    }
    let output = command.output()?;
    assert!(output.status.success(), "{output:?}");
    let captured = String::from_utf8(output.stdout)?;
    let (_, command_output) = captured
        .split_once(&format!("{START}\n"))
        .expect("the child must run the public release command");
    let (stdout, result) = command_output
        .split_once(END)
        .expect("the child must return the public release command's result");
    let status = match result.lines().next().unwrap() {
        "0" => ExitCode::SUCCESS,
        "1" => ExitCode::FAILURE,
        code => panic!("unexpected release result {code}"),
    };
    Ok(PublicOutput {
        status,
        stdout: stdout.as_bytes().to_vec(),
        stderr: output.stderr,
    })
}
