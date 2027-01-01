// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Local latency, memory, and server comparison CLI and CI budget gates
//! (SPC-0830).
//!
//! Local benchmarks, the reference workspace memory gate, and the nightly LSP gate.
//! Run them through `cargo xtask bench`, which forwards its arguments here
//! (ADR-0408).

use vlie_bench::bench;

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
