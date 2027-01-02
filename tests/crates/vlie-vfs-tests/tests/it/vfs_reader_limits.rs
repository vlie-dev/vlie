// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_vfs::{DiskRead, SourceEncoding, Vfs, is_confirmed_absent};

#[test]
fn review_source_reads_are_bounded_by_actual_bytes() {
    let mut bytes = std::io::Cursor::new([b'a'; 128]);
    let reader = Vfs::new().with_max_file_size(8).disk_reader();
    assert_eq!(
        reader
            .read_contents(Path::new("A.kt"), &mut bytes, 128, None)
            .unwrap(),
        DiskRead::TooLarge
    );
    assert_eq!(bytes.position(), 9);
    let reader = Vfs::new().with_max_file_size(0).disk_reader();
    assert!(
        matches!(reader.read_contents(Path::new("A.kt"), std::io::empty(), 0, None).unwrap(), DiskRead::Loaded { content, .. } if content.is_empty())
    );
}

/// REQ-8254: roots registered in one batch each decode with their own
/// encoding, the deepest root wins, and a root registered again takes
/// its new encoding without a second entry.
#[test]
fn a_batch_of_source_roots_registers_each_once() {
    let latin = SourceEncoding::javac(Some("ISO-8859-1"));
    let ascii = SourceEncoding::javac(Some("US-ASCII"));
    let mut reader = Vfs::new().disk_reader();
    reader.set_source_encodings([
        (PathBuf::from("/r/a"), latin.clone()),
        (PathBuf::from("/r/a/deep"), ascii.clone()),
        (PathBuf::from("/r/b"), SourceEncoding::utf8()),
    ]);
    assert_eq!(reader.encoding_for(Path::new("/r/a/A.java")), latin);
    assert_eq!(reader.encoding_for(Path::new("/r/a/deep/D.java")), ascii);
    assert_eq!(
        reader.encoding_for(Path::new("/r/c/C.java")),
        SourceEncoding::utf8()
    );

    reader.set_source_encodings([(PathBuf::from("/r/b"), latin.clone())]);
    assert_eq!(reader.encoding_for(Path::new("/r/b/B.java")), latin);
    assert_eq!(reader.encoding_for(Path::new("/r/a/deep/D.java")), ascii);
}

#[test]
fn decoder_size_boundary_is_inclusive_and_unlimited_does_not_wrap() {
    for (limit, bytes, fits) in [
        (0, b"".as_slice(), true),
        (0, b"x", false),
        (2, b"ab", true),
        (2, b"abc", false),
        (u64::MAX, b"abc", true),
    ] {
        let path = Path::new("A.kt");
        let reader = Vfs::new().with_max_file_size(limit).disk_reader();
        for result in [
            reader.decode_bytes(path, bytes),
            reader.read_contents(path, bytes, 0, None).unwrap(),
        ] {
            match result {
                DiskRead::Loaded { content, .. } => {
                    assert!(fits, "limit {limit}, bytes {bytes:?}");
                    assert_eq!(content.as_bytes(), bytes);
                }
                DiskRead::TooLarge => assert!(!fits, "limit {limit}, bytes {bytes:?}"),
            }
        }
    }
}

#[test]
fn absence_classification_distinguishes_unreadable_files() {
    use std::io::ErrorKind::*;
    for (kind, absent) in [
        (NotFound, true),
        (NotADirectory, true),
        (PermissionDenied, false),
        (InvalidInput, false),
        (Interrupted, false),
        (Other, false),
    ] {
        assert_eq!(is_confirmed_absent(kind), absent, "{kind:?}");
    }
}

#[test]
fn trusted_roots_do_not_unprune_sibling_prefixes() {
    let mut reader = Vfs::new().disk_reader();
    reader.set_trusted_roots([
        PathBuf::from("/w/target/other"),
        PathBuf::from("/w/out/gen2"),
    ]);
    assert!(!reader.prunes(Path::new("/w/out")));
    assert!(reader.prunes(Path::new("/w/out/gen")));
    assert!(reader.prunes(Path::new("/w/target/classes")));
    assert!(!reader.prunes(Path::new("/w/target/other")));
}
