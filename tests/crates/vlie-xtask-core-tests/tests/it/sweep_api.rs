// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use clap::Parser;
use vlie_test_mocks::xtask_effects::{FileOperation, MemoryFileSystem};
use vlie_test_mocks::xtask_locks::ScriptedLocks;
use vlie_xtask_core::filesystem::ReadFileSystem;
use vlie_xtask_core::locks::LockState;
use vlie_xtask_core::sweep::{BuildUnit, SweepArgs, stale, sweep_with, units};

const DAY: u64 = 86_400;

fn now() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(100 * DAY)
}
fn days_ago(n: u64) -> SystemTime {
    now() - Duration::from_secs(n * DAY)
}

fn variant(
    files: &mut MemoryFileSystem,
    profile: &Path,
    krate: &str,
    hash: &str,
    kind: &str,
    output: &str,
    accessed: SystemTime,
) -> PathBuf {
    let dir = profile.join("build").join(krate).join(hash);
    files.put_file(dir.join("out").join(output), [0u8; 64]);
    let fingerprint = dir.join("fingerprint").join(kind);
    files.put_file(&fingerprint, "hash");
    files.set_accessed(&fingerprint, accessed).unwrap();
    dir
}

fn swept(units: &[BuildUnit], cutoff: SystemTime) -> Vec<&Path> {
    stale(units, cutoff)
        .iter()
        .map(|unit| unit.path())
        .collect()
}

#[test]
fn a_variants_last_use_is_its_fingerprints_newest_access() {
    let mut files = MemoryFileSystem::default();
    let debug = Path::new("target/debug");
    let used = variant(
        &mut files,
        debug,
        "a",
        "1",
        "lib-a",
        "liba.rlib",
        days_ago(3),
    );
    let newer = used.join("fingerprint/lib-a.json");
    files.put_file(&newer, "{}");
    files.set_accessed(&newer, now()).unwrap();
    files.set_modified(&newer, days_ago(50)).unwrap();
    let units = units(&files, debug);
    assert_eq!(units.len(), 1);
    assert_eq!(units[0].path(), used);
    assert_eq!(units[0].last_used(), now());
    assert_eq!(units[0].size(&files), 70);
}

