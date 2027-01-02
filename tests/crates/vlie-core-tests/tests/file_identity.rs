// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public foundational data, language, and pure algorithm tests.

use vlie_test_support as _;

use std::io::{self, Cursor, Read, Seek, SeekFrom};

use vlie_core::{ContentHash, FileId, classpath_service_name};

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
    assert_eq!(id.to_string(), "42");
    assert!(id.is_valid());
}

#[test]
fn file_id_invalid() {
    let id = FileId::INVALID;
    assert!(!id.is_valid());
    assert_eq!(FileId::default(), id);
    assert_eq!(FileId::RESERVED_BIT, 0x8000_0000);
    assert!(!FileId::new(0x8000_0000).is_valid());
    assert!(!FileId::new(0x8000_0007).is_valid());
    assert_eq!(FileId::MAX, FileId::new(0x7FFF_FFFF));
    assert!(FileId::MAX.is_valid());
    assert!(FileId::new(0).is_valid());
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

#[test]
fn allocator_issues_max_once_and_panics_at_reserved_boundary() {
    let allocator = vlie_core::FileIdAllocator::new(FileId::MAX);
    let last = allocator.allocate();
    assert_eq!(last, FileId::MAX);
    assert!(last.is_valid());
    assert_eq!(allocator.allocated_end(), FileId::RESERVED_BIT);
    let exhausted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| allocator.allocate()));
    assert!(exhausted.is_err());
    assert_eq!(allocator.allocated_end(), FileId::RESERVED_BIT);
}

#[test]
fn allocator_rejects_reserved_initial_id() {
    for id in [FileId::INVALID, FileId::new(FileId::RESERVED_BIT)] {
        assert!(std::panic::catch_unwind(|| vlie_core::FileIdAllocator::new(id)).is_err());
    }
}

#[test]
fn sparse_file_table_has_four_physical_slots_and_views_share_the_primary_slot() {
    use vlie_core::{FileTable, SnapshotIdentityNamespace};

    let ids = [900, 10, 250, 50].map(FileId::new);
    let namespace = SnapshotIdentityNamespace::validate(ids.len(), ids).unwrap();
    let mut table = FileTable::new();
    table.reserve_snapshot_namespace(&namespace);
    for id in ids {
        assert_eq!(table.insert(Some(id), Some(id.index())), id);
    }

    let primary = FileId::new(250);
    let view = table.add_view(primary);
    assert_eq!(view, FileId::new(901));
    let second_view = table.add_view(view);
    assert_eq!(second_view, FileId::new(902));
    // A tombstone is still one physical slot; views never get one.
    *table.physical_entry_mut(FileId::new(50)).unwrap() = None;
    assert_eq!(table.physical_entries().len(), 4);
    assert_eq!(
        table.physical_entries().keys().copied().collect::<Vec<_>>(),
        [10, 50, 250, 900].map(FileId::new)
    );
    assert_eq!(table.physical_entries().get(&FileId::new(50)), Some(&None));
    assert!(!table.physical_entries().contains_key(&view));
    assert!(!table.physical_entries().contains_key(&second_view));
    assert!(table.physical_entry_mut(view).is_none());
    assert!(table.physical_entry_mut(second_view).is_none());
    assert!(std::ptr::eq(
        table.entry(primary).unwrap(),
        table.entry(view).unwrap()
    ));
    assert!(std::ptr::eq(
        table.entry(primary).unwrap(),
        table.entry(second_view).unwrap()
    ));
    *table.physical_entry_mut(primary).unwrap() = Some(99);
    assert_eq!(table.entry(view), Some(&Some(99)));
    assert_eq!(table.entry(second_view), Some(&Some(99)));
    assert_eq!(table.ids_of(second_view), [primary, view, second_view]);
    assert_eq!(table.physical_entries().len(), 4);

    // Preferred IDs occupied by either a primary or a view fall back
    // to fresh allocation instead of replacing their original payload.
    let after_primary = table.insert(Some(primary), Some(1));
    let after_view = table.insert(Some(view), Some(2));
    assert_eq!(
        (after_primary, after_view),
        (FileId::new(903), FileId::new(904))
    );
    assert_eq!(table.physical_entries().len(), 6);
    assert_eq!(table.entry(primary), Some(&Some(99)));
    assert_eq!(table.entry(view), Some(&Some(99)));
}

