// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use vlie_core::{FileId, SnapshotIdentityError, SnapshotIdentityNamespace};

#[test]
fn valid_dense_and_sparse_snapshot_namespaces_succeed() {
    let empty = SnapshotIdentityNamespace::validate(0, []).expect("empty snapshot");
    assert_eq!(empty.next_free_id(), 0);
    assert_eq!(empty.max_id(), None);

    let dense = SnapshotIdentityNamespace::validate(
        3,
        [FileId::new(0), FileId::new(1), FileId::new(2)],
    )
    .expect("dense snapshot");
    assert_eq!(dense.file_count(), 3);
    assert_eq!(dense.id_count(), 3);
    assert_eq!(dense.max_id(), Some(FileId::new(2)));
    assert_eq!(dense.next_free_id(), 3);

    // Legitimate sparse IDs from views, deletions, and temporary clones
    // within `file_count * SPAN_FACTOR + SLACK`.
    let sparse = SnapshotIdentityNamespace::validate(
        4,
        [
            FileId::new(0),
            FileId::new(17),
            FileId::new(250),
            FileId::new(1087),
        ],
    )
    .expect("bounded sparse snapshot");
    assert_eq!(sparse.max_id(), Some(FileId::new(1087)));
    assert_eq!(sparse.next_free_id(), 1088);

    // Partial preferred IDs (fewer than `file_count`, as in seeded discovery).
    let partial = SnapshotIdentityNamespace::validate(5, [FileId::new(2), FileId::new(9)])
        .expect("partial snapshot");
    assert_eq!(partial.id_count(), 2);
    assert_eq!(partial.next_free_id(), 10);
}

#[test]
fn snapshot_namespace_rejects_reserved_out_of_range_sparse_duplicate_and_excess_ids() {
    assert_eq!(
        SnapshotIdentityNamespace::validate(1, [FileId::INVALID]),
        Err(SnapshotIdentityError::ReservedOrInvalid(FileId::INVALID))
    );
    let reserved = FileId::new(FileId::RESERVED_BIT);
    assert_eq!(
        SnapshotIdentityNamespace::validate(1, [reserved]),
        Err(SnapshotIdentityError::ReservedOrInvalid(reserved))
    );
    let reserved_high = FileId::new(FileId::RESERVED_BIT | 7);
    assert_eq!(
        SnapshotIdentityNamespace::validate(1, [reserved_high]),
        Err(SnapshotIdentityError::ReservedOrInvalid(reserved_high))
    );

    let above_ceiling = FileId::new(SnapshotIdentityNamespace::MAX_FILE_ID + 1);
    assert_eq!(
        SnapshotIdentityNamespace::validate(1, [above_ceiling]),
        Err(SnapshotIdentityError::OutOfRange {
            id: above_ceiling,
            max: SnapshotIdentityNamespace::MAX_FILE_ID,
        })
    );

    let limit = SnapshotIdentityNamespace::max_id_exclusive(2);
    let too_sparse = FileId::new(limit);
    assert_eq!(
        SnapshotIdentityNamespace::validate(2, [FileId::new(0), too_sparse]),
        Err(SnapshotIdentityError::ExceedsFileCountBound {
            id: too_sparse,
            file_count: 2,
            limit_exclusive: limit,
        })
    );

    assert_eq!(
        SnapshotIdentityNamespace::validate(0, [FileId::new(0)]),
        Err(SnapshotIdentityError::ExceedsFileCountBound {
            id: FileId::new(0),
            file_count: 0,
            limit_exclusive: 0,
        })
    );

    assert_eq!(
        SnapshotIdentityNamespace::validate(
            3,
            [FileId::new(4), FileId::new(1), FileId::new(4)]
        ),
        Err(SnapshotIdentityError::Duplicate(FileId::new(4)))
    );

    assert_eq!(
        SnapshotIdentityNamespace::validate(
            2,
            [FileId::new(0), FileId::new(1), FileId::new(2)]
        ),
        Err(SnapshotIdentityError::TooManyIds {
            count: 3,
            file_count: 2,
        })
    );

    let oversized_count = SnapshotIdentityNamespace::MAX_FILE_COUNT + 1;
    assert_eq!(
        SnapshotIdentityNamespace::validate(oversized_count, []),
        Err(SnapshotIdentityError::FileCountOutOfRange {
            file_count: oversized_count,
            max: SnapshotIdentityNamespace::MAX_FILE_COUNT,
        })
    );
}
