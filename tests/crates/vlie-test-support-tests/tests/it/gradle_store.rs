// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API unit tests for `seed_gradle_user_home` and
//! `seed_gradle_user_home_from` (`lib.rs`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use vlie_test_support::{seed_gradle_user_home, seed_gradle_user_home_from};

const STORE_VAR: &str = "VLIE_TEST_GRADLE_STORE";
const PROBE_DEST: &str = "VLIE_TEST_GRADLE_SEED_PROBE_DEST";

/// Every entry below `dir`, as a sorted relative path.
fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        for entry in fs::read_dir(&current).expect("a readable directory") {
            let path = entry.expect("a readable entry").path();
            if path.is_dir() {
                stack.push(path.clone());
            }
            found.push(path.strip_prefix(dir).expect("below").to_path_buf());
        }
    }
    found.sort();
    found
}

#[test]
fn seeding_copies_read_only_store_as_writable_and_preserves_existing_home() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = dir.path().join("store");
    let nested = store.join("caches/9.9.3/groovy-dsl");
    fs::create_dir_all(&nested).expect("store dir");
    let cached = nested.join("compiled.class");
    fs::write(&cached, b"bytecode").expect("store file");

    let mut perms = fs::metadata(&cached).expect("metadata").permissions();
    perms.set_readonly(true);
    fs::set_permissions(&cached, perms).expect("readonly");

    let home_a = dir.path().join("home-a");
    seed_gradle_user_home_from(&store, &home_a).expect("seed home a");
    let copied = home_a.join("caches/9.9.3/groovy-dsl/compiled.class");
    assert_eq!(fs::read(&copied).expect("copied"), b"bytecode");
    assert!(
        !fs::metadata(&copied)
            .expect("copied meta")
            .permissions()
            .readonly(),
        "copied file must be writable in the test home"
    );

    // Mutating the test's own home does not affect the store or another home.
    fs::write(&copied, b"mutated-a").expect("mutate copy");
    assert_eq!(fs::read(&cached).expect("store intact"), b"bytecode");

    // Re-seeding an existing home leaves its state intact.
    seed_gradle_user_home_from(&store, &home_a).expect("second seed is a no-op");
    assert_eq!(fs::read(&copied).expect("kept"), b"mutated-a");

    // A second home seeded from the same store sees the original store bytes.
    let home_b = dir.path().join("home-b");
    seed_gradle_user_home_from(&store, &home_b).expect("seed home b");
    assert_eq!(
        fs::read(home_b.join("caches/9.9.3/groovy-dsl/compiled.class")).expect("home b"),
        b"bytecode"
    );
}

#[test]
fn seeding_empty_store_and_existing_file_dest_behave_consistently() {
    let dir = tempfile::tempdir().expect("tempdir");
    let empty_store = dir.path().join("empty-store");
    fs::create_dir(&empty_store).expect("empty store");
    let dest = dir.path().join("seeded-empty");
    seed_gradle_user_home_from(&empty_store, &dest).expect("seed empty store");
    assert!(dest.is_dir());
    assert!(entries(&dest).is_empty());

    // When `dest` already exists as a file, `seed_gradle_user_home_from` treats it as existing.
    let existing = dir.path().join("existing-marker");
    fs::write(&existing, b"keep").expect("marker");
    seed_gradle_user_home_from(&empty_store, &existing).expect("no-op when dest exists");
    assert_eq!(fs::read(&existing).unwrap(), b"keep");
}

#[test]
fn seeding_from_missing_store_or_root_destination_returns_error_without_stray_dirs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing_store = dir.path().join("no-such-store");
    let dest = dir.path().join("home");
    let err = seed_gradle_user_home_from(&missing_store, &dest).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::NotFound);
    assert!(entries(dir.path()).is_empty());

    // A missing destination ending in `..` has no file name and must be refused.
    let no_name = dir.path().join("missing-parent/..");
    let err = seed_gradle_user_home_from(&missing_store, &no_name)
        .expect_err("destination without a file name must fail");
    assert!(
        err.to_string().contains("names no directory"),
        "unexpected error: {err}"
    );

    // A store path that is a file rather than a directory fails and cleans staging.
    let file_store = dir.path().join("store-file");
    fs::write(&file_store, b"not a dir").expect("store file");
    let before = entries(dir.path());
    assert!(seed_gradle_user_home_from(&file_store, &dest).is_err());
    assert_eq!(entries(dir.path()), before);
}

