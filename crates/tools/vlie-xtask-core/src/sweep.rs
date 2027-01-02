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

use crate::filesystem::{
    OsFiles,
    effects::{EntryKind, FileSystem},
};
use crate::locks::{LockPort, OsLocks};
use crate::workspace::{lock_profile_with, workspace_root};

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
    /// A named build variant whose group keeps the newest member.
    pub fn variant(path: PathBuf, group: String, last_used: SystemTime) -> Self {
        Self {
            path,
            group: Some(group),
            last_used,
        }
    }

    /// An incremental cache that is swept strictly by age.
    pub fn incremental(path: PathBuf, last_used: SystemTime) -> Self {
        Self {
            path,
            group: None,
            last_used,
        }
    }

    /// Location of this Cargo build variant or incremental cache.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Most recent use of the fingerprint, or modification of incremental data.
    pub fn last_used(&self) -> SystemTime {
        self.last_used
    }

    /// Bytes occupied by the files below this unit.
    pub fn size(&self, files: &dyn FileSystem) -> u64 {
        size(files, &self.path)
    }

    /// Remove this unit, discarding the fingerprint before its outputs.
    pub fn remove(&self, files: &mut dyn FileSystem) -> std::io::Result<()> {
        remove_unit(files, &self.path)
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
/// `target`. A profile a running build holds is skipped.
pub fn sweep(target: &Path, args: &SweepArgs) -> Result<()> {
    let report = sweep_with(&mut OsFiles, &OsLocks, target, args, SystemTime::now())?;
    for profile in report.busy_profiles {
        let _ = writeln!(
            std::io::stdout(),
            "skipped {}: a build holds it",
            profile.display()
        );
    }
    if args.dry_run {
        for (path, bytes) in &report.removed {
            let _ = writeln!(std::io::stdout(), "{:>9}  {}", gib(*bytes), path.display());
        }
    }
    let verb = if args.dry_run {
        "Would remove"
    } else {
        "Removed"
    };
    let _ = writeln!(
        std::io::stdout(),
        "{verb} {} of {} unit(s), {}, unused for {} day(s), from {}.",
        report.removed.len(),
        report.considered,
        gib(report.freed),
        args.days,
        target.display()
    );
    if report.failures.is_empty() {
        Ok(())
    } else {
        for failure in &report.failures {
            let _ = writeln!(std::io::stderr(), "could not remove {failure}");
        }
        anyhow::bail!("{} unit(s) could not be removed", report.failures.len())
    }
}

/// The effects and decisions of sweeping one target directory.
#[derive(Default)]
pub struct SweepReport {
    /// Number of Cargo units examined in exclusively owned profiles.
    pub considered: usize,
    /// Selected paths and their sizes, successfully removed or selected for dry run.
    pub removed: Vec<(PathBuf, u64)>,
    /// Total bytes of the selected units.
    pub freed: u64,
    /// Profiles whose Cargo lock is held by another build.
    pub busy_profiles: Vec<PathBuf>,
    /// Failures removing selected units, in traversal order.
    pub failures: Vec<String>,
}

/// Sweeps through explicit filesystem and lock sources at the given time.
/// A profile's locks live until its units have been processed.
pub fn sweep_with<L: LockPort>(
    files: &mut dyn FileSystem,
    locks: &L,
    target: &Path,
    args: &SweepArgs,
    now: SystemTime,
) -> Result<SweepReport> {
    let age = Duration::from_secs(args.days.saturating_mul(24 * 60 * 60));
    let cutoff = now.checked_sub(age).unwrap_or(SystemTime::UNIX_EPOCH);
    let mut report = SweepReport::default();
    for profile in real_children(files, target) {
        let Some(held) = lock_profile_with(locks, &profile, false)? else {
            report.busy_profiles.push(profile);
            continue;
        };
        if held.is_empty() {
            continue;
        }
        let units = units(files, &profile);
        report.considered += units.len();
        for unit in stale(&units, cutoff) {
            let bytes = unit.size(files);
            if !args.dry_run
                && let Err(error) = unit.remove(files)
            {
                report
                    .failures
                    .push(format!("{}: {error}", unit.path().display()));
                continue;
            }
            report.removed.push((unit.path().to_path_buf(), bytes));
            report.freed = report.freed.saturating_add(bytes);
        }
    }
    Ok(report)
}

/// Remove a unit's fingerprint before its outputs, so an interrupted sweep
/// leaves a unit Cargo rebuilds, not a fingerprint naming missing outputs.
fn remove_unit(files: &mut dyn FileSystem, unit: &Path) -> std::io::Result<()> {
    match files.remove_tree(&unit.join("fingerprint")) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    files.remove_tree(unit)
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
pub fn units(files: &dyn FileSystem, profile: &Path) -> Vec<BuildUnit> {
    let mut units = Vec::new();
    for krate in subdirectories(files, &profile.join("build")) {
        for variant in subdirectories(files, &krate) {
            let fingerprint = variant.join("fingerprint");
            let last_used = newest(files, &fingerprint, |fs, path| fs.accessed(path)).and_then(
                |time| match time {
                    Some(time) => Ok(time),
                    None => newest(files, &variant, |fs, path| fs.modified(path))
                        .and_then(|time| time.map_or_else(|| files.modified(&variant), Ok)),
                },
            );
            let (Ok(last_used), Ok(kind)) = (last_used, kind(files, &variant)) else {
                continue;
            };
            let group = format!("{}/{kind}", krate.display());
            units.push(BuildUnit::variant(variant, group, last_used));
        }
    }
    for cache in subdirectories(files, &profile.join("incremental")) {
        if let Ok(last_used) = newest(files, &cache, |fs, path| fs.modified(path))
            .and_then(|time| time.map_or_else(|| files.modified(&cache), Ok))
        {
            units.push(BuildUnit::incremental(cache, last_used));
        }
    }
    units
}

/// The kind of unit a variant is: its fingerprint's name, such as
/// `lib-vlie_common` or `test-lib-vlie_common`, and what it produced, a
/// library, an executable or metadata only, which tells a `cargo check`
/// variant from a build.
fn kind(files: &dyn FileSystem, variant: &Path) -> std::io::Result<String> {
    let name = children_or_missing(files, &variant.join("fingerprint"))?
        .into_iter()
        .filter_map(|path| path.file_name()?.to_str().map(str::to_owned))
        .filter(|name| {
            !name.starts_with("dep-")
                && !name.starts_with("output-")
                && !name.ends_with(".json")
                && name != "invoked.timestamp"
        })
        .min()
        .unwrap_or_default();
    let outputs = children_or_missing(files, &variant.join("out"))?;
    let produced = if outputs
        .iter()
        .any(|path| path.extension().is_some_and(|ext| ext == "rlib"))
    {
        "rlib"
    } else if outputs.iter().any(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| !name.contains('.'))
    }) {
        "bin"
    } else {
        "meta"
    };
    Ok(format!("{name}:{produced}"))
}

