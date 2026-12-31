// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Validated snapshot file-identity namespace shared across `vlie-store`,
//! `vlie-vfs`, and `vlie-workspace`.

use std::fmt;

use super::FileId;

/// Largest [`FileId`] index permitted inside a persisted or sibling snapshot.
///
/// The 26-bit ceiling (`67_108_863`) accommodates workspaces of up to four
/// million files under the 16x sparsity factor while leaving more than two
/// billion fresh IDs below [`FileId::MAX_INDEX`] for post-attach allocations,
/// compilation views, and temporary clones.
const SNAPSHOT_MAX_FILE_ID: u32 = (1 << 26) - 1;

/// Multiplicative headroom above a snapshot's file count for legitimate
/// non-contiguous IDs left by multi-compilation views, deletions, and temporary
/// revisions.
const SNAPSHOT_ID_SPAN_FACTOR: u64 = 16;

/// Fixed headroom above a snapshot's file count so small workspaces remain
/// valid after repeated temporary clones, views, or file churn.
const SNAPSHOT_ID_SLACK: u64 = 1024;

/// Why a snapshot's preferred [`FileId`] set failed validation before
/// allocation.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SnapshotIdentityError {
    /// The snapshot claims more files than the supported snapshot namespace can
    /// represent.
    FileCountOutOfRange {
        /// File count declared by the snapshot.
        file_count: usize,
        /// Maximum supported file count.
        max: usize,
    },
    /// A preferred ID is [`FileId::INVALID`] or has [`FileId::RESERVED_BIT`]
    /// set.
    ReservedOrInvalid(FileId),
    /// A preferred ID exceeds [`SnapshotIdentityNamespace::MAX_FILE_ID`].
    OutOfRange {
        /// The offending preferred ID.
        id: FileId,
        /// Inclusive upper bound of the supported snapshot namespace.
        max: u32,
    },
    /// A preferred ID is too sparse relative to the snapshot's file count.
    ExceedsFileCountBound {
        /// The offending preferred ID.
        id: FileId,
        /// File count declared by the snapshot.
        file_count: usize,
        /// Exclusive upper bound allowed for `file_count`.
        limit_exclusive: u32,
    },
    /// Two snapshot entries claim the same preferred [`FileId`].
    Duplicate(FileId),
    /// The snapshot supplied more preferred IDs than its declared file count.
    TooManyIds {
        /// Number of preferred IDs observed when the limit was exceeded.
        count: usize,
        /// File count declared by the snapshot.
        file_count: usize,
    },
}

impl fmt::Display for SnapshotIdentityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FileCountOutOfRange { file_count, max } => {
                write!(f, "snapshot file count {file_count} exceeds maximum {max}")
            }
            Self::ReservedOrInvalid(id) => {
                write!(f, "snapshot contains invalid or reserved file id {id}")
            }
            Self::OutOfRange { id, max } => {
                write!(f, "snapshot file id {id} exceeds supported range {max}")
            }
            Self::ExceedsFileCountBound {
                id,
                file_count,
                limit_exclusive,
            } => write!(
                f,
                "snapshot file id {id} exceeds bound {limit_exclusive} for {file_count} files"
            ),
            Self::Duplicate(id) => write!(f, "snapshot contains duplicate file id {id}"),
            Self::TooManyIds { count, file_count } => write!(
                f,
                "snapshot provides {count} preferred file ids for {file_count} files"
            ),
        }
    }
}

impl std::error::Error for SnapshotIdentityError {}

/// A validated snapshot preferred-[`FileId`] namespace whose uniqueness,
/// non-reserved status, supported range, and density relative to `file_count`
/// have been verified before any VFS allocation or allocator advancement.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct SnapshotIdentityNamespace {
    file_count: usize,
    id_count: usize,
    max_id: Option<FileId>,
}

impl SnapshotIdentityNamespace {
    /// Inclusive maximum [`FileId`] index supported in a snapshot.
    pub const MAX_FILE_ID: u32 = SNAPSHOT_MAX_FILE_ID;

    /// Maximum number of distinct files supported in a snapshot.
    pub const MAX_FILE_COUNT: usize = (SNAPSHOT_MAX_FILE_ID as usize) + 1;

