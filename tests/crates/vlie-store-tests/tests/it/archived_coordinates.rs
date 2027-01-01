// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::FileId;
use vlie_store::rkyv_with::{ArchivedRange, ArchivedStoredFileId};

#[test]
fn rejects_reversed_ranges() {
    let bytes = [2, 0, 0, 0, 1, 0, 0, 0];
    assert!(rkyv::access::<ArchivedRange, rkyv::rancor::Error>(&bytes).is_err());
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
