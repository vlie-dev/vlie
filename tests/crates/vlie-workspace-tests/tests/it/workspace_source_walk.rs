// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_vfs::FileLanguage;
use vlie_workspace::bootstrap::walk::{walk_source_files, walk_source_files_pruned};

#[test]
fn source_walk_prunes_only_excluded_untrusted_descendants() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let excluded = root.join(".git");
    std::fs::create_dir(&excluded).unwrap();
    let ordinary = root.join("Visible.kt");
    let hidden = excluded.join("Hidden.java");
    std::fs::write(&ordinary, "class Visible").unwrap();
    std::fs::write(&hidden, "class Hidden {}").unwrap();

    let mut reader = vlie_vfs::Vfs::new().disk_reader();
    let ordinary = (ordinary, FileLanguage::Kotlin);
    let hidden = (hidden, FileLanguage::Java);
    let mut unread = Vec::new();
    assert_eq!(
        walk_source_files_pruned(root, &reader, &mut unread).as_slice(),
        std::slice::from_ref(&ordinary)
    );
    assert_eq!(
        walk_source_files_pruned(&excluded, &reader, &mut unread).as_slice(),
        std::slice::from_ref(&hidden)
    );
    let both = [hidden, ordinary];
    assert_eq!(walk_source_files(root, &mut unread), both);
    reader.set_trusted_roots([excluded]);
    assert_eq!(walk_source_files_pruned(root, &reader, &mut unread), both);
    assert!(unread.is_empty());
}
