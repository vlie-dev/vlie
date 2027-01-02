// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask ci`: the steps of the CI and nightly workflows.
//!
//! A workflow holds the graph of its jobs, and each step with logic of its own
//! is a subcommand here, which the workflow runs as the `mise` task `ci:<name>`.

pub mod caches;
pub mod compiler_cache;
pub mod coverage;
pub mod exact_build;
pub mod fuzz;
pub mod gate;
pub mod hikaricp;
pub mod job_durations;
pub mod mutation;
pub mod oracle;
pub mod prepare_env;
pub mod select;

use std::process::ExitCode;

use anyhow::Result;
use clap::{Args, Subcommand};

use vlie_xtask_core::report;

#[derive(Args)]
pub struct CiArgs {
    #[command(subcommand)]
    command: CiCommand,
}

#[derive(Subcommand)]
enum CiCommand {
    /// Select the checks that the event of this run needs.
    Select(select::SelectArgs),
    /// Find, restore, or make the debug build of this exact commit.
    ExactBuild(exact_build::ExactBuildArgs),
    /// Delete the caches of `main` that newer ones replace.
    RetireCaches(caches::RetireCachesArgs),
    /// Share compiled objects between trusted and current-run builds.
    CompilerCache(compiler_cache::CompilerCacheArgs),
    /// Fail unless every selected job of the run succeeded.
    VerifyGate(gate::VerifyGateArgs),
    /// Collect what the test jobs share: nextest, the JDKs, and the Kotlin
    /// libraries.
    PrepareEnv(prepare_env::PrepareEnvArgs),
    /// Prepare the project that the determinism check reads.
    PrepareHikaricp(hikaricp::PrepareHikaricpArgs),
    /// Collect the seeds of a fuzz target, or minimize its corpus.
    Fuzz(fuzz::FuzzArgs),
    /// List named subjects of a compiler oracle run.
    OracleMatrix(oracle::OracleMatrixArgs),
    /// Measure and report what the tests cover.
    Coverage(coverage::CoverageArgs),
    /// Prepare or run a manual milestone mutation report.
    Mutation(mutation::MutationArgs),
    /// Write the report of a CI run.
    Report(report::CiReportArgs),
    /// Report completed jobs that exceeded the ten-minute target.
    JobDurations(job_durations::JobDurationsArgs),
}

pub fn run(args: CiArgs) -> Result<ExitCode> {
    match args.command {
        CiCommand::Select(args) => select::run(&args)?,
        CiCommand::ExactBuild(args) => exact_build::run(&args)?,
        CiCommand::RetireCaches(args) => caches::run(&args)?,
        CiCommand::CompilerCache(args) => compiler_cache::run(&args)?,
        CiCommand::VerifyGate(args) => return gate::run(&args),
        CiCommand::PrepareEnv(args) => prepare_env::run(&args)?,
        CiCommand::PrepareHikaricp(args) => hikaricp::run(&args)?,
        CiCommand::Fuzz(args) => fuzz::run(&args)?,
        CiCommand::OracleMatrix(args) => oracle::run(&args)?,
        CiCommand::Coverage(args) => coverage::run(&args)?,
        CiCommand::Mutation(args) => return mutation::run(&args),
        CiCommand::Report(args) => report::ci(&args)?,
        CiCommand::JobDurations(args) => job_durations::run(&args)?,
    }
    Ok(ExitCode::SUCCESS)
}
