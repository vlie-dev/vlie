// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_vfs::Vfs;

/// REQ-1008, REQ-7029: deduplication compares what the VFS reader
/// decodes, with the byte sequences it couldn't map: identical bytes
/// that two encodings decode differently are two files, so are
/// different undecodable bytes that leave the same text, and different
/// bytes that decode alike, a BOM and none, are one.
#[test]
fn deduplication_compares_decoded_text_and_undecodable_bytes() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let latin_root = root.join("encoding");
    let latin = latin_root.join("latin");
    let invalid = root.join("invalid");
    let bom_root = root.join("bom");
    for directory in [&latin, &invalid, &bom_root] {
        std::fs::create_dir_all(directory).unwrap();
    }
    let write = |directory: &std::path::Path, name: &str, bytes: &[u8]| {
        let path = directory.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    };
    let selected = |directory: &std::path::Path, reader: &vlie_vfs::DiskReader| {
        vlie_workspace::discover_workspace(directory, reader)
            .source_files()
            .map(std::path::Path::to_path_buf)
            .collect::<Vec<_>>()
    };
    let mut reader = Vfs::new().disk_reader();
    reader.set_source_encodings([(
        latin.clone(),
        vlie_vfs::SourceEncoding::javac(Some("ISO-8859-1")),
    )]);
    let bytes = b"class A { String s = \"\xe9\"; }";
    let plain = write(&latin_root, "A.java", bytes);
    let in_latin = write(&latin, "A.java", bytes);
    assert_eq!(selected(&latin_root, &reader), [plain, in_latin]);

    let reader = Vfs::new().disk_reader();
    let fe = write(&invalid, "Fe.java", b"class A { String s = \"\xfe\"; }");
    let ff = write(&invalid, "Ff.java", b"class A { String s = \"\xff\"; }");
    assert_eq!(selected(&invalid, &reader), [fe, ff]);

    let bare = write(&bom_root, "Bare.java", b"class B {}");
    write(&bom_root, "Bom.java", b"\xef\xbb\xbfclass B {}");
    assert_eq!(selected(&bom_root, &reader), [bare]);
}

/// Snapshot sharing excludes unsaved and stale sources while retaining the
/// exact owned text handle of an unchanged disk-backed source.
#[test]
fn working_tree_snapshot_shares_only_current_disk_backed_text() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let clean = root.join("Clean.java");
    let open = root.join("Open.kt");
    let stale = root.join("Stale.java");
    std::fs::write(&clean, "class Clean {}").unwrap();
    std::fs::write(&open, "class Open").unwrap();
    std::fs::write(&stale, "class Stale {}").unwrap();
    let mut db = vlie_salsa::VlieDatabase::new();
    let mut vfs = Vfs::new();
    vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root);
    let open_id = vfs.lookup(&open).unwrap();
    assert!(vfs.set_overlay(open_id, "class Edited"));
    std::fs::write(&stale, "class Replaced {}").unwrap();
    let file = db.lookup_file(vfs.lookup(&clean).unwrap()).unwrap();
    let snapshot = vlie_workspace::WorkingTreeSnapshot::from_workspace(&db, &vfs);
    let shared = snapshot.get(&clean).unwrap();
    assert!(std::sync::Arc::ptr_eq(&shared.content, file.content(&db)));
    assert_eq!(shared.hash, file.content_hash(&db));
    assert!(snapshot.get(&open).is_none());
    assert!(snapshot.get(&stale).is_none());
    assert!(snapshot.get(&root.join("Absent.kt")).is_none());
}

/// The discovery fingerprint distinguishes exact size-boundary content,
/// oversized sources and sources absent when read.
#[test]
fn source_fingerprints_keep_size_limit_and_absence_distinct() {
    use std::io::ErrorKind;
    use vlie_workspace::layout::SourceFingerprint;

    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("A.java");
    let reader = Vfs::new().with_max_file_size(3).disk_reader();
    std::fs::write(&path, "abc").unwrap();
    assert_eq!(
        SourceFingerprint::read(&reader, &path),
        SourceFingerprint::Loaded {
            hash: vlie_core::ContentHash::of("abc"),
            undecodable: None,
        }
    );
    std::fs::write(&path, "abcd").unwrap();
    assert_eq!(
        SourceFingerprint::read(&reader, &path),
        SourceFingerprint::TooLarge
    );
    std::fs::remove_file(&path).unwrap();
    assert_eq!(
        SourceFingerprint::read(&reader, &path),
        SourceFingerprint::Unreadable(ErrorKind::NotFound)
    );
}
