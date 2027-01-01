// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! javac and kotlinc conformance oracle (oracle) and recorded fixture
//! verdict runner (verdict).
//!
//! The conformance oracle: runs `vlie check`, `javac` and `kotlinc` on the same
//! files and reports where they disagree (ADR-0395).
//!
//! It drives the `vlie` binary as a user does and links only `vlie-diagnostics`, for
//! the descriptor table, `vlie-sync-dispatch`, for the project file it writes and
//! reads, `vlie-salsa`, for the javac options a build passes, and `vlie-library-index`,
//! for the module each archive is.
//! Run it through `cargo xtask oracle`, which forwards its arguments here
//! (ADR-0408).

#![expect(
    clippy::print_stdout,
    reason = "vlie-oracle is a command-line binary that writes oracle reports to stdout"
)]
#![expect(
    clippy::print_stderr,
    reason = "vlie-oracle is a command-line binary that writes progress and warnings to stderr"
)]

#[cfg(test)]
use vlie_test_support as _;

mod jdk;
mod kotlinc;
mod oracle;
mod verdict;

use anyhow::Result;
use clap::{Parser, Subcommand};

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
