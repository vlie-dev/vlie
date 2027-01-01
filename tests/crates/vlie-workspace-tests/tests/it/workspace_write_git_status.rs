// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use vlie_core::join_path;
use vlie_workspace_writes::write::git::{normalize_for_dirty_check, parse_porcelain_z};

#[test]
fn parses_porcelain_z_modified_untracked_and_renamed() {
    let top = Path::new("/repo");
    let raw = b" M src/A.java\0?? src/New.kt\0R  src/NewName.java\0src/OldName.java\0";
    let dirty = parse_porcelain_z(top, raw);
    assert!(dirty.contains(&join_path(top, Path::new("src/A.java"))));
    assert!(dirty.contains(&join_path(top, Path::new("src/New.kt"))));
    assert!(dirty.contains(&join_path(top, Path::new("src/NewName.java"))));
    assert!(dirty.contains(&join_path(top, Path::new("src/OldName.java"))));
    assert_eq!(dirty.len(), 4);
}

#[cfg(unix)]
#[test]
fn normalize_for_dirty_check_resolves_deleted_nested_dirs_through_symlink() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();

    let expected = real
        .canonicalize()
        .unwrap()
        .join("src")
        .join("deleted_pkg")
        .join("Foo.java");
    let actual = normalize_for_dirty_check(&link.join("src/deleted_pkg/Foo.java"));
    assert_eq!(actual, expected);
}