    /// Multiplicative span factor allowed relative to the snapshot's file count.
    pub const SPAN_FACTOR: u64 = SNAPSHOT_ID_SPAN_FACTOR;

    /// Fixed additive slack allowed above `file_count * SPAN_FACTOR`.
    pub const SLACK: u64 = SNAPSHOT_ID_SLACK;

    /// Exclusive upper bound on preferred [`FileId`] indices for a snapshot of
    /// `file_count` files.
    ///
    /// Returns `0` for an empty snapshot (`file_count == 0`), and otherwise
    /// `min(file_count * SPAN_FACTOR + SLACK, MAX_FILE_ID + 1)`.
    #[must_use]
    pub fn max_id_exclusive(file_count: usize) -> u32 {
        if file_count == 0 {
            return 0;
        }
        let ceiling = u64::from(Self::MAX_FILE_ID) + 1;
        let bound = (file_count as u64)
            .saturating_mul(Self::SPAN_FACTOR)
            .saturating_add(Self::SLACK)
            .min(ceiling);
        // `bound <= ceiling == 1 << 26 <= u32::MAX`, so the narrowing is exact.
        bound as u32
    }

    /// Validate all preferred [`FileId`]s of a snapshot containing `file_count`
    /// files before any VFS reservation or allocation takes place.
    ///
    /// # Errors
    ///
    /// Returns [`SnapshotIdentityError`] when `file_count` exceeds
    /// [`Self::MAX_FILE_COUNT`], any preferred ID is invalid or reserved, any
    /// ID exceeds [`Self::MAX_FILE_ID`] or [`Self::max_id_exclusive`], the
    /// iterator yields more than `file_count` IDs, or any ID is duplicated.
    pub fn validate(
        file_count: usize,
        ids: impl IntoIterator<Item = FileId>,
    ) -> Result<Self, SnapshotIdentityError> {
        if file_count > Self::MAX_FILE_COUNT {
            return Err(SnapshotIdentityError::FileCountOutOfRange {
                file_count,
                max: Self::MAX_FILE_COUNT,
            });
        }
        let limit_exclusive = Self::max_id_exclusive(file_count);
        let iter = ids.into_iter();
        let initial_cap = iter.size_hint().0.min(file_count).min(65_536);
        let mut seen: Vec<u32> = Vec::with_capacity(initial_cap);

        for id in iter {
            if !id.is_valid() {
                return Err(SnapshotIdentityError::ReservedOrInvalid(id));
            }
            let raw = id.index();
            if raw > Self::MAX_FILE_ID {
                return Err(SnapshotIdentityError::OutOfRange {
                    id,
                    max: Self::MAX_FILE_ID,
                });
            }
            if raw >= limit_exclusive {
                return Err(SnapshotIdentityError::ExceedsFileCountBound {
                    id,
                    file_count,
                    limit_exclusive,
                });
            }
            if seen.len() >= file_count {
                return Err(SnapshotIdentityError::TooManyIds {
                    count: seen.len() + 1,
                    file_count,
                });
            }
            seen.push(raw);
        }

        seen.sort_unstable();
        for pair in seen.windows(2) {
            if pair[0] == pair[1] {
                return Err(SnapshotIdentityError::Duplicate(FileId::new(pair[0])));
            }
        }

        let max_id = seen.last().copied().map(FileId::new);
        Ok(Self {
            file_count,
            id_count: seen.len(),
            max_id,
        })
    }

    /// Declared file count validated for this snapshot.
    #[must_use]
    pub const fn file_count(&self) -> usize {
        self.file_count
    }

    /// Number of validated preferred IDs covered by this namespace.
    #[must_use]
    pub const fn id_count(&self) -> usize {
        self.id_count
    }

    /// Highest validated preferred [`FileId`], or `None` when no preferred IDs
    /// were present.
    #[must_use]
    pub const fn max_id(&self) -> Option<FileId> {
        self.max_id
    }

    /// First [`FileId`] index strictly past every validated preferred ID in
    /// this snapshot, guaranteed to remain well below [`FileId::MAX_INDEX`].
    #[must_use]
    pub const fn next_free_id(&self) -> u32 {
        match self.max_id {
            Some(id) => id.0 + 1,
            None => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
