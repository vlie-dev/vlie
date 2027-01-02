// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::path::Path;

use vlie_test_mocks::xtask_effects::{FileOperation, MemoryFileSystem};
use vlie_test_mocks::xtask_locks::ScriptedLocks;
use vlie_xtask_core::filesystem::{ReadFileSystem, effects::FileSystem};
use vlie_xtask_core::locks::{LockAccess, LockMode, LockState};
use vlie_xtask_core::worktree::{SeedOptions, SeedPlan, select_donor};

fn fixture() -> MemoryFileSystem {
    let mut files = MemoryFileSystem::default();
    files.put_file("donor/target/debug/built", "donor");
    files.put_file("dest/target/debug/built", "dest");
    files.put_file("dest/target/.seed/profile/built", "donor");
    files
}

fn options(force: bool) -> SeedOptions {
    SeedOptions {
        profile: "debug".to_owned(),
        force,
        wait: false,
    }
}

fn plan(files: &MemoryFileSystem, args: &SeedOptions) -> anyhow::Result<SeedPlan> {
    SeedPlan::resolve(files, Path::new("donor"), Path::new("dest"), args)
}

const STAGED: &str = "dest/target/.seed/profile";
const BACKUP: &str = "dest/target/.seed/previous";
const BUILT: &str = "dest/target/debug/built";

#[test]
fn an_existing_build_is_replaced_only_by_force() {
    let mut files = fixture();
    assert!(plan(&files, &options(false)).is_err());
    assert_eq!(files.read_text(Path::new(BUILT)).unwrap(), "dest");
    let plan = plan(&files, &options(true)).unwrap();
    plan.install(&mut files, Path::new(STAGED), Path::new(BACKUP))
        .unwrap();
    assert_eq!(files.read_text(Path::new(BUILT)).unwrap(), "donor");
    assert_eq!(
        files
            .read_text(Path::new("donor/target/debug/built"))
            .unwrap(),
        "donor"
    );
    assert_eq!(
        files.read_text(&Path::new(BACKUP).join("built")).unwrap(),
        "dest"
    );
}

#[test]
fn profile_replacement_keeps_both_lock_entries_and_removes_stale_outputs() {
    let mut files = fixture();
    for lock in [".cargo-lock", ".cargo-build-lock"] {
        files.put_file(Path::new(STAGED).join(lock), "donor lock");
        files.put_file(
            Path::new("dest/target/debug").join(lock),
            "destination lock",
        );
        files.set_failure(
            FileOperation::Rename,
            Path::new(BACKUP).join(lock),
            io::ErrorKind::PermissionDenied,
        );
        files.set_failure(
            FileOperation::Rename,
            Path::new("dest/target/debug").join(lock),
            io::ErrorKind::PermissionDenied,
        );
    }
    files.put_file("dest/target/debug/stale", "old output");
    let plan = plan(&files, &options(true)).unwrap();
    plan.install(&mut files, Path::new(STAGED), Path::new(BACKUP))
        .unwrap();
    for lock in [".cargo-lock", ".cargo-build-lock"] {
        assert_eq!(
            files
                .read_text(&Path::new("dest/target/debug").join(lock))
                .unwrap(),
            "destination lock"
        );
        assert_eq!(
            files.read_text(&Path::new(STAGED).join(lock)).unwrap(),
            "donor lock"
        );
    }
    assert!(
        files
            .entry_kind(Path::new("dest/target/debug/stale"))
            .is_err()
    );
    assert_eq!(
        files.read_text(&Path::new(BACKUP).join("stale")).unwrap(),
        "old output"
    );
}
#[test]
fn a_profile_outside_target_is_refused() {
    let mut files = fixture();
    files.put_file("dest/sources/lib.rs", "dest");
    for invalid in ["", ".", "..", "../sources", "debug/../../sources", "/dest"] {
        let mut args = options(true);
        args.profile = invalid.to_owned();
        assert!(plan(&files, &args).is_err(), "{invalid}");
        assert_eq!(
            files.read_text(Path::new("dest/sources/lib.rs")).unwrap(),
            "dest"
        );
        assert_eq!(files.read_text(Path::new(BUILT)).unwrap(), "dest");
    }
}

#[test]
fn a_target_shared_with_the_donor_is_kept() {
    let mut files = fixture();
    files.remove_tree(Path::new("dest/target")).unwrap();
    files.put_symlink("dest/target", "../donor/target");
    let error = plan(&files, &options(true)).err().unwrap().to_string();
    assert!(error.contains("itself"));
    assert_eq!(
        files
            .read_text(Path::new("donor/target/debug/built"))
            .unwrap(),
        "donor"
    );
}

#[test]
fn missing_and_non_directory_profiles_are_refused() {
    let mut files = MemoryFileSystem::default();
    assert!(plan(&files, &options(true)).is_err());
    files.put_file("donor/target/debug", "file");
    assert!(
        plan(&files, &options(true))
            .err()
            .unwrap()
            .to_string()
            .contains("not a directory")
    );
    files.remove_file(Path::new("donor/target/debug")).unwrap();
    files.put_directory("donor/target/debug");
    files.put_file("dest/target/debug", "file");
    assert!(
        plan(&files, &options(true))
            .err()
            .unwrap()
            .to_string()
            .contains("not a build directory")
    );
    files.remove_file(Path::new("dest/target/debug")).unwrap();
    files.put_symlink("dest/target/debug", "missing");
    assert!(plan(&files, &options(false)).is_err());
}

