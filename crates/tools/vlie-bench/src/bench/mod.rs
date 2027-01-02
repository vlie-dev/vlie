// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask bench`: the local performance measurements (ADR-0406).
//!
//! The memory gate uses a fixed reference workspace in CI. The nightly LSP
//! gate measures latency and editing-session RSS on corpus projects. Other
//! benchmarks run locally, and `vlie-testsuite` checks deterministic work
//! counts in CI. `check` and `edit` write each
//! run's figures to `target/bench/<revision>-<label>.json`, and `compare`
//! turns a base and a change into the table a pull request carries. `lsp`
//! times each request class of the language server against its budget,
//! `keystroke` times one keystroke's incremental reparse in process, and
//! `format` times formatting one file in process, `delta` times finding what
//! differs between two worktrees, `flow` times each flow pass on every
//! function body, `infer` times type inference on every function body, and
//! `api-change` compares a verified transaction with text
//! edits on real projects.

pub mod api_change;
mod attach;
pub mod check;
pub mod daemon;
mod delta;
pub mod edit;
pub mod flow;
pub mod format;
pub mod infer;
pub mod isolated_daemon;
pub mod keystroke;
pub mod lsp_hooks;
pub mod memory;
pub mod parse;
pub mod probe;
pub mod references;
pub mod workspace;

use anyhow::Result;
use clap::{Args, Subcommand};

#[derive(Args)]
/// Arguments of the benchmark command group.
pub struct BenchArgs {
    #[command(subcommand)]
    command: BenchCommand,
}

#[derive(Subcommand)]
enum BenchCommand {
    /// Change one Java API in three mixed corpus projects with a verified transaction and
    /// with text edits, and compile both results with the projects' own builds.
    ApiChange(api_change::ApiChangeArgs),
    /// Measure attaching a sibling worktree of a warm 10,000-file repository
    /// with 10 modified files against the 200 ms budget and RSS growth.
    Attach(attach::AttachArgs),
    /// Time whole `vlie check` runs on the probe set, with the memory split.
    Check(check::CheckArgs),
    /// Compare warm daemon and cold process latency on disruptor, hikaricp,
    /// vavr, jackson-databind and pmd (REQ-0774).
    Daemon(daemon::DaemonArgs),
    /// Time the worktree delta of a generated 10,000-file pair with 10
    /// changes against its 20 ms budget, in process.
    Delta(delta::DeltaArgs),
    /// Time opening a file and editing it in a loaded probe project.
    Edit(edit::EditArgs),
    /// Measure parser throughput on the test corpus.
    Parse(parse::ParseArgs),
    /// Time each flow pass on every function body flow analysis checks, in the probe set, against
    /// its per-body budget, in process (REQ-2727 to REQ-2730).
    Flow(flow::FlowArgs),
    /// Time formatting a 1,000-line Java and Kotlin file against the 100 ms
    /// budget, in process (REQ-3902).
    Format(format::FormatArgs),
    /// Time type inference on every function body in the probe set against the
    /// 1 ms target, in process (REQ-3901).
    Infer(infer::InferArgs),
    /// Compare two saved runs and flag regressions under REQ-3918.
    Compare(vlie_bench_harness::compare::CompareArgs),
    /// Measure memory and latency on a 100,000-file workspace built from
    /// the corpus (ADR-0435).
    Workspace(workspace::WorkspaceBenchArgs),
    /// Measure each LSP request class's latency against its budget, over
    /// stdio (ADR-0442).
    Lsp(vlie_bench_interactive::lsp::LspArgs),
    /// Measure exact reference answers on generated Java, Kotlin and mixed workspaces.
    References(references::ReferencesArgs),
    /// Check the LSP and batch memory budgets on the reference workspace.
    Memory(memory::MemoryArgs),
    /// Time one keystroke's incremental reparse against a whole parse, in
    /// Java and Kotlin, for both trees (ADR-0431).
    Keystroke(keystroke::KeystrokeArgs),
    /// Compare Vlie with other Java language servers on the same projects,
    /// with every answer checked against javac (ADR-0486).
    Servers(vlie_bench_servers::servers::ServersArgs),
}

/// Runs the requested benchmark command.
pub fn run(args: BenchArgs) -> Result<()> {
    match args.command {
        BenchCommand::ApiChange(args) => api_change::run(&args),
        BenchCommand::Attach(args) => attach::run(args),
        BenchCommand::Check(args) => check::run(&args),
        BenchCommand::Daemon(args) => daemon::run(&args),
        BenchCommand::Delta(args) => delta::run(args),
        BenchCommand::Edit(args) => edit::run(args),
        BenchCommand::Parse(args) => parse::run(args),
        BenchCommand::Flow(args) => flow::run(args),
        BenchCommand::Format(args) => format::run(args),
        BenchCommand::Infer(args) => infer::run(&args),
        BenchCommand::Compare(args) => {
            let (base, change) = args.load()?;
            vlie_bench_harness::compare::report(&base, &change, &mut std::io::stdout())
        }
        BenchCommand::Workspace(args) => workspace::run(&args),
        BenchCommand::Lsp(args) => vlie_bench_interactive::lsp::run(args, &lsp_hooks::lsp_hooks()),
        BenchCommand::References(args) => references::run(args),
        BenchCommand::Memory(args) => memory::run(&args),
        BenchCommand::Keystroke(args) => keystroke::run(args),
        BenchCommand::Servers(args) => vlie_bench_servers::servers::run(&args),
    }
}
