// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs::{File, FileTimes};

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use vlie_xtask_core::sweep::{BuildUnit, SweepArgs, stale, sweep, units};

fn scratch(_name: &str) -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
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

fn swept(units: &[BuildUnit], cutoff: SystemTime) -> Vec<&Path> {
    stale(units, cutoff).iter().map(|u| u.path()).collect()
}

/// A variant whose fingerprint was read recently counts as used, and one
/// read long ago as stale, whatever their modification times say.
#[test]
fn a_variants_last_use_is_its_fingerprints_newest_access() {
    let target = scratch("access");
    let debug = target.path().join("debug");
    let used = variant(&debug, "a", "1", "lib-a", "liba.rlib", SystemTime::now());
    let units = units(&debug);
    assert_eq!(units.len(), 1);
    assert_eq!(units[0].path(), used);
    assert!(units[0].last_used() > days_ago(1));
    assert!(units[0].size() >= 64);
}

/// Of a crate's old variants of one kind the newest stays, and each kind
/// keeps its own newest: the library and the test harness both survive.
#[test]
fn the_newest_variant_of_each_kind_stays_however_old() {
    let target = scratch("kinds");
    let debug = target.path().join("debug");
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
    let debug = target.path().join("debug");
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
    let debug = target.path().join("debug");
    let unit = variant(&debug, "a", "1", "lib-a", "liba.rlib", days_ago(40));
    units(&debug)
        .into_iter()
        .find(|candidate| candidate.path() == unit)
        .unwrap()
        .remove()
        .unwrap();
    assert!(!unit.exists());
    let bare = debug.join("build").join("b").join("2");
    std::fs::create_dir_all(&bare).unwrap();
    units(&debug)
        .into_iter()
        .find(|candidate| candidate.path() == bare)
        .unwrap()
        .remove()
        .unwrap();
    assert!(!bare.exists());
}

/// Two old variants of one kind, of which a sweep removes the first.
fn two_old_variants(profile: &Path) -> [PathBuf; 2] {
    [("1", 40), ("2", 20)]
        .map(|(hash, age)| variant(profile, "a", hash, "lib-a", "liba.rlib", days_ago(age)))
}

/// A build in progress reads the variants a sweep would remove.
#[test]
fn only_a_profile_without_a_running_build_is_swept() {
    let target = scratch("lock");
    let debug = target.path().join("debug");
    let [old, new] = two_old_variants(&debug);
    let lock = File::create(debug.join(".cargo-lock")).unwrap();
    lock.lock().unwrap();
    let args = SweepArgs::default_auto();
    sweep(target.path(), &args).unwrap();
    assert!(old.exists());
    lock.unlock().unwrap();
    sweep(target.path(), &args).unwrap();
    assert!(!old.exists());
    assert!(new.exists());
}

/// `CARGO_TARGET_DIR` can name any directory, and a project in it can have
/// a `build/` of its own. Cargo leaves its lock in each profile.
#[test]
fn a_directory_cargo_never_built_in_is_left_alone() {
    let target = scratch("foreign");
    let foreign = two_old_variants(&target.path().join("project"));
    sweep(target.path(), &SweepArgs::default_auto()).unwrap();
    for kept in foreign {
        assert!(kept.exists(), "{} was removed", kept.display());
    }
}

/// A target directory with nothing built yet has nothing to sweep.
#[test]
fn a_missing_target_directory_has_no_units() {
    let target = scratch("missing");
    assert!(units(&target.path().join("target").join("debug")).is_empty());
    sweep(&target.path().join("target"), &SweepArgs::default_auto()).unwrap();
    assert!(!target.path().join("target").exists());
}
