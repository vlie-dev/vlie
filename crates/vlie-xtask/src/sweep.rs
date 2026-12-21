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
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::Result;
use clap::Args;

/// Arguments for `cargo xtask sweep`.
#[derive(Args)]
pub(crate) struct SweepArgs {
    /// Remove what no build has used for this many days.
    #[arg(long, default_value_t = 1)]
    days: u64,
    /// List what would be removed, and remove nothing.
    #[arg(long)]
    dry_run: bool,
}

impl SweepArgs {
    /// Default parameters for automatic post-verify cleanup.
    pub(crate) fn default_auto() -> Self {
        Self {
            days: 1,
            dry_run: false,
        }
    }
}

/// One build variant or incremental cache, when it was last used and its size.
struct Unit {
    path: PathBuf,
    /// The kind of unit of one crate in one profile whose newest member is
    /// always kept, or `None` for an incremental cache, which is swept by age
    /// alone.
    group: Option<String>,
    last_used: SystemTime,
    bytes: u64,
}

/// Remove, or list under `--dry-run`, every stale unit in the target
/// directory. A profile a running build holds is skipped, because a unit
/// removed during a build fails that build.
pub(crate) fn run(args: &SweepArgs) -> Result<()> {
    let target = target_dir();
    let age = Duration::from_secs(args.days.saturating_mul(24 * 60 * 60));
    let cutoff = SystemTime::now()
        .checked_sub(age)
        .unwrap_or(SystemTime::UNIX_EPOCH);

    let (mut considered, mut removed, mut freed) = (0, 0, 0);
    let mut failures = Vec::new();
    for profile in subdirectories(&target) {
        // Held for the whole profile, so no build starts while its units go.
        let Some(_locks) = lock_profile(&profile) else {
            println!("skipped {}: a build holds it", profile.display());
            continue;
        };
        let units = units(&profile);
        considered += units.len();
        let mut stale = stale(&units, cutoff);
        stale.sort_by_key(|u| std::cmp::Reverse(u.bytes));
        for unit in stale {
            if args.dry_run {
                if removed < 20 {
                    println!("{:>9}  {}", gib(unit.bytes), unit.path.display());
                }
            } else if let Err(e) = remove(&unit.path) {
                failures.push(format!("{}: {e}", unit.path.display()));
                continue;
            }
            removed += 1;
            freed += unit.bytes;
        }
    }

    let verb = if args.dry_run {
        "Would remove"
    } else {
        "Removed"
    };
    println!(
        "{verb} {removed} of {considered} unit(s), {}, unused for {} day(s), from {}.",
        gib(freed),
        args.days,
        target.display()
    );
    if failures.is_empty() {
        Ok(())
    } else {
        for failure in &failures {
            eprintln!("could not remove {failure}");
        }
        anyhow::bail!("{} unit(s) could not be removed", failures.len())
    }
}

/// `CARGO_TARGET_DIR` when set, the active worktree's `target/` otherwise.
fn target_dir() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR").map_or_else(
        || {
            crate::workspace::workspace_root()
                .unwrap_or_else(|_| PathBuf::from("."))
                .join("target")
        },
        PathBuf::from,
    )
}

/// Cargo's lock files in `profile`, held, or `None` when a build holds one.
fn lock_profile(profile: &Path) -> Option<Vec<File>> {
    let mut held = Vec::new();
    for name in [".cargo-lock", ".cargo-build-lock"] {
        let Ok(file) = File::options()
            .read(true)
            .write(true)
            .open(profile.join(name))
        else {
            continue;
        };
        if file.try_lock().is_err() {
            return None;
        }
        held.push(file);
    }
    Some(held)
}

/// Remove a unit's fingerprint before its outputs, so a removal cut short
/// leaves a unit Cargo rebuilds, not a fingerprint naming outputs that are
/// gone.
fn remove(unit: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(unit.join("fingerprint")) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    std::fs::remove_dir_all(unit)
}

/// Every unit last used before `cutoff`, except the newest of each group,
/// which the next build of that kind of unit would reuse.
fn stale(units: &[Unit], cutoff: SystemTime) -> Vec<&Unit> {
    let mut newest: BTreeMap<&str, SystemTime> = BTreeMap::new();
    for unit in units {
        if let Some(group) = &unit.group {
            let latest = newest.entry(group).or_insert(unit.last_used);
            *latest = (*latest).max(unit.last_used);
        }
    }
    units
        .iter()
        .filter(|u| u.last_used < cutoff)
        .filter(|u| {
            u.group
                .as_deref()
                .is_none_or(|group| newest.get(group) != Some(&u.last_used))
        })
        .collect()
}