#[test]
fn a_new_profile_is_installed_without_a_backup_and_detects_a_racing_destination() {
    let mut files = fixture();
    files.remove_tree(Path::new("dest/target/debug")).unwrap();
    let plan = plan(&files, &options(false)).unwrap();
    files.put_file(BUILT, "racing build");
    assert!(
        plan.install(&mut files, Path::new(STAGED), Path::new(BACKUP))
            .is_err()
    );
    assert_eq!(files.read_text(Path::new(BUILT)).unwrap(), "racing build");
    files.remove_tree(Path::new("dest/target/debug")).unwrap();
    plan.install(&mut files, Path::new(STAGED), Path::new(BACKUP))
        .unwrap();
    assert_eq!(files.read_text(Path::new(BUILT)).unwrap(), "donor");
    assert!(files.entry_kind(Path::new(BACKUP)).is_err());
}

#[test]
fn a_failed_installation_restores_the_original_profile_or_keeps_its_backup() {
    let mut files = fixture();
    let plan = plan(&files, &options(true)).unwrap();
    assert!(
        plan.install(&mut files, Path::new("absent"), Path::new(BACKUP))
            .is_err()
    );
    assert_eq!(files.read_text(Path::new(BUILT)).unwrap(), "dest");
    assert!(files.entry_kind(Path::new(BACKUP)).is_err());
    files.fail_once(
        FileOperation::Rename,
        BUILT,
        io::ErrorKind::PermissionDenied,
    );
    assert!(
        plan.install(&mut files, Path::new(STAGED), Path::new(BACKUP))
            .is_err()
    );
    assert_eq!(files.read_text(Path::new(BUILT)).unwrap(), "dest");
    assert!(files.entry_kind(Path::new(BACKUP)).is_err());
    files.set_failure(
        FileOperation::Rename,
        BUILT,
        io::ErrorKind::PermissionDenied,
    );
    let error = plan
        .install(&mut files, Path::new(STAGED), Path::new(BACKUP))
        .unwrap_err();
    assert!(error.to_string().contains("restoring the previous profile"));
    assert_eq!(
        files.read_text(&Path::new(BACKUP).join("built")).unwrap(),
        "dest"
    );
}

#[test]
fn a_failed_later_transfer_rolls_back_already_installed_outputs() {
    let mut files = fixture();
    files.put_file("dest/target/debug/old-only", "old");
    files.put_file(Path::new(STAGED).join("z-last"), "late");
    files.fail_once(
        FileOperation::Rename,
        "dest/target/debug/z-last",
        io::ErrorKind::PermissionDenied,
    );
    let plan = plan(&files, &options(true)).unwrap();
    assert!(
        plan.install(&mut files, Path::new(STAGED), Path::new(BACKUP))
            .is_err()
    );
    assert_eq!(files.read_text(Path::new(BUILT)).unwrap(), "dest");
    assert_eq!(
        files
            .read_text(Path::new("dest/target/debug/old-only"))
            .unwrap(),
        "old"
    );
    assert_eq!(
        files.read_text(&Path::new(STAGED).join("built")).unwrap(),
        "donor"
    );
    assert!(files.entry_kind(Path::new(BACKUP)).is_err());
}

#[test]
fn seed_refuses_a_linked_destination_or_staging_within_the_donor() {
    let mut files = fixture();
    files.put_directory("outside");
    files.remove_tree(Path::new("dest/target/debug")).unwrap();
    files.put_symlink("dest/target/debug", "../../outside");
    assert!(
        plan(&files, &options(true))
            .err()
            .unwrap()
            .to_string()
            .contains("real build directory")
    );
    files.remove_tree(Path::new("dest/target")).unwrap();
    files.put_symlink("dest/target", "../donor/target/debug");
    assert!(
        plan(&files, &options(true))
            .err()
            .unwrap()
            .to_string()
            .contains("staging directory")
    );
}
#[test]
fn opposite_seed_plans_lock_canonical_profiles_in_one_order() {
    let files = fixture();
    let forward = plan(&files, &options(true)).unwrap();
    let reverse = SeedPlan::resolve(
        &files,
        Path::new("dest"),
        Path::new("donor"),
        &options(true),
    )
    .unwrap();
    for plan in [forward, reverse] {
        let locks = ScriptedLocks::new([
            Ok(LockState::Held(1)),
            Ok(LockState::Held(2)),
            Ok(LockState::Held(3)),
            Ok(LockState::Held(4)),
        ]);
        let guards = plan.hold_locks(&locks, true).unwrap();
        let calls = locks.requests();
        assert_eq!(calls[0].path, Path::new("dest/target/debug/.cargo-lock"));
        assert_eq!(calls[2].path, Path::new("donor/target/debug/.cargo-lock"));
        assert!(
            calls
                .iter()
                .all(|call| call.mode == LockMode::Wait && call.access == LockAccess::Create)
        );
        assert_eq!(guards.len(), 4);
    }
}

#[test]
fn a_busy_donor_releases_acquired_destination_locks() {
    let files = fixture();
    let plan = plan(&files, &options(true)).unwrap();
    let locks = ScriptedLocks::new([
        Ok(LockState::Held(1)),
        Ok(LockState::Held(2)),
        Ok(LockState::Busy),
    ]);
    assert!(plan.hold_locks(&locks, false).is_err());
    assert_eq!(&*locks.released(), [1, 2]);
}

#[test]
fn donor_discovery_skips_the_current_alias_and_unbuilt_siblings() {
    let mut files = fixture();
    files.put_symlink("same", "dest");
    files.put_directory("unbuilt");
    assert_eq!(
        select_donor(
            &files,
            Path::new("dest"),
            "debug",
            ["same".into(), "unbuilt".into(), "donor".into()]
        )
        .unwrap(),
        Path::new("donor")
    );
    assert!(
        select_donor(
            &files,
            Path::new("dest"),
            "debug",
            ["same".into(), "unbuilt".into()]
        )
        .is_err()
    );
}
