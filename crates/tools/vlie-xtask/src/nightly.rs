// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask nightly`: the steps of the nightly workflow that no other
//! workflow has.
//!
//! A night becomes the pre-release `nightly-YYYYMMDD` when `decide` finds that
//! no part failed that has to pass: `package` makes its files, `publish` uploads
//! them, and `prune` deletes older builds.

pub mod decide;
pub mod gate;
pub mod package;
pub mod parts;
pub mod prune;
pub mod publish;
pub mod track;

use std::process::ExitCode;

use anyhow::Result;
use clap::{Args, Subcommand};

use vlie_xtask_core::report;

/// The file that describes a nightly build.
const BUILD_INFO: &str = "build-info.json";

#[derive(Args)]
pub struct NightlyArgs {
    #[command(subcommand)]
    command: NightlyCommand,
}

#[derive(Subcommand)]
enum NightlyCommand {
    /// Decide whether tonight's commit needs a run.
    Gate(gate::GateArgs),
    /// Decide whether the build of the night is published.
    Decide(decide::DecideArgs),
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

pub fn run(args: NightlyArgs) -> Result<ExitCode> {
    match args.command {
        NightlyCommand::Gate(args) => gate::run(&args)?,
        NightlyCommand::Decide(args) => decide::run(&args)?,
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
    let Some(date) = tag
        .strip_prefix("nightly-")
        .filter(|date| date.len() == 8 && date.bytes().all(|byte| byte.is_ascii_digit()))
    else {
        return false;
    };
    format!("{}-{}-{}", &date[..4], &date[4..6], &date[6..])
        .parse::<jiff::civil::Date>()
        .is_ok()
}