#[test]
fn the_newest_variant_of_each_kind_stays_however_old() {
    let mut files = MemoryFileSystem::default();
    let debug = Path::new("target/debug");
    let old_lib = variant(
        &mut files,
        debug,
        "syn",
        "1",
        "lib-syn",
        "libsyn.rlib",
        days_ago(40),
    );
    let new_lib = variant(
        &mut files,
        debug,
        "syn",
        "2",
        "lib-syn",
        "libsyn.rlib",
        days_ago(20),
    );
    let old_test = variant(
        &mut files,
        debug,
        "syn",
        "3",
        "test-lib-syn",
        "syn-3",
        days_ago(40),
    );
    let new_test = variant(
        &mut files,
        debug,
        "syn",
        "4",
        "test-lib-syn",
        "syn-4",
        days_ago(30),
    );
    let check = variant(
        &mut files,
        debug,
        "syn",
        "5",
        "lib-syn",
        "libsyn.rmeta",
        days_ago(40),
    );
    let fresh = variant(
        &mut files,
        debug,
        "quote",
        "6",
        "lib-quote",
        "libquote.rlib",
        now(),
    );
    let units = units(&files, debug);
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

#[test]
fn an_old_incremental_cache_is_swept_by_age() {
    let mut files = MemoryFileSystem::default();
    let debug = Path::new("target/debug");
    let cache = debug.join("incremental/it-0123");
    let session = cache.join("s-session");
    files.put_directory(&session);
    files.set_modified(&session, now()).unwrap();
    let units = units(&files, debug);
    assert_eq!(
        swept(&units, now() + Duration::from_secs(60)),
        [cache.as_path()]
    );
    assert!(swept(&units, days_ago(1)).is_empty());
}

#[test]
fn a_removed_unit_leaves_nothing_behind() {
    let mut files = MemoryFileSystem::default();
    let debug = Path::new("target/debug");
    let unit = variant(
        &mut files,
        debug,
        "a",
        "1",
        "lib-a",
        "liba.rlib",
        days_ago(40),
    );
    let bare = debug.join("build/b/2");
    files.put_directory(&bare);
    for unit in units(&files, debug) {
        unit.remove(&mut files).unwrap();
    }
    assert!(!files.is_dir(&unit));
    assert!(!files.is_dir(&bare));
}

fn two_old_variants(files: &mut MemoryFileSystem, profile: &Path) -> [PathBuf; 2] {
    [("1", 40), ("2", 20)].map(|(hash, age)| {
        variant(
            files,
            profile,
            "a",
            hash,
            "lib-a",
            "liba.rlib",
            days_ago(age),
        )
    })
}

#[test]
fn a_directory_cargo_never_built_in_is_left_alone() {
    let mut files = MemoryFileSystem::default();
    let foreign = two_old_variants(&mut files, Path::new("target/project"));
    let locks = ScriptedLocks::new([Ok(LockState::Missing), Ok(LockState::Missing)]);
    let report = sweep_with(
        &mut files,
        &locks,
        Path::new("target"),
        &SweepArgs::default_auto(),
        now(),
    )
    .unwrap();
    assert_eq!(report.considered, 0);
    for kept in foreign {
        assert!(files.is_dir(&kept));
    }
}

#[test]
fn a_missing_target_directory_has_no_units() {
    let mut files = MemoryFileSystem::default();
    assert!(units(&files, Path::new("target/debug")).is_empty());
    let locks = ScriptedLocks::new([]);
    let report = sweep_with(
        &mut files,
        &locks,
        Path::new("target"),
        &SweepArgs::default_auto(),
        now(),
    )
    .unwrap();
    assert_eq!(report.considered, 0);
    assert!(locks.requests().is_empty());
    assert!(!files.is_dir(Path::new("target")));
}

#[test]
fn a_sweep_dry_run_counts_only_eligible_units_and_preserves_every_entry() {
    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        options: SweepArgs,
    }
    let args = Cli::try_parse_from(["test", "--dry-run", "--days", "1"])
        .unwrap()
        .options;
    let mut files = MemoryFileSystem::default();
    let [old, new] = two_old_variants(&mut files, Path::new("target/debug"));
    let busy = two_old_variants(&mut files, Path::new("target/release"));
    let locks = ScriptedLocks::new([
        Ok(LockState::Held(1)),
        Ok(LockState::Missing),
        Ok(LockState::Busy),
    ]);
    let report = sweep_with(&mut files, &locks, Path::new("target"), &args, now()).unwrap();
    assert_eq!(report.considered, 2);
    assert_eq!(report.removed, [(old.clone(), 68)]);
    assert_eq!(report.freed, 68);
    assert_eq!(report.busy_profiles, [PathBuf::from("target/release")]);
    for path in [old, new, busy[0].clone(), busy[1].clone()] {
        assert!(files.is_dir(&path));
    }
    assert_eq!(&*locks.released(), [1]);
}

#[test]
fn failure_removing_a_fingerprint_keeps_the_outputs_and_other_units_are_swept() {
    let mut files = MemoryFileSystem::default();
    let [old, new] = two_old_variants(&mut files, Path::new("target/debug"));
    let incremental = Path::new("target/debug/incremental/cache/session");
    files.put_directory(incremental);
    files.set_modified(incremental, days_ago(30)).unwrap();
    files.set_failure(
        FileOperation::Remove,
        old.join("fingerprint"),
        io::ErrorKind::PermissionDenied,
    );
    let locks = ScriptedLocks::new([Ok(LockState::Held(1)), Ok(LockState::Missing)]);
    let report = sweep_with(
        &mut files,
        &locks,
        Path::new("target"),
        &SweepArgs::default_auto(),
        now(),
    )
    .unwrap();
    assert_eq!(report.considered, 3);
    assert_eq!(report.failures.len(), 1);
    assert!(files.is_dir(&old.join("out")));
    assert!(files.is_dir(&new));
    assert!(!files.is_dir(incremental));
    assert_eq!(report.removed[0].0, incremental.parent().unwrap());
}

