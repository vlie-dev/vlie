// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Monotonic allocation of live file identities.

use std::sync::atomic::{AtomicU32, Ordering};

use super::{FileId, SnapshotIdentityNamespace};

/// Shared monotonic allocator for a live file identity namespace. A caller
/// continuing an existing namespace starts at its first unused identity.
/// Unlike snapshot IDs, live allocations may use the entire 31-bit range.
pub struct FileIdAllocator(AtomicU32);

impl FileIdAllocator {
    /// Start a namespace at its first unused identity.
    ///
    /// # Panics
    ///
    /// Panics if the starting identity is reserved.
    pub fn new(first_unused: FileId) -> Self {
        assert!(first_unused.is_valid(), "reserved initial file identity");
        Self(AtomicU32::new(first_unused.index()))
    }

    /// The exclusive end of allocated and reserved identities.
    pub fn allocated_end(&self) -> u32 {
        self.0.load(Ordering::Relaxed)
    }

    /// Reserve a validated snapshot's identities without rewinding the
    /// live namespace. Fresh allocations cannot collide with them.
    pub fn reserve(&self, namespace: &SnapshotIdentityNamespace) {
        self.0
            .fetch_max(namespace.next_free_id(), Ordering::Relaxed);
    }

    /// Allocate the next fresh identity, including across shared callers.
    ///
    /// # Panics
    ///
    /// Panics when all non-reserved file identities have been issued.
    pub fn allocate(&self) -> FileId {
        loop {
            let current = self.allocated_end();
            assert!(
                current <= FileId::MAX_INDEX,
                "invariant: FileId namespace exhausted (next_id={current})"
            );
            if self
                .0
                .compare_exchange_weak(current, current + 1, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
            {
                return FileId::new(current);
            }
        }
    }
}
