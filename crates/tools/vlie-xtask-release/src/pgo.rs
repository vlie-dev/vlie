// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask pgo`: the training of the release builds, which
//! `.github/workflows/release-build.yml` runs. A developer build uses none of
//! it.
//!
//! The training workload is `release/pgo_train.rs`: ten Java, ten Kotlin, and
//! ten mixed projects, each used from the command line, through an editor
//! session, and through an agent's scripts, with an empty cache and a filled
//! one. The projects stand prepared under `$VLIE_PGO_CORPUS`, by default
//! `tests/.cache/check-corpus`. A missing project fails a step: a profile from
//! a smaller workload would quietly optimize for something else.

pub mod bolt;
pub mod compare;
pub mod family;
pub mod prepare;
pub mod profile;

use std::path::Path;
use std::process::ExitCode;

use anyhow::{Result, ensure};
use clap::{Args, Subcommand};

use crate::release::report_errors;

/// Arguments for `cargo xtask pgo`.
#[derive(Args)]
pub struct PgoArgs {
    #[command(subcommand)]
    command: PgoCommand,
}

#[derive(Subcommand)]
enum PgoCommand {
    /// Sync the training projects with their build tools.
    Prepare(prepare::PrepareArgs),
    /// Run the training workload with an instrumented engine.
    Train(profile::TrainArgs),
    /// Merge the raw profiles of a training run.
    Merge(profile::MergeArgs),
    /// Lay out an ELF engine with BOLT, in place.
    Bolt(bolt::BoltArgs),
    /// Time two engines on the training projects of BOLT.
    Compare(compare::CompareArgs),
}

/// Runs a profile-guided optimization or BOLT workflow step.
pub fn run(args: PgoArgs) -> Result<ExitCode> {
    let result = match args.command {
        PgoCommand::Prepare(args) => prepare::run(&args),
        PgoCommand::Train(args) => profile::train(&args),
        PgoCommand::Merge(args) => profile::merge(&args),
        PgoCommand::Bolt(args) => bolt::run(&args),
        PgoCommand::Compare(args) => compare::run(&args),
    };
    Ok(report_errors(result.map_err(|error| error.context("pgo"))))
}

fn require_executable(binary: &Path) -> Result<()> {
    #[cfg(unix)]
    let executable = {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::metadata(binary)
            .is_ok_and(|found| found.is_file() && found.permissions().mode() & 0o111 != 0)
    };
    #[cfg(not(unix))]
    let executable = binary.is_file();
    ensure!(executable, "{} is not an executable", binary.display());
    Ok(())
}
