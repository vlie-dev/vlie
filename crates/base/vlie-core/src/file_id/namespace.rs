// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Validated snapshot file-identity namespace shared across `vlie-store`,
//! `vlie-vfs`, and `vlie-workspace`.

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
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, thiserror::Error)]
pub enum SnapshotIdentityError {
    /// The snapshot claims more files than the supported snapshot namespace can
    /// represent.
    #[error("snapshot file count {file_count} exceeds maximum {max}")]
    FileCountOutOfRange {
        /// File count declared by the snapshot.
        file_count: usize,
        /// Maximum supported file count.
        max: usize,
    },
    /// A preferred ID is [`FileId::INVALID`] or has [`FileId::RESERVED_BIT`]
    /// set.
    #[error("snapshot contains invalid or reserved file id {0}")]
    ReservedOrInvalid(FileId),
    /// A preferred ID exceeds [`SnapshotIdentityNamespace::MAX_FILE_ID`].
    #[error("snapshot file id {id} exceeds supported range {max}")]
    OutOfRange {
        /// The offending preferred ID.
        id: FileId,
        /// Inclusive upper bound of the supported snapshot namespace.
        max: u32,
    },
    /// A preferred ID is too sparse relative to the snapshot's file count.
    #[error("snapshot file id {id} exceeds bound {limit_exclusive} for {file_count} files")]
    ExceedsFileCountBound {
        /// The offending preferred ID.
        id: FileId,
        /// File count declared by the snapshot.
        file_count: usize,
        /// Exclusive upper bound allowed for `file_count`.
        limit_exclusive: u32,
    },
    /// Two snapshot entries claim the same preferred [`FileId`].
    #[error("snapshot contains duplicate file id {0}")]
    Duplicate(FileId),
    /// The snapshot supplied more preferred IDs than its declared file count.
    #[error("snapshot provides {count} preferred file ids for {file_count} files")]
    TooManyIds {
        /// Number of preferred IDs observed when the limit was exceeded.
        count: usize,
        /// File count declared by the snapshot.
        file_count: usize,
    },
}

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