#[cfg(unix)]
#[test]
fn a_failed_seed_on_a_symlink_leaves_no_home_or_staging_behind() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = dir.path().join("store");
    fs::create_dir_all(store.join("caches")).expect("store dir");
    fs::write(store.join("caches/a.bin"), b"a").expect("store file");
    std::os::unix::fs::symlink("a.bin", store.join("caches/link")).expect("link");
    let before = entries(dir.path());

    let error = seed_gradle_user_home_from(&store, &dir.path().join("home"))
        .expect_err("a link the copy leaves out must not pass as a seeded home")
        .to_string();
    assert!(error.contains("caches/link"), "{error}");
    assert_eq!(entries(dir.path()), before);
}

#[test]
fn concurrent_seeds_of_one_home_each_return_a_complete_home() {
    const FILES: usize = 200;
    let dir = tempfile::tempdir().expect("tempdir");
    let store = dir.path().join("store");
    for file in 0..FILES {
        let parent = store.join(format!("caches/{}", file % 10));
        fs::create_dir_all(&parent).expect("store dir");
        fs::write(parent.join(format!("{file}.bin")), b"cached").expect("store file");
    }
    let expected = entries(&store);
    let home = dir.path().join("homes/home");
    let ended = AtomicBool::new(false);
    std::thread::scope(|threads| {
        for _ in 0..2 {
            threads.spawn(|| {
                let seeded = seed_gradle_user_home_from(&store, &home);
                ended.store(true, Ordering::Release);
                seeded.expect("seeded");
                assert_eq!(entries(&home), expected);
            });
        }
        for _ in 0..4 {
            threads.spawn(|| {
                while !home.exists() && !ended.load(Ordering::Acquire) {
                    std::thread::yield_now();
                }
                seed_gradle_user_home_from(&store, &home).expect("seeded");
                assert_eq!(entries(&home), expected);
            });
        }
    });
    assert_eq!(entries(&dir.path().join("homes")).len(), expected.len() + 1);
}

/// Subprocess probe for `seed_gradle_user_home` so env var mutations never race.
#[test]
fn seed_gradle_user_home_honors_store_env_variable() {
    if let Some(dest) = std::env::var_os(PROBE_DEST) {
        let dest = PathBuf::from(dest);
        match seed_gradle_user_home(&dest) {
            Ok(()) => println!("OK"),
            Err(err) => println!("ERR:{}:{err}", err.kind()),
        }
        return;
    }

    let run = |store: Option<&Path>, dest: &Path| -> String {
        let mut cmd = Command::new(std::env::current_exe().expect("test exe"));
        cmd.args([
            "--exact",
            "gradle_store::seed_gradle_user_home_honors_store_env_variable",
            "--nocapture",
        ])
        .env(PROBE_DEST, dest);
        match store {
            Some(s) => {
                cmd.env(STORE_VAR, s);
            }
            None => {
                cmd.env_remove(STORE_VAR);
            }
        }
        let out = cmd.output().expect("run probe");
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).expect("UTF-8")
    };

    let dir = tempfile::tempdir().expect("tempdir");

    // 1. Unset variable seeds nothing and succeeds.
    let dest_unset = dir.path().join("home-unset");
    let out = run(None, &dest_unset);
    assert!(out.contains("OK"), "{out}");
    assert!(!dest_unset.exists());

    // 2. Missing directory fails with NotFound naming both the variable and path.
    let missing = dir.path().join("missing-store");
    let dest_missing = dir.path().join("home-missing");
    let out = run(Some(&missing), &dest_missing);
    assert!(out.contains("ERR:"), "{out}");
    assert!(out.contains(STORE_VAR), "{out}");
    assert!(out.contains(&missing.display().to_string()), "{out}");
    assert!(!dest_missing.exists());

    // 3. Regular file (not directory) fails similarly.
    let not_a_dir = dir.path().join("file-store");
    fs::write(&not_a_dir, b"x").expect("write");
    let dest_file = dir.path().join("home-file");
    let out = run(Some(&not_a_dir), &dest_file);
    assert!(out.contains("ERR:") && out.contains(STORE_VAR), "{out}");

    // 4. Valid directory seeds `dest` completely.
    let valid_store = dir.path().join("valid-store");
    fs::create_dir_all(valid_store.join("caches")).expect("dir");
    fs::write(valid_store.join("caches/entry.bin"), b"ok").expect("write");
    let dest_valid = dir.path().join("home-valid");
    let out = run(Some(&valid_store), &dest_valid);
    assert!(out.contains("OK"), "{out}");
    assert_eq!(
        fs::read(dest_valid.join("caches/entry.bin")).unwrap(),
        b"ok"
    );
}
