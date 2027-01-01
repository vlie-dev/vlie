// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask sweep`: remove the build variants in `target/` no build has
//! used for a number of days.
//!
//! Cargo keeps one copy of a crate for each profile, command, feature set,
//! flag set and toolchain it was built with, and never removes one, so a
//! worktree's `target/` grows with every kind of run: one worktree held
//! 1,851 variants in 31 GB after two hours. Cargo 1.100 stores each variant as
//! `target/<profile>/build/<crate>/<hash>/`, a layout `cargo-sweep` 0.8 doesn't
//! read, so this sweep reads it.
//!
//! A variant's last use is the newest access time among its `fingerprint/`
//! files, because every build that considers the variant reads them, while
//! nothing rewrites them when the variant is reused. That needs a file system
//! that records access times: on a `noatime` mount every variant looks unused
//! since it was built. An incremental cache's last use is the newest
//! modification among its sessions, because every build of its target writes
//! a session.
//!
//! The sweep always keeps the most recently used variant of each kind of unit
//! a crate builds, such as its library, its test harness or its build script,
//! however old it is, so a worktree left alone still builds without starting
//! over. An incremental cache is only swept by age, because losing it costs
//! one non-incremental compile of a crate whose variant is kept.
//!
//! It reads only `CARGO_TARGET_DIR` or the workspace's `target/`, not
//! `build.target-dir`, `build.build-dir` or a `target/<triple>/` tree. Sizes
//! count a file once per link, so a hard-linked binary is counted twice.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use std::io::Write as _;

use anyhow::Result;
use clap::Args;

use crate::workspace::{lock_profile, workspace_root};

/// Arguments for `cargo xtask sweep`.
#[derive(Args)]
pub struct SweepArgs {
    /// Remove what no build has used for this many days.
    #[arg(long, default_value_t = 1)]
    days: u64,
    /// List what would be removed, and remove nothing.
    #[arg(long)]
    dry_run: bool,
}

impl SweepArgs {
    /// Default parameters for automatic post-verify cleanup.
    pub fn default_auto() -> Self {
        Self {
            days: 1,
            dry_run: false,
        }
    }
}

/// One build variant or incremental cache and when it was last used.
pub struct BuildUnit {
    path: PathBuf,
    /// The kind of unit of one crate in one profile whose newest member is
    /// always kept, or `None` for an incremental cache, which is swept by age
    /// alone.
    group: Option<String>,
    last_used: SystemTime,
}

impl BuildUnit {
    /// Location of this Cargo build variant or incremental cache.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Most recent use of the fingerprint, or modification of incremental data.
    pub fn last_used(&self) -> SystemTime {
        self.last_used
    }

    /// Bytes occupied by the files below this unit.
    pub fn size(&self) -> u64 {
        size(&self.path)
    }

    /// Remove this unit, discarding the fingerprint before its outputs.
    pub fn remove(&self) -> std::io::Result<()> {
        remove_unit(&self.path)
    }
}

/// Sweep `CARGO_TARGET_DIR` when set, the active worktree's `target/`
/// otherwise.
pub fn run(args: &SweepArgs) -> Result<()> {
    let target = match std::env::var_os("CARGO_TARGET_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => workspace_root()?.join("target"),
    };
    sweep(&target, args)
}

/// Remove, or list under `--dry-run`, every stale unit in the profiles of
/// `target`. A profile a running build holds is skipped, because a unit
/// removed during a build fails that build.
pub fn sweep(target: &Path, args: &SweepArgs) -> Result<()> {
    let age = Duration::from_secs(args.days.saturating_mul(24 * 60 * 60));
    let cutoff = SystemTime::now()
        .checked_sub(age)
        .unwrap_or(SystemTime::UNIX_EPOCH);

    let (mut considered, mut removed, mut freed) = (0, 0, 0);
    let mut failures = Vec::new();
    for profile in subdirectories(target) {
        // Held for the whole profile, so no build starts while its units go.
        let Some(locks) = lock_profile(&profile, false)? else {
            let _ = writeln!(
                std::io::stdout(),
                "skipped {}: a build holds it",
                profile.display()
            );
            continue;
        };
        // Cargo leaves its lock in each profile it builds, so a directory
        // without one isn't Cargo's to sweep.
        if locks.is_empty() {
            continue;
        }
        let units = units(&profile);
        considered += units.len();
        for unit in stale(&units, cutoff) {
            let bytes = unit.size();
            if args.dry_run {
                let _ = writeln!(
                    std::io::stdout(),
                    "{:>9}  {}",
                    gib(bytes),
                    unit.path().display()
                );
            } else if let Err(e) = unit.remove() {
                failures.push(format!("{}: {e}", unit.path().display()));
                continue;
            }
            removed += 1;
            freed += bytes;
        }
    }

    let verb = if args.dry_run {
        "Would remove"
    } else {
        "Removed"
    };
    let _ = writeln!(
        std::io::stdout(),
        "{verb} {removed} of {considered} unit(s), {}, unused for {} day(s), from {}.",
        gib(freed),
        args.days,
        target.display()
    );
    if failures.is_empty() {
        Ok(())
    } else {
        for failure in &failures {
            let _ = writeln!(std::io::stderr(), "could not remove {failure}");
        }
        anyhow::bail!("{} unit(s) could not be removed", failures.len())
    }
}

