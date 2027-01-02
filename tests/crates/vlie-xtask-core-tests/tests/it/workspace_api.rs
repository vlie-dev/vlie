// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs::File;
use std::path::Path;
use vlie_test_mocks::xtask_files::MemoryFiles;
use vlie_xtask_core::workspace::{find_workspace_in, lock_profile};

#[test]
fn finds_nearest_workspace_manifest_upward() {
    let mut files = MemoryFiles::default();
    files.insert("repo/Cargo.toml".into(), "[workspace]\nmembers = []\n");
    files.insert(
        "repo/crates/sub/Cargo.toml".into(),
        "[package]\nname = \"sub\"\n",
    );

    assert_eq!(
        find_workspace_in(&files, Path::new("repo/crates/sub/src")),
        Some("repo".into())
    );
}

/// `fuzz/` and `editors/zed/` declare a workspace of their own.
#[test]
fn a_nested_workspace_of_the_checkout_is_not_its_root() {
    let mut files = MemoryFiles::default();
    for manifest in ["repo/Cargo.toml", "repo/fuzz/Cargo.toml"] {
        files.insert(manifest.into(), "[workspace]\n");
    }
    files.insert(
        "repo/crates/tools/vlie-xtask/Cargo.toml".into(),
        "[package]\n",
    );
    assert_eq!(
        find_workspace_in(&files, Path::new("repo/fuzz")),
        Some("repo".into())
    );
}

#[test]
fn a_profile_a_build_holds_is_not_locked() {
    let profile = tempfile::tempdir().unwrap();
    let held = File::create(profile.path().join(".cargo-lock")).unwrap();
    held.lock().unwrap();
    assert!(lock_profile(profile.path(), false).unwrap().is_none());
    held.unlock().unwrap();
    let locks = lock_profile(profile.path(), false).unwrap();
    assert_eq!(locks.map(|locks| locks.len()), Some(1));
}
