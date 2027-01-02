// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask bench attach`: measures attaching a sibling worktree of a warm
//! 10,000-file repository with identical build files and 10 modified files in
//! `vlied`, reporting time to first diagnostics against the 200 ms budget and
//! daemon RSS growth (`REQ-6223`).

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use clap::Args;

use super::isolated_daemon::IsolatedDaemon;
use super::probe;
use vlie_bench_harness::record::{Conditions, ProjectRecord, Record};
use vlie_bench_harness::worktree_pair::commit_with_worktree;
use vlie_bench_harness::worktree_pair::{
    AttachCase, FILES_PER_PACKAGE, attach_points, changed_sources, java_source_path, sibling_entry,
};
use vlie_core::OsProcessRunner;

/// Number of source files in the generated repository.
const FILES: usize = 10_000;
/// Number of modified source files in the linked worktree.
const CHANGES: usize = 10;

#[derive(Args)]
pub(crate) struct AttachArgs {
    /// Number of attach trials after warming the base worktree.
    #[arg(long, default_value_t = 5)]
    runs: usize,
    /// Number of source files in the generated repository.
    #[arg(long, default_value_t = FILES)]
    files: usize,
    /// Number of modified source files in the linked worktree.
    #[arg(long, default_value_t = CHANGES)]
    changes: usize,
    /// Measure additional `(files, changes)` points to verify scaling.
    #[arg(long)]
    scaling: bool,
    /// Label used when saving the JSON record under `target/bench/`.
    #[arg(long)]
    label: Option<String>,
}

pub(crate) fn run(args: AttachArgs) -> Result<()> {
    let cases = attach_points(args.runs, args.files, args.changes, args.scaling)?;
    let root = probe::workspace_root()?;
    let (binary, profile) = probe::benchmark_binary(&root)?;
    let conditions = Conditions::current(profile, None, false);
    writeln!(std::io::stdout(), "{}", conditions.describe()).expect("failed printing to stdout");

    let mut projects = Vec::with_capacity(cases.len());
    for (files, changes) in cases {
        projects.push(measure_case(&binary, files, changes, args.runs)?);
    }

    let record = Record {
        kind: "attach".to_string(),
        label: args.label.unwrap_or_else(|| "attach".to_string()),
        gated: false,
        conditions,
        projects,
    };
    let path = record.save(&root)?;
    writeln!(std::io::stdout(), "saved {}", path.display()).expect("failed printing to stdout");
    Ok(())
}

fn measure_case(binary: &Path, files: usize, changes: usize, runs: usize) -> Result<ProjectRecord> {
    let dir = tempfile::tempdir()?;
    let base = dir.path().join("base");
    let target = dir.path().join("target");
    let changed = generate(&base, &target, files, changes)?;
    let first_changed = target.join(&changed[0]);
    let base_sample = base.join(&changed[0]);

    let daemon = IsolatedDaemon::new(binary)?;
    let run_vlie = |extra: &[&str]| -> Result<std::process::Output> {
        daemon
            .command()
            .args(extra)
            .output()
            .with_context(|| format!("running {}", binary.display()))
    };

    // Warm the base worktree in the daemon.
    let warm_base = run_vlie(&[
        "check",
        "--no-sync",
        "--quiet",
        "--file",
        base_sample.to_str().context("UTF-8 path")?,
        "--project",
        base.to_str().context("UTF-8 path")?,
    ])?;
    ensure!(
        warm_base.status.success(),
        "base warmup failed: {}",
        String::from_utf8_lossy(&warm_base.stderr)
    );
    let rss_before = daemon_rss(&run_vlie)?;

    let mut samples = Vec::with_capacity(runs);
    let mut rss_deltas_bytes = Vec::with_capacity(runs);
    let mut last_shared = 0u64;
    let mut last_delta = 0u64;

    for run_idx in 0..runs {
        if run_idx > 0 {
            let evict = run_vlie(&["daemon", "evict", target.to_str().context("UTF-8 path")?])?;
            ensure!(
                evict.status.success(),
                "evict failed: {}",
                String::from_utf8_lossy(&evict.stderr)
            );
        }
        let started = Instant::now();
        let attach = run_vlie(&[
            "check",
            "--no-sync",
            "--quiet",
            "--file",
            first_changed.to_str().context("UTF-8 path")?,
            "--project",
            target.to_str().context("UTF-8 path")?,
        ])?;
        let elapsed = started.elapsed().as_secs_f64();
        ensure!(
            attach.status.code() == Some(1),
            "expected diagnostic in modified sibling file, got {:?}: {}",
            attach.status.code(),
            String::from_utf8_lossy(&attach.stderr)
        );
        samples.push(elapsed);

        let rss_after = daemon_rss(&run_vlie)?;
        if let (Some(before), Some(after)) = (rss_before, rss_after) {
            rss_deltas_bytes.push(after.saturating_sub(before) as f64);
        }

        let list_out = run_vlie(&["daemon", "list", "--format", "json"])?;
        ensure!(list_out.status.success(), "daemon list failed");
        let list: serde_json::Value = serde_json::from_slice(&list_out.stdout)?;
        let target_canon = target.canonicalize()?.to_string_lossy().into_owned();
        (last_shared, last_delta) = sibling_entry(&list, &target_canon)?;
    }

    daemon.stop()?;

    let case = AttachCase {
        files,
        changes,
        shared: last_shared,
        delta: last_delta,
        samples,
        rss_before,
        rss_deltas: rss_deltas_bytes,
    };
    write!(std::io::stdout(), "{}", case.render()).expect("failed printing to stdout");
    Ok(case.into_record())
}

fn daemon_rss(run_vlie: &dyn Fn(&[&str]) -> Result<std::process::Output>) -> Result<Option<u64>> {
    let output = run_vlie(&["daemon", "status", "--format", "json"])?;
    ensure!(output.status.success(), "daemon status failed");
    let status: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    Ok(status["rss_bytes"].as_u64())
}

fn generate(base: &Path, target: &Path, files: usize, changes: usize) -> Result<Vec<PathBuf>> {
    for i in 0..files {
        let path = base.join(java_source_path(i));
        fs::create_dir_all(path.parent().context("a package directory")?)?;
        fs::write(
            path,
            format!(
                "package p{};\npublic class C{i} {{ int value() {{ return {i}; }} }}\n",
                i / FILES_PER_PACKAGE
            ),
        )?;
    }
    fs::write(
        base.join("pom.xml"),
        "<project><modelVersion>4.0.0</modelVersion><groupId>bench</groupId><artifactId>app</artifactId><version>1.0</version></project>\n",
    )?;
    commit_with_worktree(&OsProcessRunner, base, target)?;
    let mut changed: Vec<PathBuf> = changed_sources(files, changes)
        .map(|(class_idx, rel)| {
            let pkg = class_idx / FILES_PER_PACKAGE;
            fs::write(
                target.join(&rel),
                format!(
                    "package p{pkg};\npublic class C{class_idx} {{ int value() {{ return \"bad\"; }} }}\n"
                ),
            )
            .map(|()| rel)
        })
        .collect::<std::io::Result<Vec<_>>>()?;
    changed.sort();
    Ok(changed)
}
