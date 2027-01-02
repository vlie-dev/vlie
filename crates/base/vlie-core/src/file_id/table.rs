// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Session-local file and view identity storage.

use std::collections::BTreeMap;
use std::sync::Arc;

use rustc_hash::FxHashMap;

use super::{FileId, FileIdAllocator, SnapshotIdentityNamespace};

/// Sparse physical entries and compilation-view identities within a session.
/// Each physical identity owns exactly one value, regardless of the number
/// of views. The physical map stores only allocated physical entries, in
/// ascending identity order, independent of gaps in the namespace.
/// Cloning copies the retained values and view mappings but shares the live
/// allocator, so new identities cannot collide across temporary revisions.
#[derive(Clone)]
pub struct FileTable<T> {
    physical: BTreeMap<FileId, T>,
    next_id: Arc<FileIdAllocator>,
    view_of: FxHashMap<FileId, FileId>,
    views: FxHashMap<FileId, Vec<FileId>>,
}

impl<T> FileTable<T> {
    /// A new session-local identity table with no physical entries or views.
    pub fn new() -> Self {
        Self {
            physical: BTreeMap::new(),
            next_id: Arc::new(FileIdAllocator::new(FileId::new(0))),
            view_of: FxHashMap::default(),
            views: FxHashMap::default(),
        }
    }

    /// The physical storage, including retained values for deleted files.
    /// This ordered sparse map excludes view identities and unallocated gaps.
    pub fn physical_entries(&self) -> &BTreeMap<FileId, T> {
        &self.physical
    }

    /// A value held under either a physical identity or one of its views.
    pub fn entry(&self, id: FileId) -> Option<&T> {
        self.physical.get(&self.file_of(id))
    }

    /// Mutate a physical value after resolving the corresponding identity.
    /// View identities do not have their own mutable storage slots.
    pub fn physical_entry_mut(&mut self, primary: FileId) -> Option<&mut T> {
        self.physical.get_mut(&primary)
    }

    /// Advance the shared namespace past a validated snapshot reservation.
    pub fn reserve_snapshot_namespace(&self, namespace: &SnapshotIdentityNamespace) {
        self.next_id.reserve(namespace);
    }

    /// Store one new physical value, reusing a preferred identity only if
    /// it is valid, reserved or allocated by this session's shared allocator,
    /// and unoccupied by either another physical value or a view.
    ///
    /// # Panics
    ///
    /// Panics if fresh allocation is necessary and the identity namespace
    /// is exhausted.
    pub fn insert(&mut self, preferred: Option<FileId>, value: T) -> FileId {
        let allocated_end = self.next_id.allocated_end();
        let id = match preferred {
            Some(id)
                if id.is_valid()
                    && id.index() < allocated_end
                    && !self.view_of.contains_key(&id)
                    && !self.physical.contains_key(&id) =>
            {
                id
            }
            _ => self.next_id.allocate(),
        };
        self.physical.insert(id, value);
        id
    }

    /// Allocate another view of an existing physical value. A view of a
    /// view resolves to the same primary, without allocating a value slot.
    ///
    /// # Panics
    ///
    /// Panics if the file is unregistered or the identity namespace is exhausted.
    pub fn add_view(&mut self, id: FileId) -> FileId {
        let primary = self.file_of(id);
        assert!(
            self.physical.contains_key(&primary),
            "invariant: add_view requires a registered file id ({primary})"
        );
        let view = self.next_id.allocate();
        self.view_of.insert(view, primary);
        self.views.entry(primary).or_default().push(view);
        view
    }

    /// Resolve a compilation view to its physical identity. All other IDs,
    /// including unregistered IDs, resolve to themselves.
    pub fn file_of(&self, id: FileId) -> FileId {
        self.view_of.get(&id).copied().unwrap_or(id)
    }

    /// Return the physical identity first, followed by its views in the
    /// order they were allocated.
    pub fn ids_of(&self, id: FileId) -> Vec<FileId> {
        let primary = self.file_of(id);
        let views = self.views.get(&primary);
        let mut ids = Vec::with_capacity(1 + views.map_or(0, Vec::len));
        ids.push(primary);
        if let Some(views) = views {
            ids.extend(views.iter().copied());
        }
        ids
    }
}

impl<T> Default for FileTable<T> {
    fn default() -> Self {
        Self::new()
    }
}
