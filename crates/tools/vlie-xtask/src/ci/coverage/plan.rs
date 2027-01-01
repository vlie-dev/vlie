// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Publishes the coverage plan for the checked-out workspace.

use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::Args;
use vlie_xtask_core::{actions, workspace::workspace_root};
use vlie_xtask_verify::verify::coverage_plan::{self, Mode};
use vlie_xtask_verify::verify::jobs::TestList;

#[derive(Args)]
pub(super) struct PlanArgs {
    /// `changed` measures the unit tests of the crates that the merge commit
    /// changes, and `full` everything.
    #[arg(long, env = "MODE")]
    mode: Mode,
    /// Exact JSON from nextest list.
    #[arg(long)]
    tests: PathBuf,
    /// The file for the plan.
    #[arg(long)]
    out: PathBuf,
}

pub(super) fn run(args: &PlanArgs) -> Result<()> {
    let root = workspace_root()?;
    let list: TestList = serde_json::from_slice(&std::fs::read(&args.tests)?)?;
    let plan = coverage_plan::from_test_list(&root, args.mode, &list)?;
    std::fs::write(&args.out, serde_json::to_string_pretty(&plan)?)
        .with_context(|| format!("writing {}", args.out.display()))?;
    actions::output("tree", &plan.tree)?;
    actions::output("jobs", &serde_json::to_string(&plan.jobs)?)
}
