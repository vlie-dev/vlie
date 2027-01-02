// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_vfs::FileLanguage;
use vlie_workspace::bootstrap::walk_source_files;

#[test]
fn source_walk_prunes_only_excluded_untrusted_descendants() {
    let dir = tempfile::tempdir().unwrap();
    let root_path = dir.path().canonicalize().unwrap();
    let root = root_path.as_path();
    let excluded = root.join(".git");
    std::fs::create_dir(&excluded).unwrap();
    let ordinary = root.join("Visible.kt");
    let hidden = excluded.join("Hidden.java");
    std::fs::write(&ordinary, "class Visible").unwrap();
    std::fs::write(&hidden, "class Hidden {}").unwrap();

    let reader = vlie_vfs::Vfs::new().disk_reader();
    let mut unread = Vec::new();
    let ordinary = (ordinary, FileLanguage::Kotlin);
    let hidden = (hidden, FileLanguage::Java);
    assert_eq!(
        vlie_workspace::discover_workspace(root, &reader).files,
        std::slice::from_ref(&ordinary)
    );
    assert_eq!(
        walk_source_files(&excluded, &mut unread),
        std::slice::from_ref(&hidden)
    );
    assert_eq!(
        walk_source_files(root, &mut unread),
        [hidden.clone(), ordinary.clone()]
    );
    std::fs::create_dir(root.join(".vlie")).unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{"version":2,"modules":[{
        "id":":trusted","source_roots":[{"path":".git","kind":"source","language":"java"}]
    }]}"#,
    )
    .unwrap();
    assert_eq!(
        vlie_workspace::discover_workspace(root, &reader).files,
        [hidden, ordinary]
    );
    assert!(unread.is_empty());
}

/// Absence is an empty walk, whereas an invalid root resolution leaves its
/// directory unread. A symlink cycle is an OS failure independent of uid.
#[cfg(unix)]
#[test]
fn source_walk_distinguishes_absent_and_unreadable_roots() {
    let tmp = tempfile::tempdir().unwrap();
    let missing = tmp.path().join("missing");
    let looping = tmp.path().join("looping");
    std::os::unix::fs::symlink(&looping, &looping).unwrap();
    let mut unread = Vec::new();
    assert!(walk_source_files(&missing, &mut unread).is_empty());
    assert!(unread.is_empty());
    assert!(walk_source_files(&looping, &mut unread).is_empty());
    assert_eq!(unread, [looping]);
}
