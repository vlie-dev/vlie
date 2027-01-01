// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs::File;
use std::path::Path;
use vlie_xtask_core::workspace::{find_workspace_root, lock_profile};

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn finds_nearest_workspace_manifest_upward() {
    let base = tempfile::tempdir().unwrap();
    let nested = base.path().join("crates/sub/src");
    std::fs::create_dir_all(&nested).unwrap();
    write(
        &base.path().join("Cargo.toml"),
        "[workspace]\nmembers = []\n",
    );
    write(
        &base.path().join("crates/sub/Cargo.toml"),
        "[package]\nname = \"sub\"\n",
    );

    assert_eq!(find_workspace_root(&nested).as_deref(), Some(base.path()));
}

/// `fuzz/` and `editors/zed/` declare a workspace of their own.
#[test]
fn a_nested_workspace_of_the_checkout_is_not_its_root() {
    let checkout = tempfile::tempdir().unwrap();
    for manifest in ["Cargo.toml", "fuzz/Cargo.toml"] {
        write(&checkout.path().join(manifest), "[workspace]\n");
    }
    write(
        &checkout.path().join("crates/tools/vlie-xtask/Cargo.toml"),
        "[package]\n",
    );
    let fuzz = checkout.path().join("fuzz");
    assert_eq!(find_workspace_root(&fuzz).as_deref(), Some(checkout.path()));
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
