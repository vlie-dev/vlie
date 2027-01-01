// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use rustc_hash::FxHashMap;
use vlie_vfs::Vfs;
use vlie_workspace::bootstrap::dedup::earlier_copy_owner;

/// REQ-1008, REQ-7029: deduplication compares what the VFS reader
/// decodes, with the byte sequences it couldn't map: identical bytes
/// that two encodings decode differently are two files, so are
/// different undecodable bytes that leave the same text, and different
/// bytes that decode alike, a BOM and none, are one.
#[test]
fn deduplication_compares_decoded_text_and_undecodable_bytes() {
    let tmp = tempfile::TempDir::new().unwrap();
    let write = |name: &str, bytes: &[u8]| {
        let path = tmp.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    };
    let owner = |reader: &vlie_vfs::DiskReader, first: &Path, second: &Path| {
        let mut seen = FxHashMap::default();
        assert!(
            earlier_copy_owner(
                &vlie_workspace::layout::SourceFingerprint::read(reader, first),
                first,
                None,
                &mut seen,
                &None
            )
            .is_none()
        );
        earlier_copy_owner(
            &vlie_workspace::layout::SourceFingerprint::read(reader, second),
            second,
            None,
            &mut seen,
            &None,
        )
        .is_some()
    };

    let latin = tmp.path().join("latin");
    std::fs::create_dir(&latin).unwrap();
    let mut reader = Vfs::new().disk_reader();
    reader.set_source_encodings([(
        latin.clone(),
        vlie_vfs::SourceEncoding::javac(Some("ISO-8859-1")),
    )]);
    let bytes = b"class A { String s = \"\xe9\"; }";
    let (plain, in_latin) = (write("A.java", bytes), latin.join("A.java"));
    std::fs::write(&in_latin, bytes).unwrap();
    assert!(
        !owner(&reader, &plain, &in_latin),
        "two encodings, two files"
    );

    let reader = Vfs::new().disk_reader();
    let (ff, fe) = (
        write("Ff.java", b"class A { String s = \"\xff\"; }"),
        write("Fe.java", b"class A { String s = \"\xfe\"; }"),
    );
    assert!(!owner(&reader, &ff, &fe), "different undecodable bytes");

    let (bare, bom) = (
        write("Bare.java", b"class B {}"),
        write("Bom.java", b"\xef\xbb\xbfclass B {}"),
    );
    assert!(owner(&reader, &bare, &bom), "a BOM decodes away");
}
