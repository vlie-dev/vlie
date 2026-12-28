// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks the fuzzing workflow against the fuzz workspace and the workflows
//! around it.

use std::collections::BTreeSet;
use std::fs;

use anyhow::{Context as _, Result};

use crate::support::{repo_root, workflow_jobs};

fn read(path: &str) -> Result<String> {
    let text = fs::read_to_string(repo_root()?.join(path)).with_context(|| path.to_owned())?;
    Ok(text.replace("\r\n", "\n"))
}

#[test]
fn every_fuzz_target_has_a_matrix_job_and_seed_inputs() -> Result<()> {
    let manifest: toml::Table = toml::from_str(&read("fuzz/Cargo.toml")?)?;
    let targets: BTreeSet<&str> = manifest["bin"]
        .as_array()
        .context("`[[bin]]` entries")?
        .iter()
        .filter_map(|bin| bin.get("name")?.as_str())
        .collect();
    let workflow = read(".github/workflows/fuzz.yml")?;
    let matrix: BTreeSet<&str> = workflow
        .lines()
        .filter_map(|line| line.trim().strip_prefix("- target: "))
        .collect();
    assert_eq!(matrix, targets);
    for target in targets {
        assert!(
            workflow.lines().any(|line| line
                .trim()
                .strip_prefix(target)
                .is_some_and(|arm| arm.starts_with(')'))),
            "no seed inputs for {target}"
        );
    }
    Ok(())
}

#[test]
fn fuzzing_runs_at_night_and_by_hand_but_never_for_a_change() -> Result<()> {
    let workflow = read(".github/workflows/fuzz.yml")?;
    let (_, after) = workflow.split_once("\non:\n").context("`on:`")?;
    let triggers: Vec<&str> = after
        .lines()
        .take_while(|line| line.starts_with(' '))
        .map(str::trim)
        .collect();
    assert_eq!(triggers, ["workflow_call:", "workflow_dispatch:"]);

    let nightly = read(".github/workflows/nightly.yml")?;
    let jobs = workflow_jobs(&nightly)?;
    assert!(jobs["fuzz"].contains("uses: ./.github/workflows/fuzz.yml"));
    assert!(jobs["fuzz"].contains("if: needs.gate.outputs.run == 'true'"));
    assert!(!read(".github/workflows/ci.yml")?.contains("workflows/fuzz.yml"));
    Ok(())
}

#[test]
fn both_fuzz_workflows_pin_the_same_toolchain() -> Result<()> {
    let workflow = read(".github/workflows/fuzz.yml")?;
    let toolchain = workflow
        .lines()
        .find_map(|line| line.trim().strip_prefix("FUZZ_TOOLCHAIN: "))
        .context("`FUZZ_TOOLCHAIN`")?;
    let code_checks = read(".github/workflows/code-checks.yml")?;
    assert!(code_checks.contains(&format!("rustup run {toolchain} cargo fuzz run")));
    Ok(())
}
