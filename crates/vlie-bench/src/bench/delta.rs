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
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use vlie_workspace::{DeltaMethod, worktree_delta};

use super::record::{Conditions, Figure, ProjectRecord, Record, Unit};

/// The budget for one delta, in seconds.
const BUDGET: f64 = 0.020;
/// The source files of the generated repository.
const FILES: usize = 10_000;
/// The files changed in the linked worktree.
const CHANGES: usize = 10;
/// The files in one package directory.
const PACKAGE: usize = 20;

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
            delta.method == DeltaMethod::GitIndex
                && delta.modified == changed
                && delta.added.is_empty()
                && delta.deleted.is_empty(),
            "the delta of the generated pair is wrong: {delta:?}"
        );
        if run > 0 {
            samples.push(elapsed);
        }
    }

    let mut sorted = samples.clone();
    sorted.sort_by(f64::total_cmp);
    let median = sorted[sorted.len() / 2];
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
    let within = sorted.iter().filter(|&&sample| sample < BUDGET).count();
    println!(
        "delta of {FILES} files with {CHANGES} changes: median {:.1} ms, min {:.1} ms, \
         max {:.1} ms, {within} of {} runs within the {:.0} ms budget",
        median * 1e3,
        sorted[0] * 1e3,
        sorted[sorted.len() - 1] * 1e3,
        sorted.len(),
        BUDGET * 1e3
    );
    let path = record.save(&root)?;
    println!("saved {}", path.display());
    Ok(())
}

/// A committed repository at `base` and a linked worktree at `target` with
/// [`CHANGES`] modified files, whose paths are returned sorted.
fn generate(base: &Path, target: &Path) -> Result<Vec<PathBuf>> {
    let file = |i: usize| format!("src/main/java/p{}/C{i}.java", i / PACKAGE);
    for i in 0..FILES {
        let path = base.join(file(i));
        fs::create_dir_all(path.parent().context("a package directory")?)?;
        fs::write(
            path,
            format!("package p{};\nclass C{i} {{}}\n", i / PACKAGE),
        )?;
    }
    git(base, &["init", "-q"])?;
    git(base, &["add", "-A"])?;
    git(base, &["commit", "-qm", "base"])?;
    let target_name = target.to_str().context("a UTF-8 temporary directory")?;
    git(base, &["worktree", "add", "-q", "--detach", target_name])?;
    let mut changed: Vec<PathBuf> = (0..FILES)
        .step_by(FILES / CHANGES)
        .map(|i| file(i).into())
        .collect();
    for path in &changed {
        fs::write(target.join(path), "class Changed {}\n")?;
    }
    changed.sort();
    Ok(changed)
}

fn git(dir: &Path, args: &[&str]) -> Result<()> {
    let status = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=bench",
            "-c",
            "user.email=bench@example.com",
        ])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .status()
        .context("starting git")?;
    if !status.success() {
        bail!("git {args:?} failed: {status}");
    }
    Ok(())
}