/// Every build variant and incremental cache in one profile directory.
fn units(profile: &Path) -> Vec<Unit> {
    let mut units = Vec::new();
    for krate in subdirectories(&profile.join("build")) {
        for variant in subdirectories(&krate) {
            let fingerprint = variant.join("fingerprint");
            let last_used = newest(&fingerprint, |m| m.accessed())
                .or_else(|| newest(&variant, |m| m.modified()))
                .unwrap_or(SystemTime::UNIX_EPOCH);
            let group = format!("{}/{}", krate.display(), kind(&variant));
            units.push(Unit {
                bytes: size(&variant),
                path: variant,
                group: Some(group),
                last_used,
            });
        }
    }
    for cache in subdirectories(&profile.join("incremental")) {
        let last_used = newest(&cache, |m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        units.push(Unit {
            bytes: size(&cache),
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

#[cfg(test)]
mod tests {
    use std::fs::FileTimes;

    use super::*;

    /// A scratch directory removed when the test ends.
    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("vlie-sweep-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn days_ago(n: u64) -> SystemTime {
        SystemTime::now() - Duration::from_secs(n * 24 * 60 * 60)
    }

    /// A variant `hash` of `krate` in `profile` whose fingerprint `kind` was
    /// last read at `accessed`, with an output named `output`.
    fn variant(
        profile: &Path,
        krate: &str,
        hash: &str,
        kind: &str,
        output: &str,
        accessed: SystemTime,
    ) -> PathBuf {
        let dir = profile.join("build").join(krate).join(hash);
        std::fs::create_dir_all(dir.join("fingerprint")).unwrap();
        std::fs::create_dir_all(dir.join("out")).unwrap();
        std::fs::write(dir.join("out").join(output), [0u8; 64]).unwrap();
        let file = dir.join("fingerprint").join(kind);
        std::fs::write(&file, "hash").unwrap();
        File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_times(FileTimes::new().set_accessed(accessed))
            .unwrap();
        dir
    }

    fn swept(units: &[Unit], cutoff: SystemTime) -> Vec<&Path> {
        stale(units, cutoff)
            .iter()
            .map(|u| u.path.as_path())
            .collect()
    }

    /// A variant whose fingerprint was read recently counts as used, and one
    /// read long ago as stale, whatever their modification times say.
    #[test]
    fn a_variants_last_use_is_its_fingerprints_newest_access() {
        let target = scratch("access");
        let debug = target.0.join("debug");
        let used = variant(&debug, "a", "1", "lib-a", "liba.rlib", SystemTime::now());
        let units = units(&debug);
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].path, used);
        assert!(units[0].last_used > days_ago(1));
        assert!(units[0].bytes >= 64);
    }

    /// Of a crate's old variants of one kind the newest stays, and each kind
    /// keeps its own newest: the library and the test harness both survive.
    #[test]
    fn the_newest_variant_of_each_kind_stays_however_old() {
        let target = scratch("kinds");
        let debug = target.0.join("debug");
        let old_lib = variant(&debug, "syn", "1", "lib-syn", "libsyn.rlib", days_ago(40));
        let new_lib = variant(&debug, "syn", "2", "lib-syn", "libsyn.rlib", days_ago(20));
        let old_test = variant(&debug, "syn", "3", "test-lib-syn", "syn-3", days_ago(40));
        let new_test = variant(&debug, "syn", "4", "test-lib-syn", "syn-4", days_ago(30));
        let check = variant(&debug, "syn", "5", "lib-syn", "libsyn.rmeta", days_ago(40));
        let fresh = variant(
            &debug,
            "quote",
            "6",
            "lib-quote",
            "libquote.rlib",
            SystemTime::now(),
        );
        let units = units(&debug);
        let swept = swept(&units, days_ago(7));
        assert_eq!(swept, [old_lib.as_path(), old_test.as_path()]);
        for kept in [&new_lib, &new_test, &check, &fresh] {
            assert!(
                !swept.contains(&kept.as_path()),
                "{} was swept",
                kept.display()
            );
        }
    }

    /// An incremental cache goes by age alone, since every crate's build
    /// script and integration tests share a cache name.
    #[test]
    fn an_old_incremental_cache_is_swept_by_age() {
        let target = scratch("incremental");
        let debug = target.0.join("debug");
        let cache = debug.join("incremental").join("it-0123");
        std::fs::create_dir_all(cache.join("s-session")).unwrap();
        let units = units(&debug);
        assert_eq!(
            swept(&units, SystemTime::now() + Duration::from_secs(60)),
            [cache.as_path()]
        );
        assert!(swept(&units, days_ago(1)).is_empty());
    }

    /// Removing a unit removes its fingerprint, and a missing fingerprint
    /// doesn't stop the removal.
    #[test]
    fn a_removed_unit_leaves_nothing_behind() {
        let target = scratch("remove");
        let debug = target.0.join("debug");
        let unit = variant(&debug, "a", "1", "lib-a", "liba.rlib", days_ago(40));
        remove(&unit).unwrap();
        assert!(!unit.exists());
        let bare = debug.join("build").join("b").join("2");
        std::fs::create_dir_all(&bare).unwrap();
        remove(&bare).unwrap();
        assert!(!bare.exists());
    }

    /// A profile whose lock a build holds isn't swept.
    #[test]
    fn a_locked_profile_is_skipped() {
        let target = scratch("lock");
        let debug = target.0.join("debug");
        std::fs::create_dir_all(&debug).unwrap();
        let held = File::create(debug.join(".cargo-lock")).unwrap();
        held.lock().unwrap();
        assert!(lock_profile(&debug).is_none());
        held.unlock().unwrap();
        assert!(lock_profile(&debug).is_some());
    }

    /// A target directory with nothing built yet has nothing to sweep.
    #[test]
    fn a_missing_target_directory_has_no_units() {
        let target = scratch("missing");
        assert!(units(&target.0.join("target").join("debug")).is_empty());
        assert!(subdirectories(&target.0.join("target")).is_empty());
    }
}