#[test]
fn file_table_clones_share_allocation_but_keep_their_own_physical_values() {
    use vlie_core::FileTable;

    let mut live = FileTable::new();
    let primary = live.insert(None, "live");
    let mut temporary = live.clone();
    let view = temporary.add_view(primary);
    *temporary.physical_entry_mut(primary).unwrap() = "temporary";
    assert_eq!(live.entry(primary), Some(&"live"));
    assert_eq!(temporary.entry(view), Some(&"temporary"));
    assert!(live.entry(view).is_none());
    assert_eq!(live.physical_entries().len(), 1);
    assert_eq!(temporary.physical_entries().len(), 1);
    let temporary_file = temporary.insert(None, "new temporary");
    let live_file = live.insert(None, "new live");
    assert_eq!(temporary_file, FileId::new(2));
    assert_eq!(live_file, FileId::new(3));
    assert!(live.entry(temporary_file).is_none());
    assert!(temporary.entry(live_file).is_none());
    assert_eq!(live.physical_entries().len(), 2);
    assert_eq!(temporary.physical_entries().len(), 2);
}

/// The digest of nothing that the xxHash3 specification gives, its bytes from
/// the lowest up.
#[test]
fn a_hash_is_written_from_its_lowest_byte_up() {
    const EMPTY: u128 = 0x99aa_06d3_0147_98d8_6001_c324_468d_497f;
    let hash = ContentHash::of_bytes(b"");
    assert_eq!(hash, ContentHash::from_xxh3_128(EMPTY));
    assert_eq!(hash, ContentHash::of(""));
    assert_eq!(hash.to_string(), "7f498d4624c30160d8984701d306aa99");
    assert_eq!(hash.as_bytes()[..2], [0x7f, 0x49]);
    assert_eq!(hash.as_bytes()[15], 0x99);
}

#[test]
fn a_hash_is_read_in_either_case_and_from_ascii_alone() {
    let hash = ContentHash::from_hex("7F498D4624C30160D8984701D306AA99");
    assert_eq!(hash, Some(ContentHash::of("")));
    for text in [
        "",
        "7f498d4624c30160d8984701d306aa9",
        "7f498d4624c30160d8984701d306aa990",
        "-f498d4624c30160d8984701d306aa99",
        "7f 98d4624c30160d8984701d306aa99",
        // 32 bytes, with a letter of two bytes over the border of a pair.
        "a\u{e9}a498d4624c30160d8984701d306aa9",
    ] {
        assert_eq!(ContentHash::from_hex(text), None, "{text:?}");
    }
}

/// The hash of the archive `bytes` by both ways to read it, and the range that
/// identifies it.
fn archive_identity(bytes: &[u8]) -> (ContentHash, std::ops::Range<u64>) {
    let hash = ContentHash::of_archive_bytes(bytes);
    let mut reader = Cursor::new(bytes);
    assert_eq!(ContentHash::of_archive_reader(&mut reader).unwrap(), hash);
    (hash, ContentHash::archive_byte_range(&mut reader).unwrap())
}

/// A rebuilt archive differs in its local data and its comment alone, such as
/// by the padding before an entry.
#[test]
fn an_archive_is_identified_by_its_central_directory() {
    let directory = b"directory";
    let expected = ContentHash::of_bytes(directory);
    assert_eq!(
        archive_identity(&archive(b"", directory, b"")),
        (expected, 0..9)
    );
    assert_eq!(
        archive_identity(&archive(b"local", directory, b"")),
        (expected, 5..14)
    );
    let longest = vec![b'x'; usize::from(u16::MAX)];
    assert_eq!(
        archive_identity(&archive(b"other", directory, &longest)),
        (expected, 5..14)
    );
    assert_ne!(
        archive_identity(&archive(b"local", b"Directory", b"")).0,
        expected
    );
    // An archive without entries has a directory of no bytes.
    assert_eq!(
        archive_identity(&archive(b"", b"", b"")),
        (ContentHash::of_bytes(b""), 0..0)
    );
}

