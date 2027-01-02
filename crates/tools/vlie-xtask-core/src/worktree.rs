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

use crate::filesystem::{
    OsFiles, copy_cow,
    effects::{EntryKind, FileSystem, resolve_for_creation},
};
use crate::locks::{LockAccess, LockPort, OsLocks};
use crate::workspace::{CARGO_LOCKS, lock_profile_files, workspace_root};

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
///
/// # Errors
/// A donor cannot be selected, a build holds a needed lock, or the copy cannot be installed.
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

/// Validated source, destination and ordered lock set for a worktree seed.
pub struct SeedPlan {
    donor_profile: PathBuf,
    dest_target: PathBuf,
    dest_profile: PathBuf,
    builds: Vec<PathBuf>,
    replaces: bool,
}

impl SeedPlan {
    /// Validates the profile and resolves the source and destination.
    ///
    /// # Errors
    /// The profile is invalid, overlaps the donor, or cannot be accessed.
    pub fn resolve(
        files: &dyn FileSystem,
        donor_root: &Path,
        dest_root: &Path,
        args: &SeedOptions,
    ) -> Result<Self> {
        let profile = Path::new(&args.profile);
        if profile.as_os_str().is_empty()
            || !profile
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
        {
            bail!(
                "--profile takes a directory under target/, such as `debug`, not `{}`",
                args.profile
            );
        }
        let donor_profile = donor_root.join("target").join(profile);
        let donor_profile = files
            .canonicalize(&donor_profile)
            .with_context(|| format!("finding the donor's {}", donor_profile.display()))?;
        anyhow::ensure!(
            files.is_dir(&donor_profile),
            "the donor's {} is not a directory",
            donor_profile.display()
        );
        let dest_target = dest_root.join("target");
        let dest_profile = dest_target.join(profile);
        let replaces = present(files, &dest_profile)?;
        let mut builds = vec![donor_profile.clone()];
        if replaces {
            let own = files
                .canonicalize(&dest_profile)
                .with_context(|| format!("finding {}", dest_profile.display()))?;
            if own == donor_profile {
                bail!(
                    "the current worktree builds in {} itself; pass --from <other-worktree>",
                    donor_profile.display()
                );
            }
            anyhow::ensure!(
                !own.starts_with(&donor_profile) && !donor_profile.starts_with(&own),
                "the destination and donor profiles overlap"
            );
            anyhow::ensure!(
                files.is_dir(&own),
                "{} is not a build directory",
                dest_profile.display()
            );
            anyhow::ensure!(
                files.entry_kind(&dest_profile)? == EntryKind::Directory,
                "{} is not a real build directory",
                dest_profile.display()
            );
            anyhow::ensure!(
                args.force,
                "{} already exists; pass --force to replace it",
                dest_profile.display()
            );
            builds.push(own);
        }
        let staging_parent = resolve_for_creation(files, &dest_target)
            .with_context(|| format!("resolving {}", dest_target.display()))?;
        anyhow::ensure!(
            !staging_parent.starts_with(&donor_profile),
            "the staging directory would be within the donor profile"
        );
        if !replaces {
            let own = resolve_for_creation(files, &dest_profile)
                .with_context(|| format!("resolving {}", dest_profile.display()))?;
            anyhow::ensure!(
                !own.starts_with(&donor_profile) && !donor_profile.starts_with(&own),
                "the destination and donor profiles overlap"
            );
        }
        // Both directions use the same order, preventing crossed waits.
        builds.sort();
        Ok(Self {
            donor_profile,
            dest_target,
            dest_profile,
            builds,
            replaces,
        })
    }

    /// Canonical source of the copy.
    pub fn donor(&self) -> &Path {
        &self.donor_profile
    }

    /// Path of the installed profile.
    pub fn destination(&self) -> &Path {
        &self.dest_profile
    }

    /// Acquires the plan's build locks in canonical path order, releasing
    /// any previously acquired locks if a later build is busy or errors.
    ///
    /// # Errors
    /// A requested lock cannot be opened or acquired.
    pub fn hold_locks<L: LockPort>(&self, locks: &L, wait: bool) -> Result<Vec<L::Guard>> {
        let mut held = Vec::new();
        for built in &self.builds {
            let Some(profile) = lock_profile_files(locks, built, wait, LockAccess::Create)? else {
                bail!(
                    "a build holds {}; rerun with --wait or once it finishes",
                    built.display()
                );
            };
            held.extend(profile);
        }
        Ok(held)
    }

