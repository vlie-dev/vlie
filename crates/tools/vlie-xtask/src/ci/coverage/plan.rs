// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Publishes the coverage plan for the checked-out workspace.

use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::Args;
use vlie_xtask_core::{actions, workspace::workspace_root};
use vlie_xtask_verify::verify::coverage_plan::{self, Mode, Plan};

#[derive(Args)]
pub(super) struct PlanArgs {
    /// `changed` measures the unit tests of the crates that the merge commit
    /// changes, and `full` everything.
    #[arg(long, env = "MODE")]
    mode: Mode,
    /// The file for the plan.
    #[arg(long)]
    out: PathBuf,
}

pub(super) fn run(args: &PlanArgs) -> Result<()> {
    let root = workspace_root()?;
    let plan = coverage_plan::from_workspace(&root, args.mode)?;
    std::fs::write(&args.out, serde_json::to_string_pretty(&plan)?)
        .with_context(|| format!("writing {}", args.out.display()))?;
    actions::output("tree", &plan.tree)?;
    actions::output("jobs", &serde_json::to_string(&job_matrix(&plan))?)
}

/// The workflow matrix, in plan order, with stable unique part artifact names.
pub fn job_matrix(plan: &Plan) -> Vec<serde_json::Value> {
    plan.jobs.iter().enumerate().map(|(index, job)| {
        serde_json::json!({
            "name": job.name, "part": format!("coverage-part-{index}"),
            "mise": job.mise, "sync": job.sync, "tools": job.tools,
            "kind": if matches!(job.work, coverage_plan::Work::Unit { .. }) { "unit" } else { "gold" },
        })
    }).collect()
}
