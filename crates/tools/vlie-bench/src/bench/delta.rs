// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask bench delta`: how long the worktree delta of a 10,000-file
//! pair with 10 changes takes once the file system cache is warm.
//!
//! The pair is a generated repository and a linked worktree of it, so this
//! needs `git` to set them up; the timed reader starts no process. Wall time
//! on a shared machine isn't deterministic, so the figure is reported against
//! the 20 ms budget and gates nothing.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use clap::Args;
use vlie_workspace_git::worktree_delta;

use vlie_bench_harness::record::{Conditions, Figure, ProjectRecord, Record, Unit};
use vlie_bench_harness::worktree_pair::commit_with_worktree;
use vlie_bench_harness::worktree_pair::{
    FILES_PER_PACKAGE, changed_sources, delta_summary, java_source_path,
};
use vlie_core::OsProcessRunner;

/// The budget for one delta, in seconds.
const BUDGET: f64 = 0.020;
/// The source files of the generated repository.
const FILES: usize = 10_000;
/// The files changed in the linked worktree.
const CHANGES: usize = 10;

#[derive(Args)]
pub(crate) struct DeltaArgs {
    /// Timed deltas, after one untimed one.
    #[arg(long, default_value_t = 20)]
    runs: usize,
    /// The name the results are saved under in `target/bench/`.
    #[arg(long)]
    label: Option<String>,
}

pub(crate) fn run(args: DeltaArgs) -> Result<()> {
    ensure!(args.runs > 0, "--runs must be at least 1");
    let root = super::probe::workspace_root()?;
    let dir = tempfile::tempdir()?;
    let base = dir.path().join("base");
    let target = dir.path().join("target");
    let changed = generate(&base, &target)?;

    let mut samples = Vec::with_capacity(args.runs);
    for run in 0..=args.runs {
        let start = Instant::now();
        let delta = worktree_delta(&base, &target, &[])?;
        let elapsed = start.elapsed().as_secs_f64();
        ensure!(
            delta.is_index_modification_of(&changed),
            "the delta of the generated pair is wrong: {delta:?}"
        );
        if run > 0 {
            samples.push(elapsed);
        }
    }

    let summary = delta_summary(FILES, CHANGES, BUDGET, &samples);
    let record = Record {
        kind: "delta".to_string(),
        label: args.label.unwrap_or_else(|| "delta".to_string()),
        gated: false,
        conditions: Conditions::current(&super::probe::own_profile(), None, false),
        projects: vec![ProjectRecord {
            language: None,
            invalid_reason: None,
            name: format!("generated {FILES}-file pair with {CHANGES} changes"),
            figures: vec![Figure::new("delta", Unit::Seconds, samples)],
        }],
    };
    writeln!(std::io::stdout(), "{summary}").expect("failed printing to stdout");
    let path = record.save(&root)?;
    writeln!(std::io::stdout(), "saved {}", path.display()).expect("failed printing to stdout");
    Ok(())
}

/// A committed repository at `base` and a linked worktree at `target` with
/// [`CHANGES`] modified files, whose paths are returned sorted.
fn generate(base: &Path, target: &Path) -> Result<Vec<PathBuf>> {
    for i in 0..FILES {
        let path = base.join(java_source_path(i));
        fs::create_dir_all(path.parent().context("a package directory")?)?;
        fs::write(
            path,
            format!("package p{};\nclass C{i} {{}}\n", i / FILES_PER_PACKAGE),
        )?;
    }
    commit_with_worktree(&OsProcessRunner, base, target)?;
    let mut changed: Vec<PathBuf> = changed_sources(FILES, CHANGES)
        .map(|(_, path)| path)
        .collect();
    for path in &changed {
        fs::write(target.join(path), "class Changed {}\n")?;
    }
    changed.sort();
    Ok(changed)
}
