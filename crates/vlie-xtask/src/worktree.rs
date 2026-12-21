// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask worktree-seed`: clone a donor worktree's `target/<profile>`
//! into the active worktree using filesystem copy-on-write (APFS `cp -c` on
//! macOS, `cp --reflink=auto` on Linux, with a plain recursive copy fallback).
//!
//! Seeding a new agent worktree with copy-on-write gives it a warm Cargo build
//! cache in about a second with near-zero initial disk allocation, eliminating
//! both cold multi-minute compiles and the `56 GiB * N` disk explosion across
//! parallel agent worktrees.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::Args;

use crate::workspace::workspace_root;

/// Arguments for `cargo xtask worktree-seed`.
#[derive(Args)]
pub(crate) struct WorktreeSeedArgs {
    /// Path to the donor worktree whose `target/<profile>` is cloned.
    /// Defaults to the primary git worktree of this repository.
    #[arg(long)]
    from: Option<PathBuf>,
    /// Cargo profile directory under `target/` to seed.
    #[arg(long, default_value = "debug")]
    profile: String,
    /// Overwrite an existing `target/<profile>` in the current worktree.
    #[arg(long)]
    force: bool,
    /// Block until the donor's Cargo build lock is released instead of failing.
    #[arg(long)]
    wait: bool,
}

pub(crate) fn run(args: WorktreeSeedArgs) -> Result<()> {
    let dest_root = workspace_root()?;
    let donor_root = match args.from {
        Some(path) => path
            .canonicalize()
            .with_context(|| format!("resolving donor path {}", path.display()))?,
        None => discover_donor_worktree(&dest_root, &args.profile)?,
    };

    if donor_root == dest_root {
        bail!(
            "donor worktree {} is the current worktree; pass --from <other-worktree>",
            donor_root.display()
        );
    }

    let donor_profile = donor_root.join("target").join(&args.profile);
    if !donor_profile.is_dir() {
        bail!(
            "donor profile directory {} does not exist",
            donor_profile.display()
        );
    }

    let dest_target = dest_root.join("target");
    let dest_profile = dest_target.join(&args.profile);
    if dest_profile.exists() {
        if !args.force {
            bail!(
                "{} already exists; pass --force to replace it",
                dest_profile.display()
            );
        }
        std::fs::remove_dir_all(&dest_profile)
            .with_context(|| format!("removing existing {}", dest_profile.display()))?;
    }

    // Hold the donor's profile locks while cloning so we never capture a
    // half-written build artifact from an active compile.
    let _donor_locks = lock_donor_profile(&donor_profile, args.wait)?;

    std::fs::create_dir_all(&dest_target)
        .with_context(|| format!("creating {}", dest_target.display()))?;

    let started = std::time::Instant::now();
    let mode = copy_cow(&donor_profile, &dest_profile)?;

    // Strip copied Cargo locks so the seeded worktree starts unlocked.
    for lock in [".cargo-lock", ".cargo-build-lock"] {
        let _ = std::fs::remove_file(dest_profile.join(lock));
    }

    println!(
        "Seeded {} from {} in {:.2}s ({mode}).",
        dest_profile.display(),
        donor_profile.display(),
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

/// Find the first sibling git worktree other than `current` that has a
/// populated `target/<profile>` directory.
fn discover_donor_worktree(current: &Path, profile: &str) -> Result<PathBuf> {
    let output = Command::new("git")
        .args(["worktree", "list", "--porcelain"])
        .current_dir(current)
        .output()
        .context("running `git worktree list --porcelain`")?;
    if !output.status.success() {
        bail!(
            "`git worktree list --porcelain` failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let current_canon = current
        .canonicalize()
        .unwrap_or_else(|_| current.to_path_buf());
    for candidate in parse_porcelain_worktrees(&stdout) {
        let canon = candidate.canonicalize().unwrap_or(candidate);
        if canon != current_canon && canon.join("target").join(profile).is_dir() {
            return Ok(canon);
        }
    }
    bail!("no sibling git worktree holds target/{profile}; pass --from <worktree> explicitly");
}

/// Parse `worktree <path>` lines from `git worktree list --porcelain`.
fn parse_porcelain_worktrees(porcelain: &str) -> Vec<PathBuf> {
    porcelain
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "))
        .map(PathBuf::from)
        .collect()
}

fn lock_donor_profile(profile: &Path, wait: bool) -> Result<Vec<File>> {
    let mut held = Vec::new();
    for name in [".cargo-lock", ".cargo-build-lock"] {
        let path = profile.join(name);
        let Ok(file) = File::options().read(true).write(true).open(&path) else {
            continue;
        };
        if wait {
            file.lock()
                .with_context(|| format!("waiting for donor lock {}", path.display()))?;
        } else if file.try_lock().is_err() {
            bail!(
                "donor {} holds an active Cargo build lock ({name}); rerun with --wait or once the donor build finishes",
                profile.display()
            );
        }
        held.push(file);
    }
    Ok(held)
}

fn copy_cow(src: &Path, dst: &Path) -> Result<&'static str> {
    let mut cmd = Command::new("cp");
    if cfg!(target_os = "macos") {
        cmd.arg("-cR");
    } else {
        cmd.args(["--reflink=auto", "-R"]);
    }
    let status = cmd
        .arg(src)
        .arg(dst)
        .status()
        .with_context(|| format!("cloning {} -> {}", src.display(), dst.display()))?;
    if status.success() {
        return Ok("copy-on-write");
    }

    // Fall back gracefully when the underlying filesystem or `cp` binary does
    // not support reflinks or APFS clones (for example cross-mount Docker
    // bind mounts or non-GNU `cp`).
    if dst.exists() {
        let _ = std::fs::remove_dir_all(dst);
    }
    let fallback = Command::new("cp")
        .arg("-R")
        .arg(src)
        .arg(dst)
        .status()
        .with_context(|| format!("copying {} -> {}", src.display(), dst.display()))?;
    if !fallback.success() {
        bail!(
            "copy of {} -> {} failed with {fallback} (after copy-on-write exited with {status})",
            src.display(),
            dst.display()
        );
    }
    Ok("plain copy fallback")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_cow_clones_directory_tree() {
        let base = std::env::temp_dir().join(format!("vlie-worktree-seed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src = base.join("src");
        let dst = base.join("dst");
        std::fs::create_dir_all(src.join("deps")).unwrap();
        std::fs::write(src.join("deps/sample.rlib"), b"ok").unwrap();

        let mode = copy_cow(&src, &dst).unwrap();
        assert!(!mode.is_empty());
        assert_eq!(std::fs::read(dst.join("deps/sample.rlib")).unwrap(), b"ok");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn parses_git_worktree_porcelain_paths() {
        let sample = "\
worktree /repo/vlie
HEAD b51202dd5
branch refs/heads/main

worktree /repo/vlie-agent-1
HEAD b51202dd5
branch refs/heads/feat/x
";
        assert_eq!(
            parse_porcelain_worktrees(sample),
            vec![
                PathBuf::from("/repo/vlie"),
                PathBuf::from("/repo/vlie-agent-1")
            ]
        );
    }
}
