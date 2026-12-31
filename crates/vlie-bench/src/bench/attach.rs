// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask bench attach`: measures attaching a sibling worktree of a warm
//! 10,000-file repository with identical build files and 10 modified files in
//! `vlied`, reporting time to first diagnostics against the 200 ms budget and
//! daemon RSS growth (`REQ-6223`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use anyhow::{Context, Result, bail, ensure};
use clap::Args;

use super::probe;
use super::record::{Conditions, Figure, ProjectRecord, Record, Unit};

/// Budget for attaching a 10,000-file sibling with 10 modified files.
const BUDGET_SECS: f64 = 0.200;
/// Number of source files in the generated repository.
const FILES: usize = 10_000;
/// Number of modified source files in the linked worktree.
const CHANGES: usize = 10;
/// Files per package directory.
const PACKAGE: usize = 20;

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
    ensure!(args.runs > 0, "--runs must be at least 1");
    ensure!(args.files > 0, "--files must be at least 1");
    ensure!(
        args.changes > 0 && args.changes <= args.files,
        "--changes must be between 1 and --files"
    );
    let root = probe::workspace_root()?;
    let (binary, profile) = probe::benchmark_binary(&root)?;
    let conditions = Conditions::current(profile, None, false);
    println!("{}", conditions.describe());

    let cases: Vec<(usize, usize)> = if args.scaling {
        vec![
            (2_000, 10),
            (args.files, args.changes),
            (args.files, 200.min(args.files)),
            (args.files, 1_000.min(args.files)),
        ]
    } else {
        vec![(args.files, args.changes)]
    };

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
    println!("saved {}", path.display());
    Ok(())
}

fn measure_case(binary: &Path, files: usize, changes: usize, runs: usize) -> Result<ProjectRecord> {
    let dir = tempfile::tempdir()?;
    let base = dir.path().join("base");
    let target = dir.path().join("target");
    let changed = generate(&base, &target, files, changes)?;
    let first_changed = target.join(&changed[0]);
    let base_sample = base.join(&changed[0]);

    let daemon_dir = run_directory()?;
    let run_vlie = |extra: &[&str]| -> Result<std::process::Output> {
        Ok(vlie_command(binary, daemon_dir.path(), extra).output()?)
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
        let entry = list
            .as_array()
            .and_then(|arr| arr.iter().find(|s| s["root"] == target_canon))
            .context("sibling session missing from daemon list")?;
        last_shared = entry["shared_entries"].as_u64().unwrap_or(0);
        last_delta = entry["delta_files"].as_u64().unwrap_or(0);
    }

    let _ = run_vlie(&["daemon", "stop"]);

    let mut sorted = samples.clone();
    sorted.sort_by(f64::total_cmp);
    let median = sorted[sorted.len() / 2];
    let within = sorted.iter().filter(|&&s| s < BUDGET_SECS).count();

    println!(
        "attach sibling ({files} files, {changes} modified, {last_shared} shared, delta {last_delta}): \
         median {:.1} ms, min {:.1} ms, max {:.1} ms ({within}/{} within {:.0} ms budget)",
        median * 1e3,
        sorted[0] * 1e3,
        sorted[sorted.len() - 1] * 1e3,
        sorted.len(),
        BUDGET_SECS * 1e3,
    );
    if !rss_deltas_bytes.is_empty() {
        let mut sorted_rss = rss_deltas_bytes.clone();
        sorted_rss.sort_by(f64::total_cmp);
        let median_rss = sorted_rss[sorted_rss.len() / 2] / (1024.0 * 1024.0);
        let base_mib = rss_before.unwrap_or(0) as f64 / (1024.0 * 1024.0);
        println!(
            "daemon RSS: warm base {:.1} MiB, sibling attach delta median {:.1} MiB",
            base_mib, median_rss
        );
    }

    let mut figures = vec![Figure::new("attach", Unit::Seconds, samples)];
    if !rss_deltas_bytes.is_empty() {
        figures.push(Figure::new("rss_delta", Unit::Bytes, rss_deltas_bytes));
    }
    Ok(ProjectRecord {
        language: None,
        invalid_reason: None,
        name: format!("generated {files}-file worktree pair with {changes} changes"),
        figures,
    })
}