/// Remove a unit's fingerprint before its outputs, so a removal cut short
/// leaves a unit Cargo rebuilds, not a fingerprint naming outputs that are
/// gone.
fn remove_unit(unit: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(unit.join("fingerprint")) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    std::fs::remove_dir_all(unit)
}

/// Every unit last used before `cutoff`, except the newest of each group,
/// which the next build of that kind of unit would reuse.
pub fn stale(units: &[BuildUnit], cutoff: SystemTime) -> Vec<&BuildUnit> {
    let mut newest: BTreeMap<&str, SystemTime> = BTreeMap::new();
    for unit in units {
        if let Some(group) = &unit.group {
            let latest = newest.entry(group).or_insert(unit.last_used);
            *latest = (*latest).max(unit.last_used);
        }
    }
    units
        .iter()
        .filter(|u| u.last_used() < cutoff)
        .filter(|u| {
            u.group
                .as_deref()
                .is_none_or(|group| newest.get(group) != Some(&u.last_used()))
        })
        .collect()
}

/// Every build variant and incremental cache in one profile directory.
pub fn units(profile: &Path) -> Vec<BuildUnit> {
    let mut units = Vec::new();
    for krate in subdirectories(&profile.join("build")) {
        for variant in subdirectories(&krate) {
            let fingerprint = variant.join("fingerprint");
            let last_used = newest(&fingerprint, |m| m.accessed())
                .or_else(|| newest(&variant, |m| m.modified()))
                .unwrap_or(SystemTime::UNIX_EPOCH);
            let group = format!("{}/{}", krate.display(), kind(&variant));
            units.push(BuildUnit {
                path: variant,
                group: Some(group),
                last_used,
            });
        }
    }
    for cache in subdirectories(&profile.join("incremental")) {
        let last_used = newest(&cache, |m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        units.push(BuildUnit {
            path: cache,
            group: None,
            last_used,
        });
    }
    units
}

/// The kind of unit a variant is: its fingerprint's name, such as
/// `lib-vlie_common` or `test-lib-vlie_common`, and what it produced, a
/// library, an executable or metadata only, which tells a `cargo check`
/// variant from a build.
fn kind(variant: &Path) -> String {
    let name = std::fs::read_dir(variant.join("fingerprint"))
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| {
            !name.starts_with("dep-")
                && !name.starts_with("output-")
                && !name.ends_with(".json")
                && name != "invoked.timestamp"
        })
        .min()
        .unwrap_or_default();
    let outputs: Vec<String> = std::fs::read_dir(variant.join("out"))
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    let produced = if outputs.iter().any(|o| o.ends_with(".rlib")) {
        "rlib"
    } else if outputs.iter().any(|o| !o.contains('.')) {
        "bin"
    } else {
        "meta"
    };
    format!("{name}:{produced}")
}

/// The directories directly under `dir`, sorted; none when it can't be read.
fn subdirectories(dir: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .map(|entry| entry.path())
        .collect();
    dirs.sort();
    dirs
}

/// The newest of `time` over the entries directly under `dir`.
fn newest(
    dir: &Path,
    time: impl Fn(&std::fs::Metadata) -> std::io::Result<SystemTime>,
) -> Option<SystemTime> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|entry| entry.ok()?.metadata().ok())
        .filter_map(|metadata| time(&metadata).ok())
        .max()
}

/// The bytes of every file under `path`.
fn size(path: &Path) -> u64 {
    std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| match entry.file_type() {
            Ok(t) if t.is_dir() => size(&entry.path()),
            Ok(_) => entry.metadata().map_or(0, |m| m.len()),
            Err(_) => 0,
        })
        .sum()
}

fn gib(bytes: u64) -> String {
    format!("{:.2} GiB", bytes as f64 / f64::from(1u32 << 30))
}
