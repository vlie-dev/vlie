// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source ranges and file identities as they are stored.

use text_size::TextRange;
use vlie_core::FileId;
use vlie_store::rkyv_with::{ArchivedRange, ArchivedStoredFileId, Coordinate};
use vlie_store::{Store, Table};

use crate::support::{format_dir, is_open, payload, store};

#[test]
fn rejects_reversed_ranges() {
    let bytes = [2, 0, 0, 0, 1, 0, 0, 0];
    assert!(rkyv::access::<ArchivedRange, rkyv::rancor::Error>(&bytes).is_err());
}

#[test]
fn reads_ordered_and_empty_ranges() {
    for (start, end) in [(0u32, 0u32), (1, 1), (1, 2), (0, u32::MAX)] {
        let bytes = [start.to_le_bytes(), end.to_le_bytes()].concat();
        let archived = rkyv::access::<ArchivedRange, rkyv::rancor::Error>(&bytes).unwrap();
        assert_eq!(
            TextRange::from(archived),
            TextRange::new(start.into(), end.into())
        );
    }
}

#[test]
fn rejects_invalid_and_reserved_file_ids() {
    for raw in [0u32, 42, FileId::MAX_INDEX] {
        let bytes = raw.to_le_bytes();
        let archived =
            rkyv::access::<ArchivedStoredFileId, rkyv::rancor::Error>(&bytes).expect("valid");
        assert_eq!(FileId::from(archived), FileId::new(raw));
    }
    for raw in [FileId::RESERVED_BIT, FileId::RESERVED_BIT | 1, u32::MAX] {
        let bytes = raw.to_le_bytes();
        assert!(
            rkyv::access::<ArchivedStoredFileId, rkyv::rancor::Error>(&bytes).is_err(),
            "expected reserved/invalid file id {raw:#x} to be rejected"
        );
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
struct Declaration {
    #[rkyv(with = Coordinate)]
    file: FileId,
    #[rkyv(with = Coordinate)]
    range: TextRange,
}

/// A record's coordinates take twelve little-endian bytes on disk, which is
/// the layout another build of the same format reads.
#[test]
fn coordinates_round_trip_as_fixed_width_integers() {
    let (_dir, store) = store();
    for (file, start, end) in [
        (0, 0, 0),
        (7, 3, 11),
        (FileId::MAX_INDEX, u32::MAX - 1, u32::MAX),
    ] {
        let declaration = Declaration {
            file: FileId::new(file),
            range: TextRange::new(start.into(), end.into()),
        };
        store
            .write(|w| w.put(Table::Symbols, b"declaration", &declaration))
            .unwrap();
        assert_eq!(
            payload(&store, Table::Symbols, b"declaration"),
            Some([file, start, end].map(u32::to_le_bytes).concat())
        );
        assert_eq!(
            store.get::<Declaration>(Table::Symbols, b"declaration"),
            Some(declaration)
        );
    }
}

/// A reversed range or a reserved identifier under a valid checksum is
/// corruption: it is a miss, the store is set aside, and the next opening
/// starts afresh.
#[test]
fn a_stored_coordinate_that_cannot_be_sets_the_store_aside_until_it_is_reopened() {
    let damaged = [
        [FileId::RESERVED_BIT, 0, 0],
        [u32::MAX, 0, 0],
        [7, 2, 1],
        [7, u32::MAX, 0],
    ];
    for fields in damaged {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::shared(dir.path()).unwrap();
        let bytes = fields.map(u32::to_le_bytes).concat();
        store
            .write(|w| w.put_raw(Table::ItemTree, b"bad", &bytes))
            .unwrap();

        assert_eq!(store.get::<Declaration>(Table::ItemTree, b"bad"), None);
        assert!(store.is_corrupt(), "{fields:?} must set the store aside");
        let marker = format_dir(dir.path()).join("corrupt");
        assert!(marker.exists());
        drop(store);
        assert!(!is_open(dir.path()));

        let recovered = Store::shared(dir.path()).unwrap();
        assert!(!recovered.is_corrupt());
        assert!(!marker.exists());
        assert_eq!(payload(&recovered, Table::ItemTree, b"bad"), None);
        let valid = Declaration {
            file: FileId::new(7),
            range: TextRange::new(1.into(), 2.into()),
        };
        recovered
            .write(|w| w.put(Table::ItemTree, b"good", &valid))
            .unwrap();
        assert_eq!(
            recovered.get::<Declaration>(Table::ItemTree, b"good"),
            Some(valid)
        );
    }
}
