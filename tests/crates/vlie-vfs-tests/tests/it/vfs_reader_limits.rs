// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_vfs::{
    SourceEncoding,
    reader::{SourceEncodings, read_limited},
};

#[test]
fn review_source_reads_are_bounded_by_actual_bytes() {
    let mut bytes = std::io::Cursor::new([b'a'; 128]);
    assert_eq!(read_limited(&mut bytes, 8, 128).unwrap(), [b'a'; 9]);
    assert_eq!(bytes.position(), 9);
    assert_eq!(read_limited(std::io::empty(), 0, 0).unwrap().len(), 0);
}

/// REQ-8254: roots registered in one batch each decode with their own
/// encoding, the deepest root wins, and a root registered again takes
/// its new encoding without a second entry.
#[test]
fn a_batch_of_source_roots_registers_each_once() {
    let latin = SourceEncoding::javac(Some("ISO-8859-1"));
    let ascii = SourceEncoding::javac(Some("US-ASCII"));
    let mut encodings = SourceEncodings::default();
    encodings.extend([
        (PathBuf::from("/r/a"), latin.clone()),
        (PathBuf::from("/r/a/deep"), ascii.clone()),
        (PathBuf::from("/r/b"), SourceEncoding::utf8()),
    ]);
    assert_eq!(encodings.of(Path::new("/r/a/A.java")), latin);
    assert_eq!(encodings.of(Path::new("/r/a/deep/D.java")), ascii);
    assert_eq!(
        encodings.of(Path::new("/r/c/C.java")),
        SourceEncoding::utf8()
    );
    let before = encodings.len();

    encodings.extend([(PathBuf::from("/r/b"), latin.clone())]);
    assert_eq!(encodings.of(Path::new("/r/b/B.java")), latin);
    assert_eq!(encodings.len(), before);
}
