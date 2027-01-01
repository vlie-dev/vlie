// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public foundational data, language, and pure algorithm tests.

use vlie_test_support as _;

use vlie_core::{ContentHash, FileId};

/// An archive of `entries` bytes of local data, then the central
/// directory `directory` and the record that ends the archive, with
/// `comment`.
fn archive(entries: &[u8], directory: &[u8], comment: &[u8]) -> Vec<u8> {
    let mut bytes = entries.to_vec();
    bytes.extend(directory);
    bytes.extend(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
    bytes.extend((directory.len() as u32).to_le_bytes());
    bytes.extend((entries.len() as u32).to_le_bytes());
    bytes.extend((comment.len() as u16).to_le_bytes());
    bytes.extend(comment);
    bytes
}

#[test]
fn runtime_image_hash_includes_bytes_before_a_zip_like_tail() {
    for magic in [0xCAFE_DADAu32.to_be_bytes(), 0xCAFE_DADAu32.to_le_bytes()] {
        let mut prefix = magic.to_vec();
        prefix.extend(b"runtime image data");
        let bytes = archive(&prefix, b"directory", b"");
        let expected = ContentHash::of_bytes(&bytes);
        assert_eq!(ContentHash::of_archive_bytes(&bytes), expected);
        assert_eq!(
            ContentHash::of_archive_reader(&mut std::io::Cursor::new(bytes)).unwrap(),
            expected
        );
    }
}

#[test]
fn zip64_locator_requires_a_whole_file_hash_even_with_small_legacy_fields() {
    let local = b"local bytes";
    let directory = b"directory";
    for comment in [Vec::new(), vec![b'x'; usize::from(u16::MAX)]] {
        let mut bytes = archive(local, directory, &comment);
        let end = local.len() + directory.len();
        let mut extended = b"PK\x06\x06".to_vec();
        extended.extend(44u64.to_le_bytes());
        extended.extend(45u16.to_le_bytes());
        extended.extend(45u16.to_le_bytes());
        extended.extend([0; 8]); // disk numbers
        extended.extend(1u64.to_le_bytes());
        extended.extend(1u64.to_le_bytes());
        extended.extend((directory.len() as u64).to_le_bytes());
        extended.extend((local.len() as u64).to_le_bytes());
        extended.extend(b"PK\x06\x07");
        extended.extend(0u32.to_le_bytes());
        extended.extend((end as u64).to_le_bytes());
        extended.extend(1u32.to_le_bytes());
        bytes.splice(end..end, extended);
        let expected = ContentHash::of_bytes(&bytes);
        assert_eq!(ContentHash::of_archive_bytes(&bytes), expected);
        assert_eq!(
            ContentHash::of_archive_reader(&mut std::io::Cursor::new(bytes)).unwrap(),
            expected
        );
    }
}

#[test]
fn hashing_an_open_archive_matches_its_bytes() {
    let bytes = archive(b"entry", b"directory", b"comment");
    let expected = ContentHash::of_archive_bytes(&bytes);
    let mut open = std::io::Cursor::new(bytes);
    assert_eq!(ContentHash::of_archive_reader(&mut open).unwrap(), expected);
    let mut plain = std::io::Cursor::new(b"runtime image");
    assert_eq!(
        ContentHash::of_archive_reader(&mut plain).unwrap(),
        ContentHash::of_bytes(b"runtime image")
    );
}

#[test]
fn file_id_construction() {
    let id = FileId::new(42);
    assert_eq!(id.index(), 42);
    assert!(id.is_valid());
}

#[test]
fn file_id_invalid() {
    let id = FileId::INVALID;
    assert!(!id.is_valid());
    assert!(id.is_reserved());
    assert!(FileId::new(FileId::RESERVED_BIT).is_reserved());
    assert!(!FileId::new(FileId::RESERVED_BIT).is_valid());
    assert_eq!(FileId::try_new(FileId::RESERVED_BIT), None);
    assert_eq!(FileId::try_new(u32::MAX), None);
    assert_eq!(FileId::try_new(FileId::MAX_INDEX), Some(FileId::MAX));
    assert!(FileId::MAX.is_valid());
    assert!(!FileId::MAX.is_reserved());
}

#[test]
fn content_hash_of() {
    let hash = ContentHash::of("hello world");
    assert!(!hash.is_unknown());
    assert_eq!(hash, ContentHash::of("hello world"));
    assert_ne!(hash, ContentHash::of("different"));
}

#[test]
fn content_hash_unknown() {
    let hash = ContentHash::UNKNOWN;
    assert!(hash.is_unknown());
    assert_eq!(hash, ContentHash::default());
}

#[test]
fn content_hash_different_strings() {
    let h1 = ContentHash::of("a");
    let h2 = ContentHash::of("b");
    assert_ne!(h1, h2);
}

#[test]
fn a_hash_reads_back_from_hexadecimal_digits_alone() {
    let hash = ContentHash::of("hello world");
    assert_eq!(ContentHash::from_hex(&hash.to_string()), Some(hash));
    for text in ["+f".repeat(16), "0".repeat(31), "g".repeat(32)] {
        assert_eq!(ContentHash::from_hex(&text), None, "{text}");
    }
}

#[test]
fn content_hash_empty_string() {
    let hash = ContentHash::of("");
    assert!(!hash.is_unknown());
}