    /// Installs a completed copy. Existing Cargo lock files stay at their
    /// original paths and retain their identity while the other entries move.
    /// A failed installation restores the old contents or retains their
    /// backup for recovery.
    ///
    /// # Errors
    /// The staged copy or previous contents cannot be installed or restored.
    pub fn install(&self, files: &mut dyn FileSystem, copy: &Path, backup: &Path) -> Result<()> {
        if let Some(parent) = self.dest_profile.parent() {
            files
                .create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        anyhow::ensure!(
            present(files, &self.dest_profile)? == self.replaces,
            "{} changed while staging the copy",
            self.dest_profile.display()
        );
        if !self.replaces {
            return files
                .rename(copy, &self.dest_profile)
                .with_context(|| format!("moving the copy to {}", self.dest_profile.display()));
        }
        let own = files.canonicalize(&self.dest_profile)?;
        anyhow::ensure!(
            files.entry_kind(&self.dest_profile)? == EntryKind::Directory
                && own != self.donor_profile
                && self.builds.contains(&own),
            "{} changed while staging the copy",
            self.dest_profile.display()
        );
        replace_contents(files, copy, &self.dest_profile, backup)
    }
}

/// Moves profile contents through a reversible sequence without replacing
/// the directory or the inodes Cargo's waiters are already holding.
fn replace_contents(
    files: &mut dyn FileSystem,
    copy: &Path,
    destination: &Path,
    backup: &Path,
) -> Result<()> {
    let names = |files: &dyn FileSystem, directory: &Path| -> Result<Vec<std::ffi::OsString>> {
        let mut names: Vec<_> = files
            .children(directory)?
            .into_iter()
            .filter_map(|path| path.file_name().map(std::ffi::OsStr::to_owned))
            .filter(|name| !CARGO_LOCKS.iter().any(|lock| name.as_os_str() == *lock))
            .collect();
        names.sort();
        Ok(names)
    };
    let rank = |name: &std::ffi::OsStr| match name.to_str() {
        Some(".fingerprint") => 0,
        Some("build") => 1,
        _ => 2,
    };
    let mut old = names(files, destination)?;
    let mut new = names(files, copy)?;
    // Discard old fingerprints before outputs; publish the copied
    // fingerprints only once all other contents have arrived.
    old.sort_by_key(|name| rank(name));
    new.sort_by_key(|name| std::cmp::Reverse(rank(name)));
    files
        .create_dir(backup)
        .with_context(|| format!("creating backup {}", backup.display()))?;
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let transfers = old
        .into_iter()
        .map(|name| (destination.join(&name), backup.join(name)))
        .chain(
            new.into_iter()
                .map(|name| (copy.join(&name), destination.join(name))),
        );
    for (from, to) in transfers {
        if let Err(error) = files.rename(&from, &to) {
            for (from, to) in moved.into_iter().rev() {
                if let Err(restore) = files.rename(&to, &from) {
                    // A failed reversal must not overwrite an installed entry
                    // when restoring its old counterpart.
                    bail!(
                        "restoring the previous profile from {} failed at {}: {restore}; installation failed: {error}",
                        backup.display(),
                        from.display()
                    );
                }
            }
            files
                .remove_tree(backup)
                .with_context(|| format!("removing empty backup {}", backup.display()))?;
            return Err(error)
                .with_context(|| format!("moving {} to {}", from.display(), to.display()));
        }
        moved.push((from, to));
    }
    Ok(())
}

fn present(files: &dyn FileSystem, path: &Path) -> Result<bool> {
    match files.entry_kind(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
    }
}

/// Clone `target/<profile>` of `donor_root` into `dest_root`, preserving the
/// previous profile until the copy is complete and installed.
///
/// # Errors
/// The seed plan, locking, copy, or installation fails.
pub fn seed(donor_root: &Path, dest_root: &Path, args: &SeedOptions) -> Result<()> {
    let mut files = OsFiles;
    let plan = SeedPlan::resolve(&files, donor_root, dest_root, args)?;
    let _locks = plan.hold_locks(&OsLocks, args.wait)?;
    let started = std::time::Instant::now();
    files
        .create_dir_all(&plan.dest_target)
        .with_context(|| format!("creating {}", plan.dest_target.display()))?;
    let staging = tempfile::Builder::new()
        .prefix(".seed-")
        .tempdir_in(&plan.dest_target)
        .with_context(|| format!("creating a directory in {}", plan.dest_target.display()))?;
    let copy = staging.path().join("profile");
    let backup = staging.path().join("previous");
    let mode = copy_cow(plan.donor(), &copy)?;
    if let Err(error) = plan.install(&mut files, &copy, &backup) {
        if present(&files, &backup).unwrap_or(true) {
            let kept = staging.keep();
            return Err(error).with_context(|| {
                format!("the previous profile was retained in {}", kept.display())
            });
        }
        return Err(error);
    }
    let _ = writeln!(
        std::io::stdout(),
        "Seeded {} from {} in {:.2}s ({mode}).",
        plan.destination().display(),
        plan.donor().display(),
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
    select_donor(
        &OsFiles,
        current,
        profile,
        parse_porcelain_worktrees(&stdout),
    )
}

/// Selects the first other worktree with a populated profile directory,
/// resolving aliases before comparison with the current worktree.
///
/// # Errors
/// No sibling has the requested profile.
pub fn select_donor(
    files: &dyn FileSystem,
    current: &Path,
    profile: &str,
    candidates: impl IntoIterator<Item = PathBuf>,
) -> Result<PathBuf> {
    let current_canon = files
        .canonicalize(current)
        .unwrap_or_else(|_| current.to_path_buf());
    for candidate in candidates {
        let canonical = files.canonicalize(&candidate).unwrap_or(candidate);
        if canonical != current_canon && files.is_dir(&canonical.join("target").join(profile)) {
            return Ok(canonical);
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
