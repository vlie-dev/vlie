// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask ci coverage`: what the unit tests cover, and what the gold
//! fixtures cover, as two reports that are never added up.
//!
//! `plan` lists the jobs from the workspace and the gold trees, `measure` runs
//! one job under `cargo llvm-cov` and writes a part for what it measured, and
//! `combine` merges the parts into the reports. `find` and `restore` take the
//! reports of an earlier run of the same commit, and `baseline` finds those to
//! compare with. `build` builds what the unit jobs build and measures nothing,
//! to fill their compiler cache.

pub mod combine;
pub mod comparison;
pub mod export;
pub mod measure;
pub mod model;
mod plan;
pub mod render;
pub mod reuse;
pub mod source;

use anyhow::{Result, ensure};
use clap::{Args, Subcommand};

use vlie_xtask_core::workspace::workspace_root;
use vlie_xtask_verify::verify::coverage_plan::{self, Plan};

#[derive(Args)]
pub(super) struct CoverageArgs {
    #[command(subcommand)]
    command: CoverageCommand,
}

#[derive(Subcommand)]
enum CoverageCommand {
    /// List the jobs that measure.
    Plan(plan::PlanArgs),
    /// Run one job of the plan and write its parts.
    Measure(measure::MeasureArgs),
    /// Build what the unit jobs build, and run no test.
    Build(measure::BuildArgs),
    /// Merge the parts into the reports.
    Combine(combine::CombineArgs),
    /// Compare coverage of matched crate/test sets and publish a check label.
    Compare(comparison::CompareArgs),
    /// Find an earlier run with the reports of this content.
    Find(reuse::FindArgs),
    /// Check downloaded reports, and set the output `hit`.
    Restore(reuse::RestoreArgs),
    /// Find the run with the reports to compare with.
    Baseline(reuse::BaselineArgs),
}

pub(super) fn run(args: &CoverageArgs) -> Result<()> {
    match &args.command {
        CoverageCommand::Plan(args) => plan::run(args),
        CoverageCommand::Measure(args) => measure::run(args),
        CoverageCommand::Build(args) => measure::build(args),
        CoverageCommand::Combine(args) => combine::run(args),
        CoverageCommand::Compare(args) => comparison::run(args),
        CoverageCommand::Find(args) => reuse::find(args),
        CoverageCommand::Restore(args) => reuse::restore(args),
        CoverageCommand::Baseline(args) => reuse::baseline(args),
    }
}

/// The commit of the checkout, and the tree that is its content.
/// Refuses a plan that was made for other content than the checkout.
fn ensure_checked_out(plan: &Plan) -> Result<()> {
    let (commit, tree) = coverage_plan::checked_out(&workspace_root()?)?;
    ensure!(
        plan.commit == commit && plan.tree == tree,
        "the plan is of commit {}, and the checkout is {commit}",
        plan.commit
    );
    Ok(())
}
