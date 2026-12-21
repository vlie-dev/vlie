// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Development automation tasks for Vlie, the one entry point for every
//! development job (ADR-0408).
//!
//! Run via `cargo xtask <command>`. This crate links no analysis crate, so it
//! builds in seconds and its code generator runs even when the parser it
//! generates doesn't compile. It runs `codegen`, `check-jobs` and `sweep`
//! itself and forwards the jobs that need the engine in process to their own
//! crates.

#![expect(
    clippy::print_stdout,
    reason = "xtask is a command-line binary that reports task output to stdout"
)]
#![expect(
    clippy::print_stderr,
    reason = "xtask is a command-line binary that reports task diagnostics to stderr"
)]

mod check_jobs;
mod codegen;
mod slots;
mod sweep;
mod verify;
mod workspace;
mod worktree;

use std::process::{Command as Process, ExitCode};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "xtask", about = "Vlie development automation")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Generate typed AST node wrappers from .ungram files.
    Codegen {
        /// Write nothing, and fail when a committed file differs from a fresh
        /// run, so a grammar edit can't land without its regeneration.
        #[arg(long)]
        check: bool,
    },
    /// Assert `vlie check` reports identical diagnostics at every worker count.
    CheckJobs(check_jobs::CheckJobsArgs),
    /// Remove the build variants in `target/` no build has used for days.
    Sweep(sweep::SweepArgs),
    /// Run the tiered, multi-agent-aware local verification loop.
    Verify(verify::VerifyArgs),
    /// Seed this worktree's `target/` from a sibling worktree via copy-on-write.
    WorktreeSeed(worktree::WorktreeSeedArgs),
    /// Download and check upstream source corpora (runs `vlie-corpus`).
    #[command(disable_help_flag = true)]
    Corpus(Forwarded),
    /// Run `vlie check` against real-world project snapshots and compare to
    /// baselines (runs `vlie-corpus`).
    #[command(disable_help_flag = true)]
    CheckCorpus(Forwarded),
    /// Measure time and memory locally: `check`, `edit`, `parse` and `compare`
    /// (runs `vlie-bench`).
    #[command(disable_help_flag = true)]
    Bench(Forwarded),
    /// Compare `vlie check` with `javac` and `kotlinc` on the same files (runs
    /// `vlie-oracle`).
    #[command(disable_help_flag = true)]
    Oracle(Forwarded),
    /// Record javac's verdict in each diagnostics fixture's `//! verdict:`
    /// line (runs `vlie-oracle`).
    #[command(disable_help_flag = true)]
    Verdict(Forwarded),
}

/// A job's arguments, passed on unparsed to the crate that runs it.
#[derive(clap::Args)]
struct Forwarded {
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    args: Vec<String>,
}

fn main() -> Result<ExitCode> {
    match Cli::parse().command {
        Command::Codegen { check } => {
            codegen::run(if check {
                codegen::Mode::Check
            } else {
                codegen::Mode::Write
            })?;
            Ok(ExitCode::SUCCESS)
        }
        Command::CheckJobs(args) => {
            check_jobs::run(args)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Sweep(args) => {
            sweep::run(&args)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Verify(args) => {
            verify::run(&args)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::WorktreeSeed(args) => {
            worktree::run(args)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Corpus(f) => forward("vlie-corpus", "corpus", f),
        Command::CheckCorpus(f) => forward("vlie-corpus", "check-corpus", f),
        Command::Bench(f) => forward("vlie-bench", "bench", f),
        Command::Oracle(f) => forward("vlie-oracle", "oracle", f),
        Command::Verdict(f) => forward("vlie-oracle", "verdict", f),
    }
}

/// Runs `job` in `package` with the same arguments, in the build profile this
/// dispatcher was built with, and exits with the job's status.
fn forward(package: &str, job: &str, forwarded: Forwarded) -> Result<ExitCode> {
    let mut command = Process::new(env!("CARGO"));
    command.args(["run", "--quiet", "-p", package]);
    if !cfg!(debug_assertions) {
        command.arg("--release");
    }
    command.arg("--").arg(job).args(forwarded.args);
    let status = command
        .status()
        .with_context(|| format!("running `cargo run -p {package}`"))?;
    Ok(match status.code() {
        Some(0) => ExitCode::SUCCESS,
        Some(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        None => ExitCode::FAILURE,
    })
}
