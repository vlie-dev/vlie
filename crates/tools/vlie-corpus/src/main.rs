// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The corpus tools' entry point: downloading the upstream corpora, checking
//! the parser and HIR against them in process, and running `vlie check` on
//! real projects against their baselines. Run it through `cargo xtask corpus`
//! or `cargo xtask check-corpus`, which forward their arguments here
//! (ADR-0408).

#![expect(
    clippy::print_stdout,
    reason = "the vlie-corpus binary's commands write their reports to stdout"
)]
#![expect(
    clippy::print_stderr,
    reason = "the vlie-corpus binary's commands write progress and warnings to stderr"
)]

#[cfg(test)]
use vlie_test_support as _;

/// `vlie check` on real-world project snapshots, compared with their baselines.
mod check_corpus;
/// Downloading, dumping and checking the upstream source corpora.
mod corpus;

use std::process::ExitCode;

use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "vlie-corpus", about = "Vlie corpus tools")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Download and check upstream source corpora.
    Corpus(corpus::CorpusArgs),
    /// Run `vlie check` against real-world project snapshots and compare to baselines.
    CheckCorpus(check_corpus::CheckCorpusArgs),
    /// Merge separate check-corpus runs' artifacts into one report.
    CheckCorpusReport(check_corpus::ReportArgs),
}

fn main() -> Result<ExitCode> {
    match Cli::parse().command {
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

fn finish_check_corpus(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detached_completion_records_every_status() {
        let Command::CheckCorpus(args) =
            Cli::parse_from(["vlie-corpus", "check-corpus", "--detached-child"]).command
        else {
            panic!("expected check-corpus");
        };
        for (result, code) in [
            (Ok(0), 0),
            (Ok(1), 1),
            (Ok(2), 2),
            (Err(anyhow::anyhow!("failed")), 1),
        ] {
            let mut log = Vec::new();
            assert_eq!(
                finish_check_corpus(&args, result, &mut log).unwrap(),
                ExitCode::from(code)
            );
            assert!(
                String::from_utf8(log)
                    .unwrap()
                    .ends_with(&format!("check-corpus exit: {code}\n"))
            );
        }
    }
}
