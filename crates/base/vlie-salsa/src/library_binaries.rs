// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Immutable binary archive views associated with a classpath.

use std::path::Path;
use std::sync::Arc;

/// The host's answer for a binary archive in its classpath view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BinaryArchive {
    /// The entry is owned by the filesystem adapter.
    Filesystem,
    /// The host owns the entry, but its bytes cannot be read.
    Unreadable,
    /// The immutable bytes of an opened ZIP-based archive.
    Bytes(Arc<[u8]>),
}

/// Provides the binary archives owned by a host classpath view.
///
/// Every read of the same identity returns the same immutable bytes or
/// failure. A changed view replaces its [`LibraryBinaries`] handle, so
/// class indexes, members, callables and references invalidate together.
pub trait LibraryBinaryReader: Send + Sync {
    /// Reads the archive identified by `path` and its scanned digest.
    fn read_archive(&self, path: &Path, hash: [u8; 16]) -> BinaryArchive;
}

/// An immutable host reader handle whose identity is an input dependency.
#[derive(Clone)]
pub struct LibraryBinaries(Arc<dyn LibraryBinaryReader>);

impl LibraryBinaries {
    /// Wraps a reader for an immutable classpath view.
    pub fn new(reader: Arc<dyn LibraryBinaryReader>) -> Self {
        Self(reader)
    }

    /// Accesses the reader for this view.
    pub fn reader(&self) -> &dyn LibraryBinaryReader {
        self.0.as_ref()
    }
}

impl PartialEq for LibraryBinaries {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for LibraryBinaries {}

impl std::fmt::Debug for LibraryBinaries {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LibraryBinaries")
            .finish_non_exhaustive()
    }
}