/// Immediate real directories, sorted; none when they cannot be read.
fn subdirectories(files: &dyn FileSystem, dir: &Path) -> Vec<PathBuf> {
    if !files
        .entry_kind(dir)
        .is_ok_and(|kind| kind == EntryKind::Directory)
    {
        return Vec::new();
    }
    real_children(files, dir)
}

/// An explicitly selected target can itself be an alias, but none of its
/// descendant directories may be a symbolic link.
fn real_children(files: &dyn FileSystem, dir: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<_> = files
        .children(dir)
        .into_iter()
        .flatten()
        .filter(|path| {
            files
                .entry_kind(path)
                .is_ok_and(|kind| kind == EntryKind::Directory)
        })
        .collect();
    dirs.sort();
    dirs
}

fn children_or_missing(files: &dyn FileSystem, dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    match files.entry_kind(dir) {
        Ok(EntryKind::Directory) => files.children(dir),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
        Ok(_) => Err(std::io::ErrorKind::NotADirectory.into()),
    }
}

fn newest(
    files: &dyn FileSystem,
    dir: &Path,
    time: impl Fn(&dyn FileSystem, &Path) -> std::io::Result<SystemTime>,
) -> std::io::Result<Option<SystemTime>> {
    let mut latest = None;
    for path in children_or_missing(files, dir)? {
        let stamp = time(files, &path)?;
        latest = Some(latest.map_or(stamp, |previous: SystemTime| previous.max(stamp)));
    }
    Ok(latest)
}

/// The bytes of every file below `path`, without following directory links.
fn size(files: &dyn FileSystem, path: &Path) -> u64 {
    let mut pending = vec![path.to_path_buf()];
    let mut bytes = 0u64;
    while let Some(directory) = pending.pop() {
        for child in files.children(&directory).into_iter().flatten() {
            if files
                .entry_kind(&child)
                .is_ok_and(|kind| kind == EntryKind::Directory)
            {
                pending.push(child);
            } else {
                bytes = bytes.saturating_add(files.file_len(&child).unwrap_or_default());
            }
        }
    }
    bytes
}

fn gib(bytes: u64) -> String {
    format!("{:.2} GiB", bytes as f64 / f64::from(1u32 << 30))
}
