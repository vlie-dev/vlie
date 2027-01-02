// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use proptest::prelude::*;

use vlie_core::{FileId, SnapshotIdentityError, SnapshotIdentityNamespace};

#[test]
fn valid_dense_and_sparse_snapshot_namespaces_succeed() {
    let empty = SnapshotIdentityNamespace::validate(0, []).expect("empty snapshot");
    assert_eq!(empty.next_free_id(), 0);

    let dense =
        SnapshotIdentityNamespace::validate(3, [FileId::new(0), FileId::new(1), FileId::new(2)])
            .expect("dense snapshot");
    assert_eq!(dense.file_count(), 3);
    assert_eq!(dense.next_free_id(), 3);

    // Legitimate sparse IDs from views, deletions, and temporary clones
    // within 16 times the file count and 1024.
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
    assert_eq!(sparse.next_free_id(), 1088);

    // Partial preferred IDs (fewer than `file_count`, as in seeded discovery).
    let partial = SnapshotIdentityNamespace::validate(5, [FileId::new(2), FileId::new(9)])
        .expect("partial snapshot");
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
        SnapshotIdentityNamespace::validate(3, [FileId::new(4), FileId::new(1), FileId::new(4)]),
        Err(SnapshotIdentityError::Duplicate(FileId::new(4)))
    );

    assert_eq!(
        SnapshotIdentityNamespace::validate(2, [FileId::new(0), FileId::new(1), FileId::new(2)]),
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

/// `min(16 * files + 1024, 2^26)`, and nothing for no file.
#[test]
fn the_span_of_ids_grows_with_the_files_up_to_its_ceiling() {
    for (files, limit) in [
        (0, 0),
        (1, 1040),
        (2, 1056),
        (1000, 17_024),
        // The last count below the ceiling, the one that meets it, and beyond.
        (4_194_239, 67_108_848),
        (4_194_240, 67_108_864),
        (4_194_241, 67_108_864),
        (usize::MAX, 67_108_864),
    ] {
        assert_eq!(
            SnapshotIdentityNamespace::max_id_exclusive(files),
            limit,
            "{files} files"
        );
    }
}

/// The last ID of a bound is accepted and the next one refused.
#[test]
fn an_id_is_checked_against_each_bound_exactly() {
    let validate = |files, id| SnapshotIdentityNamespace::validate(files, [FileId::new(id)]);
    assert_eq!(validate(1, 1039).unwrap().next_free_id(), 1040);
    assert!(validate(1, 1040).is_err());
    let files = SnapshotIdentityNamespace::MAX_FILE_COUNT;
    assert_eq!(files, 67_108_864);
    assert_eq!(
        validate(files, 67_108_863).unwrap().next_free_id(),
        67_108_864
    );
    assert!(matches!(
        validate(files, 67_108_864),
        Err(SnapshotIdentityError::OutOfRange { .. })
    ));
    assert!(matches!(
        validate(1, FileId::MAX_INDEX),
        Err(SnapshotIdentityError::OutOfRange { .. })
    ));
    assert!(matches!(
        validate(1, FileId::MAX_INDEX + 1),
        Err(SnapshotIdentityError::ReservedOrInvalid(_))
    ));
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: None,
        rng_seed: proptest::test_runner::RngSeed::Fixed(204),
        ..ProptestConfig::with_cases(256)
    })]

    /// Any order of distinct IDs inside the span is accepted, and repeating
    /// one of them refuses the whole set.
    #[test]
    fn prop_distinct_ids_inside_the_span_are_accepted_in_any_order(
        ids in prop::collection::hash_set(0u32..1200, 1..40),
        repeated in any::<prop::sample::Index>(),
    ) {
        let ids: Vec<u32> = ids.into_iter().collect();
        let files = ids.len() + 11;
        let as_ids = |raw: &[u32]| raw.iter().copied().map(FileId::new).collect::<Vec<_>>();
        let namespace = SnapshotIdentityNamespace::validate(files, as_ids(&ids));
        let highest = *ids.iter().max().unwrap();
        let found = namespace.map(|found| (found.file_count(), found.next_free_id()));
        prop_assert_eq!(found, Ok((files, highest + 1)));
        let twice = *repeated.get(&ids);
        let mut ids = ids;
        ids.push(twice);
        prop_assert_eq!(
            SnapshotIdentityNamespace::validate(files, as_ids(&ids)),
            Err(SnapshotIdentityError::Duplicate(FileId::new(twice)))
        );
    }
}
