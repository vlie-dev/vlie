// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#![cfg(unix)]

use tempfile::TempDir;
use vlie_vfs::Vfs;

#[cfg(unix)]
#[test]
fn canonical_path_resolves_symlink_ancestor_across_nonexistent_parent_traversal() {
    let tmp = TempDir::new().unwrap();
    let real = tmp.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let canonical_real = real.canonicalize().unwrap();
    let link = tmp.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();

    // Nonexistent intermediate directory followed by `..` must still
    // resolve the symlinked ancestor and collapse the traversal.
    let missing = link.join("nosub").join("..").join("A.java");
    assert_eq!(Vfs::canonical_path(&missing), canonical_real.join("A.java"));

    let dot_and_parent = link.join("nosub").join(".").join("..").join("A.java");
    assert_eq!(
        Vfs::canonical_path(&dot_and_parent),
        canonical_real.join("A.java")
    );

    // When the target file exists, it still canonicalizes to the same path.
    std::fs::write(real.join("A.java"), "class A {}").unwrap();
    assert_eq!(Vfs::canonical_path(&missing), canonical_real.join("A.java"));

    // Existing symlinked subtrees still follow POSIX `..` semantics before
    // lexical normalization kicks in.
    let other = tmp.path().join("other");
    let deep = other.join("deep");
    std::fs::create_dir_all(&deep).unwrap();
    let sub_link = real.join("sub_link");
    std::os::unix::fs::symlink(&deep, &sub_link).unwrap();
    let via_real_sub = link.join("sub_link").join("..").join("Missing.java");
    assert_eq!(
        Vfs::canonical_path(&via_real_sub),
        other.canonicalize().unwrap().join("Missing.java")
    );
}
