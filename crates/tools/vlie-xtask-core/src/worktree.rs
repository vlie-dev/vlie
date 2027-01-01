// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask worktree-seed`: clone a donor worktree's `target/<profile>`
//! into the active worktree using filesystem copy-on-write (APFS `cp -c` on
//! macOS, `cp --reflink=auto` on Linux, with a plain recursive copy fallback).
//!
//! Seeding a new agent worktree with copy-on-write gives it a warm Cargo build
//! cache in about a second with near-zero initial disk allocation, eliminating
//! both cold multi-minute compiles of the dependencies and the `56 GiB * N`
//! disk explosion across parallel agent worktrees. The copy keeps every
//! file's modification time, because Cargo compares them with the sources':
//! a crate whose sources are newer than the donor's build is compiled again.

use std::path::{Component, Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::Args;

use std::io::Write as _;

use crate::filesystem::copy_cow;
use crate::workspace::{lock_profile, workspace_root};

/// Arguments for `cargo xtask worktree-seed`.
#[derive(Args)]
pub struct WorktreeSeedArgs {
    /// Path to the donor worktree whose `target/<profile>` is cloned.
    /// Defaults to the first other git worktree of this repository that has
    /// one.
    #[arg(long)]
    from: Option<PathBuf>,
    #[command(flatten)]
    options: SeedOptions,
}

/// Options for seeding one worktree's Cargo profile from another.
#[derive(Args)]
pub struct SeedOptions {
    /// Cargo profile directory under `target/` to seed.
    #[arg(long, default_value = "debug")]
    pub profile: String,
    /// Overwrite an existing `target/<profile>` in the current worktree.
    #[arg(long)]
    pub force: bool,
    /// Wait for a running build of either worktree instead of failing.
    #[arg(long)]
    pub wait: bool,
}

/// Seeds this worktree's `target/<profile>` directory from a sibling worktree.
pub fn run(args: &WorktreeSeedArgs) -> Result<()> {
    let dest_root = workspace_root()?;
    let donor_root = match &args.from {
        Some(path) => path
            .canonicalize()
            .with_context(|| format!("resolving donor path {}", path.display()))?,
        None => discover_donor_worktree(&dest_root, &args.options.profile)?,
    };
    seed(&donor_root, &dest_root, &args.options)
}

/// Clone `target/<profile>` of `donor_root` into `dest_root`.
///
/// Everything that can refuse the clone, and the clone itself, comes before
/// the worktree loses the build directory it has.
pub fn seed(donor_root: &Path, dest_root: &Path, args: &SeedOptions) -> Result<()> {
    let profile = Path::new(&args.profile);
    let mut parts = profile.components();
    if profile.as_os_str().is_empty() || !parts.all(|part| matches!(part, Component::Normal(_))) {
        bail!(
            "--profile takes a directory under target/, such as `debug`, not `{}`",
            args.profile
        );
    }

    let donor_profile = donor_root.join("target").join(profile);
    let donor_profile = donor_profile
        .canonicalize()
        .with_context(|| format!("finding the donor's {}", donor_profile.display()))?;
    let dest_target = dest_root.join("target");
    let dest_profile = dest_target.join(profile);
    if dest_profile
        .canonicalize()
        .is_ok_and(|own| own == donor_profile)
    {
        bail!(
            "the current worktree builds in {} itself; pass --from <other-worktree>",
            donor_profile.display()
        );
    }
    let replaces = dest_profile.exists();
    if replaces && !args.force {
        bail!(
            "{} already exists; pass --force to replace it",
            dest_profile.display()
        );
    }

    // A donor's build in progress would be copied half-written, and one of
    // this worktree would lose its files. Every seed locks in the order of the
    // paths, or two in opposite directions would wait for each other.
    let mut locks = Vec::new();
    let mut builds = vec![donor_profile.clone()];
    if replaces {
        let own = dest_profile.canonicalize();
        builds.push(own.with_context(|| format!("finding {}", dest_profile.display()))?);
    }
    builds.sort();
    for built in &builds {
        let Some(held) = lock_profile(built, args.wait)? else {
            bail!(
                "a build holds {}; rerun with --wait or once it finishes",
                built.display()
            );
        };
        locks.extend(held);
    }

    let started = std::time::Instant::now();
    std::fs::create_dir_all(&dest_target)
        .with_context(|| format!("creating {}", dest_target.display()))?;
    let staging = tempfile::Builder::new()
        .prefix(".seed-")
        .tempdir_in(&dest_target)
        .with_context(|| format!("creating a directory in {}", dest_target.display()))?;
    let copy = staging.path().join("profile");
    let mode = copy_cow(&donor_profile, &copy)?;
    if replaces {
        std::fs::remove_dir_all(&dest_profile)
            .with_context(|| format!("removing existing {}", dest_profile.display()))?;
    }
    if let Some(parent) = dest_profile.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    std::fs::rename(&copy, &dest_profile)
        .with_context(|| format!("moving the copy to {}", dest_profile.display()))?;

    let _ = writeln!(
        std::io::stdout(),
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
pub fn parse_porcelain_worktrees(porcelain: &str) -> Vec<PathBuf> {
    porcelain
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "))
        .map(PathBuf::from)
        .collect()
}
