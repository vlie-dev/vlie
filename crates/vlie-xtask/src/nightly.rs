// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask nightly`: the steps of the nightly workflow that no other
//! workflow has.
//!
//! A night in which every part passed becomes the pre-release
//! `nightly-YYYYMMDD`: `package` makes its files, `publish` uploads them, and
//! `prune` deletes older builds.

mod gate;
mod package;
mod prune;
mod publish;
mod track;

use std::process::ExitCode;

use anyhow::Result;
use clap::{Args, Subcommand};

use crate::report;

/// The file that describes a nightly build.
const BUILD_INFO: &str = "build-info.json";

#[derive(Args)]
pub(crate) struct NightlyArgs {
    #[command(subcommand)]
    command: NightlyCommand,
}

#[derive(Subcommand)]
enum NightlyCommand {
    /// Decide whether tonight's commit needs a run.
    Gate(gate::GateArgs),
    /// Package the release builds of the night with their checksums.
    Package(package::PackageArgs),
    /// Publish the packages as the pre-release `nightly-<date>`.
    Publish(publish::PublishArgs),
    /// Delete all but the newest nightly builds.
    Prune(prune::PruneArgs),
    /// Write the report of a nightly run.
    Report(report::NightlyReportArgs),
    /// Open, update, or close the issue that tracks failed nights.
    Track(track::TrackArgs),
}

pub(crate) fn run(args: NightlyArgs) -> Result<ExitCode> {
    match args.command {
        NightlyCommand::Gate(args) => gate::run(&args)?,
        NightlyCommand::Package(args) => package::run(&args)?,
        NightlyCommand::Publish(args) => publish::run(&args)?,
        NightlyCommand::Prune(args) => prune::run(&args)?,
        NightlyCommand::Report(args) => report::nightly(&args)?,
        NightlyCommand::Track(args) => track::run(&args)?,
    }
    Ok(ExitCode::SUCCESS)
}

/// Whether `tag` is `nightly-` and the eight digits of a date. No other tag is
/// ever published or deleted here.
fn is_nightly(tag: &str) -> bool {
    tag.strip_prefix("nightly-")
        .is_some_and(|date| date.len() == 8 && date.bytes().all(|byte| byte.is_ascii_digit()))
}
