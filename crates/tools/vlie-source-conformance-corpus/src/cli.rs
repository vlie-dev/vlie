// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public corpus command dispatch and detached completion status.

use crate::corpus;
use vlie_real_project_corpus::check_corpus;

use std::process::ExitCode;

use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "vlie-corpus", about = "Vlie corpus tools")]
/// Corpus command-line arguments.
pub struct Cli {
    #[command(subcommand)]
    /// Corpus operation to execute.
    pub command: Command,
}

#[derive(Subcommand)]
/// Corpus CLI command.
pub enum Command {
    /// Download and check upstream source corpora.
    Corpus(corpus::CorpusArgs),
    /// Run `vlie check` against real-world project snapshots and compare to baselines.
    CheckCorpus(check_corpus::CheckCorpusArgs),
    /// Merge separate check-corpus runs' artifacts into one report.
    CheckCorpusReport(check_corpus::ReportArgs),
}

/// Dispatches the parsed corpus command.
pub fn run(cli: Cli) -> Result<ExitCode> {
    match cli.command {
        Command::Corpus(args) => {
            corpus::run(args)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::CheckCorpus(args) => {
            let result = (|| {
                tracing_subscriber::fmt()
                    .with_env_filter("vlie_sync_dispatch::sync=warn")
                    .with_writer(std::io::stderr)
                    .with_ansi(false)
                    .with_target(false)
                    .without_time()
                    .try_init()
                    .map_err(anyhow::Error::from_boxed)?;
                check_corpus::run(&args)
            })();
            use std::io::Write as _;
            let _ = std::io::stdout().flush();
            finish_check_corpus(&args, result, &mut std::io::stderr())
        }
        Command::CheckCorpusReport(args) => check_corpus::run_report(&args),
    }
}

/// Writes the final status of a detached check and returns the command exit code.
pub fn finish_check_corpus(
    args: &check_corpus::CheckCorpusArgs,
    result: Result<u8>,
    log: &mut impl std::io::Write,
) -> Result<ExitCode> {
    if !args.detached_child {
        return result.map(ExitCode::from);
    }
    let code = match result {
        Ok(code) => code,
        Err(error) => {
            let _ = writeln!(log, "Error: {error:#}");
            1
        }
    };
    let _ = writeln!(log, "check-corpus exit: {code}");
    Ok(ExitCode::from(code))
}
