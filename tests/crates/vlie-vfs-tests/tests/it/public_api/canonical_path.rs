// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#[cfg(unix)]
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

#[test]
fn case_and_unicode_aliases_follow_filesystem_identity_and_deleted_names_stay_interned() {
    use vlie_vfs::FileLanguage;
    let tmp = tempfile::tempdir().unwrap();
    let mut vfs = Vfs::new();
    for (name, alias) in [("Case.java", "case.java"), ("Café.kt", "Cafe\u{301}.kt")] {
        let file = tmp.path().join(name);
        let alternate = tmp.path().join(alias);
        std::fs::write(&file, "class A {}").unwrap();
        let language = FileLanguage::from_path(&file);
        let identity = vfs.intern_file(&file, language);
        let canonical = vfs.file_path(identity).to_path_buf();
        if alternate.is_file() {
            // APFS and NTFS can resolve alternate spellings to the same
            // file; a case-sensitive filesystem must not invent aliases.
            assert_eq!(vfs.lookup(&alternate), Some(identity));
        } else {
            assert_eq!(vfs.lookup(&alternate), None);
        }
        std::fs::remove_file(&file).unwrap();
        vfs.mark_deleted(identity);
        assert_eq!(vfs.lookup(&canonical), Some(identity));
        assert_eq!(vfs.intern_file(&canonical, language), identity);
        // Missing leaf spellings cannot be resolved by the filesystem.
        // A failed alternate lookup must not allocate a new identity.
        let expected = (canonical.file_name() == alternate.file_name()).then_some(identity);
        assert_eq!(vfs.lookup(&alternate), expected);
        assert_eq!(vfs.file_count(), 0);
    }
}