fn vlie_command(binary: &Path, daemon_dir: &Path, extra: &[&str]) -> Command {
    let mut command = Command::new(binary);
    command
        .env_remove("VLIE_NO_DAEMON")
        .env_remove("VLIE_DAEMON_ADDRESS")
        .env_remove("VLIE_DAEMON_ADDR")
        .env_remove("VLIE_PHASES")
        .env_remove("VLIE_MEMORY")
        .env_remove("VLIE_ALLOC_STATS")
        .env_remove("VLIE_TIMINGS")
        .env("VLIE_DAEMON_DIR", daemon_dir)
        .env("VLIE_DAEMON_IDLE_SECS", "600")
        .env("VLIE_STORE", "0")
        .args(extra);
    command
}

fn daemon_rss(run_vlie: &dyn Fn(&[&str]) -> Result<std::process::Output>) -> Result<Option<u64>> {
    let output = run_vlie(&["daemon", "status", "--format", "json"])?;
    ensure!(output.status.success(), "daemon status failed");
    let status: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    Ok(status["rss_bytes"].as_u64())
}

fn run_directory() -> Result<tempfile::TempDir> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        Ok(tempfile::Builder::new()
            .prefix("vlie-attach")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(Path::new("/tmp").canonicalize()?)?)
    }
    #[cfg(windows)]
    {
        Ok(tempfile::tempdir()?)
    }
}

fn generate(base: &Path, target: &Path, files: usize, changes: usize) -> Result<Vec<PathBuf>> {
    let file = |i: usize| format!("src/main/java/p{}/C{i}.java", i / PACKAGE);
    for i in 0..files {
        let path = base.join(file(i));
        fs::create_dir_all(path.parent().context("a package directory")?)?;
        fs::write(
            path,
            format!(
                "package p{};\npublic class C{i} {{ int value() {{ return {i}; }} }}\n",
                i / PACKAGE
            ),
        )?;
    }
    fs::write(
        base.join("pom.xml"),
        "<project><modelVersion>4.0.0</modelVersion><groupId>bench</groupId><artifactId>app</artifactId><version>1.0</version></project>\n",
    )?;
    git(base, &["init", "-q"])?;
    git(base, &["add", "-A"])?;
    git(base, &["commit", "-qm", "base"])?;
    let target_name = target.to_str().context("UTF-8 temporary directory")?;
    git(base, &["worktree", "add", "-q", "--detach", target_name])?;
    let step = (files / changes).max(1);
    let mut changed: Vec<PathBuf> = (0..changes)
        .map(|idx| {
            let class_idx = (idx * step).min(files - 1);
            let rel = PathBuf::from(file(class_idx));
            let pkg = class_idx / PACKAGE;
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

fn git(dir: &Path, args: &[&str]) -> Result<()> {
    let status = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=bench",
            "-c",
            "user.email=bench@example.com",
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn vlie_command_isolates_daemon_environment() {
        let daemon_dir = Path::new("/tmp/vlie-attach-test");
        let command = vlie_command(
            Path::new("/usr/bin/vlie"),
            daemon_dir,
            &["daemon", "status"],
        );
        let envs: Vec<(&OsStr, Option<&OsStr>)> = command.get_envs().collect();
        for removed in ["VLIE_NO_DAEMON", "VLIE_DAEMON_ADDRESS", "VLIE_DAEMON_ADDR"] {
            assert!(
                envs.contains(&(OsStr::new(removed), None)),
                "expected {removed} to be removed: {envs:?}"
            );
        }
        assert!(
            envs.contains(&(OsStr::new("VLIE_DAEMON_DIR"), Some(daemon_dir.as_os_str()))),
            "expected VLIE_DAEMON_DIR to be set: {envs:?}"
        );
    }
}