#[test]
fn sweep_keeps_units_whose_age_or_kind_cannot_be_read() {
    let mut files = MemoryFileSystem::default();
    let profile = Path::new("target/debug");
    let [old, new] = two_old_variants(&mut files, profile);
    files.set_failure(
        FileOperation::Metadata,
        old.join("fingerprint/lib-a"),
        io::ErrorKind::PermissionDenied,
    );
    let unknown = variant(
        &mut files,
        profile,
        "a",
        "3",
        "lib-a",
        "liba.rlib",
        days_ago(40),
    );
    files.set_failure(
        FileOperation::Children,
        unknown.join("out"),
        io::ErrorKind::PermissionDenied,
    );
    let cache = profile.join("incremental/cache");
    files.put_directory(cache.join("session"));
    files.set_failure(
        FileOperation::Metadata,
        cache.join("session"),
        io::ErrorKind::PermissionDenied,
    );
    let locks = ScriptedLocks::new([Ok(LockState::Held(1)), Ok(LockState::Missing)]);
    let report = sweep_with(
        &mut files,
        &locks,
        Path::new("target"),
        &SweepArgs::default_auto(),
        now(),
    )
    .unwrap();
    assert!(report.removed.is_empty());
    for path in [old, new, unknown, cache] {
        assert!(files.is_dir(&path));
    }
}

#[test]
fn sweep_never_traverses_linked_build_or_incremental_roots() {
    let mut files = MemoryFileSystem::default();
    let external = two_old_variants(&mut files, Path::new("outside"));
    files.put_directory("outside/incremental/cache/session");
    files.put_symlink("target/debug/build", "../../outside/build");
    files.put_symlink("target/debug/incremental", "../../outside/incremental");
    let locks = ScriptedLocks::new([Ok(LockState::Held(1)), Ok(LockState::Missing)]);
    let report = sweep_with(
        &mut files,
        &locks,
        Path::new("target"),
        &SweepArgs::default_auto(),
        now(),
    )
    .unwrap();
    assert_eq!(report.considered, 0);
    assert!(external.iter().all(|variant| files.is_dir(variant)));
    assert!(files.is_dir(Path::new("outside/incremental/cache/session")));
}

#[test]
fn sweep_accepts_an_explicitly_selected_target_alias() {
    let mut files = MemoryFileSystem::default();
    let [old, new] = two_old_variants(&mut files, Path::new("outside/debug"));
    files.put_symlink("target", "outside");
    let locks = ScriptedLocks::new([Ok(LockState::Held(1)), Ok(LockState::Missing)]);
    let report = sweep_with(
        &mut files,
        &locks,
        Path::new("target"),
        &SweepArgs::default_auto(),
        now(),
    )
    .unwrap();
    assert_eq!(report.removed.len(), 1);
    assert!(!files.is_dir(&old));
    assert!(files.is_dir(&new));
}

/// The platform adapter must hold a real Cargo lock during deletion.
#[test]
fn only_a_profile_without_a_running_build_is_swept() {
    use std::fs::{File, FileTimes};
    use vlie_xtask_core::sweep::sweep;
    let target = tempfile::tempdir().unwrap();
    let debug = target.path().join("debug");
    let [old, new] = [("1", 40), ("2", 20)].map(|(hash, age)| {
        let dir = debug.join("build/a").join(hash);
        std::fs::create_dir_all(dir.join("fingerprint")).unwrap();
        std::fs::create_dir_all(dir.join("out")).unwrap();
        std::fs::write(dir.join("out/liba.rlib"), [0u8; 64]).unwrap();
        let file = dir.join("fingerprint/lib-a");
        std::fs::write(&file, "hash").unwrap();
        File::options()
            .write(true)
            .open(file)
            .unwrap()
            .set_times(
                FileTimes::new().set_accessed(SystemTime::now() - Duration::from_secs(age * DAY)),
            )
            .unwrap();
        dir
    });
    let lock = File::create(debug.join(".cargo-lock")).unwrap();
    lock.lock().unwrap();
    sweep(target.path(), &SweepArgs::default_auto()).unwrap();
    assert!(old.exists());
    lock.unlock().unwrap();
    sweep(target.path(), &SweepArgs::default_auto()).unwrap();
    assert!(!old.exists());
    assert!(new.exists());
}