/// A file whose end isn't an ordinary record is identified by all its bytes.
#[test]
fn a_file_without_an_ordinary_end_record_is_identified_as_a_whole() {
    let ordinary = archive(b"local", b"directory", b"comment");
    let record = b"local".len() + b"directory".len();
    let with = |at: usize, bytes: &[u8]| {
        let mut changed = ordinary.clone();
        changed[record + at..record + at + bytes.len()].copy_from_slice(bytes);
        changed
    };
    for (case, bytes) in [
        ("empty", Vec::new()),
        ("shorter than a signature", b"PK".to_vec()),
        ("shorter than a record", b"PK\x05\x06 and more".to_vec()),
        ("another signature", with(0, b"PK\x01\x02")),
        ("more entries than fit", with(10, &[0xFF; 2])),
        ("a size that doesn't fit", with(12, &[0xFF; 4])),
        ("an offset that doesn't fit", with(16, &[0xFF; 4])),
        (
            "a directory larger than the file",
            with(12, &15u32.to_le_bytes()),
        ),
        (
            "a comment longer than the file",
            with(20, &8u16.to_le_bytes()),
        ),
        ("a comment that ends early", with(20, &6u16.to_le_bytes())),
        ("a cut record", ordinary[..ordinary.len() - 8].to_vec()),
    ] {
        let whole = (ContentHash::of_bytes(&bytes), 0..bytes.len() as u64);
        assert_eq!(archive_identity(&bytes), whole, "{case}");
    }
    // The largest directory that the file has room for is still one.
    assert_eq!(archive_identity(&with(12, &14u32.to_le_bytes())).1, 0..14);
}

/// A comment can hold bytes that look like the record it follows.
#[test]
fn a_record_ends_where_its_comment_says() {
    let mut comment = b"see PK\x05\x06".to_vec();
    comment.extend([0; 30]);
    assert_eq!(
        archive_identity(&archive(b"local", b"directory", &comment)).1,
        5..14
    );
}

/// An archive that loses its end, or fails, between two reads.
struct Shrinking {
    bytes: Cursor<Vec<u8>>,
    /// What the archive answers once it is read from `start` again.
    then: Option<io::ErrorKind>,
    start: u64,
    reads: usize,
}

impl Read for Shrinking {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self.then {
            _ if self.reads < 2 => self.bytes.read(buffer),
            Some(kind) => Err(kind.into()),
            None => Ok(0),
        }
    }
}

impl Seek for Shrinking {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        if to == SeekFrom::Start(self.start) {
            self.reads = 2;
        }
        self.bytes.seek(to)
    }
}

#[test]
fn an_archive_that_changes_while_it_is_hashed_has_no_hash() {
    for (then, kind) in [
        (None, io::ErrorKind::UnexpectedEof),
        (
            Some(io::ErrorKind::PermissionDenied),
            io::ErrorKind::PermissionDenied,
        ),
    ] {
        let mut archive = Shrinking {
            bytes: Cursor::new(archive(b"local", b"directory", b"")),
            then,
            start: 5,
            reads: 0,
        };
        assert_eq!(
            ContentHash::of_archive_reader(&mut archive)
                .unwrap_err()
                .kind(),
            kind
        );
    }
}

#[test]
fn only_a_direct_provider_entry_names_a_service() {
    for (path, service) in [
        ("META-INF/services/java.sql.Driver", Some("java.sql.Driver")),
        ("META-INF/services/Driver", Some("Driver")),
        ("META-INF/services/", None),
        ("META-INF/services", None),
        ("META-INF/services/nested/Driver", None),
        ("META-INF/services/Driver/", None),
        ("/META-INF/services/Driver", None),
        ("BOOT-INF/META-INF/services/Driver", None),
        ("meta-inf/services/Driver", None),
        ("", None),
    ] {
        assert_eq!(classpath_service_name(path), service, "{path:?}");
    }
}
