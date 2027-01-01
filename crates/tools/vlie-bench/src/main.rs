// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Local latency, memory, and server comparison CLI and CI budget gates
//! (SPC-0830).
//!
//! Local benchmarks, the reference workspace memory gate, and the nightly LSP gate.
//! Run them through `cargo xtask bench`, which forwards its arguments here
//! (ADR-0408).

#![expect(
    clippy::print_stdout,
    reason = "vlie-bench is a command-line binary that writes benchmark output to stdout"
)]
#![expect(
    clippy::print_stderr,
    reason = "vlie-bench is a command-line binary that writes progress and diagnostics to stderr"
)]

#[cfg(test)]
use vlie_test_support as _;

mod bench;

use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "vlie-bench", about = "Vlie benchmarks")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run benchmarks, the reference workspace memory gate, or the nightly LSP gate.
    Bench(bench::BenchArgs),
}

fn main() -> Result<()> {
    if let Some(warning) = vlie_runtime::depth::stack_size_warning() {
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), "{warning}");
    }
    match Cli::parse().command {
        Command::Bench(args) => bench::run(args),
    }
}
