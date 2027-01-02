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
