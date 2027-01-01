// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_vfs::{DiskRead, SourceEncoding, Vfs, read_bytes};

#[test]
fn review_edit_reader_rejects_non_regular_paths() {
    let dir = tempfile::tempdir().unwrap();
    let error = Vfs::new().read_for_edit(dir.path()).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
}

#[test]
fn review_reader_clones_keep_their_own_registered_roots() {
    let mut reader = Vfs::new().with_max_file_size(1024).disk_reader();
    reader.set_source_encodings([(
        PathBuf::from("/w/src"),
        SourceEncoding::javac(Some("US-ASCII")),
    )]);
    let clone = reader.clone();
    reader.set_source_encodings([(PathBuf::from("/w/src"), SourceEncoding::utf8())]);
    reader.set_trusted_roots([PathBuf::from("/w/target/gen")]);
    assert_eq!(
        clone.encoding_for(Path::new("/w/src/A.java")),
        SourceEncoding::javac(Some("US-ASCII"))
    );
    assert_eq!(
        reader.encoding_for(Path::new("/w/src/A.java")),
        SourceEncoding::utf8()
    );
    assert!(!clone.admits_path(Path::new("/w/target/gen/A.kt")));
    assert!(reader.admits_path(Path::new("/w/target/gen/A.kt")));
}

/// REQ-1089, REQ-1090: an excluded path is admitted only under a
/// trusted root, and a walk prunes an excluded directory unless a
/// trusted root or generated source can lie under it.
#[test]
fn exclusions_hold_except_under_trusted_roots() {
    let mut reader = Vfs::new().with_max_file_size(1024).disk_reader();
    assert!(!reader.admits_path(Path::new("/w/.git/Hidden.java")));
    assert!(!reader.admits_path(Path::new("/w/target/gen/A.java")));
    assert!(reader.prunes(Path::new("/w/.git")));
    assert!(reader.prunes(Path::new("/w/node_modules")));
    // `target/generated-sources/` is source, so `target` isn't pruned.
    assert!(!reader.prunes(Path::new("/w/target")));
    assert!(!reader.prunes(Path::new("/w/src")));

    reader.set_trusted_roots([PathBuf::from("/w/target/gen")]);
    assert!(reader.admits_path(Path::new("/w/target/gen/A.java")));
    assert!(!reader.admits_path(Path::new("/w/target/other/B.java")));
    reader.set_trusted_roots([PathBuf::from("/w/out/gen")]);
    assert!(!reader.prunes(Path::new("/w/out")));
    assert!(reader.prunes(Path::new("/w/bin")));
}

/// REQ-1090, REQ-8259: a watcher that filters with the reader passes on
/// a source under a trusted root whatever exclusion covers it, and the
/// directories that lead to it, and drops what validation would drop.
#[test]
fn a_watcher_passes_on_what_validation_admits() {
    let mut reader = Vfs::new().with_max_file_size(1024).disk_reader();
    reader.set_trusted_roots([PathBuf::from("/w/target/gen")]);
    assert!(reader.concerns(Path::new("/w/target/gen/G.java")));
    assert!(reader.concerns(Path::new("/w/target/gen/pkg")));
    assert!(reader.concerns(Path::new("/w/target")));
    assert!(reader.concerns(Path::new("/w/src/A.kt")));
    assert!(!reader.concerns(Path::new("/w/target/classes/B.java")));
    assert!(!reader.concerns(Path::new("/w/.git")));
    assert!(!reader.concerns(Path::new("/w/node_modules/pkg/C.java")));

    let tmp = tempfile::tempdir().unwrap();
    let notes = tmp.path().join("notes.txt");
    std::fs::write(&notes, "no source").unwrap();
    assert!(!reader.concerns(&notes), "a file of another kind");
    assert!(reader.concerns(tmp.path()), "a directory may hold sources");
}

/// REQ-8270, REQ-8268: under a source root whose module passes javac
/// `-encoding`, a Java file decodes with that encoding and a Kotlin
/// file beside it decodes as UTF-8 all the same.
#[test]
fn a_kotlin_file_decodes_as_utf8_under_a_root_with_a_javac_encoding() {
    let tmp = tempfile::tempdir().unwrap();
    let root = Vfs::canonical_path(tmp.path());
    let java = root.join("J.java");
    let kotlin = root.join("K.kt");
    // "é" in UTF-8, which ISO-8859-1 reads as two characters.
    let bytes = b"// \xc3\xa9\n";
    std::fs::write(&java, bytes).unwrap();
    std::fs::write(&kotlin, bytes).unwrap();
    let mut reader = Vfs::new().with_max_file_size(1024).disk_reader();
    reader.set_source_encodings([(root, SourceEncoding::javac(Some("ISO-8859-1")))]);

    let text = |path: &Path| match reader.read(path).unwrap() {
        DiskRead::Loaded { content, .. } => content.to_string(),
        DiskRead::TooLarge => panic!("{} is within the limit", path.display()),
    };
    assert_eq!(text(&java), "// \u{c3}\u{a9}\n");
    assert_eq!(text(&kotlin), "// \u{e9}\n");
}

/// REQ-1089: a file over the size limit is reported as such, and a
/// path that names no regular file is an error, never a read.
#[test]
fn a_read_refuses_what_is_no_regular_file_within_the_limit() {
    let tmp = tempfile::tempdir().unwrap();
    let big = tmp.path().join("Big.java");
    std::fs::write(&big, "class Big {}").unwrap();
    let reader = Vfs::new().with_max_file_size(4).disk_reader();
    assert_eq!(reader.read(&big).unwrap(), DiskRead::TooLarge);
    assert!(!reader.fits(&big));
    assert!(reader.fits(&tmp.path().join("Missing.java")));
    let error = reader.read(tmp.path()).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
}

#[test]
fn raw_bytes_come_from_regular_files_only() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("index");
    std::fs::write(&file, [0xff, b'\r', b'\n']).unwrap();
    assert_eq!(read_bytes(&file).unwrap(), [0xff, b'\r', b'\n']);
    assert_eq!(
        read_bytes(dir.path()).unwrap_err().kind(),
        std::io::ErrorKind::InvalidInput
    );
}
