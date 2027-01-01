// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Command-line entry point for the conformance oracle and verdict runner.

use anyhow::Result;
use clap::{Parser, Subcommand};
use vlie_oracle::{oracle, verdict};

#[derive(Parser)]
#[command(
    name = "vlie-oracle",
    about = "Compare vlie check with javac and kotlinc"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Compare `vlie check` with `javac` and `kotlinc` on the same files.
    Oracle(oracle::OracleArgs),
    /// Record the reference compiler's verdict in each diagnostics fixture's
    /// header.
    Verdict(verdict::VerdictArgs),
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Oracle(args) => oracle::run(&args),
        Command::Verdict(args) => verdict::run(&args),
    }
}
