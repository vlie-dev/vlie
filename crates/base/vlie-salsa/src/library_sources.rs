// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source archive access for an immutable classpath view.

use std::path::Path;
use std::sync::Arc;

/// The entries of an opened library source archive.
///
/// Entry indexes and names are stable for the opened archive; a failed read
/// returns `None` without changing the order of its entries.
pub trait SourceArchive {
    /// Total number of entries in the archive.
    fn len(&self) -> usize;

    /// Returns `true` when the archive contains no entries.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Resolves `name` to its zero-based entry index when present.
    fn index_for_name(&self, name: &str) -> Option<usize>;

    /// Returns the archive-relative entry name at `index`.
    fn name_for_index(&self, index: usize) -> Option<String>;

    /// Opens the raw entry bytes for bounded reading and decoding by the caller.
    fn open_index(&mut self, index: usize) -> Option<Box<dyn std::io::Read + '_>>;
}

/// Access to a classpath's attached source archives.
///
/// A reader installed in a classpath input represents a stable view of the
/// archives. When that view changes, the host replaces its [`LibrarySources`]
/// handle so Salsa invalidates dependent source queries.
pub trait LibrarySourceReader: Send + Sync {
    /// Opens `archive` for indexed lookup and entry reads.
    fn open_archive(&self, archive: &Path) -> Option<Box<dyn SourceArchive>>;

    /// Returns whether `archive` exists and is readable as a file.
    fn archive_exists(&self, archive: &Path) -> bool;
}

/// Shared source reader associated with a classpath input. Its identity
/// is part of the input revision, while opening an archive stays lazy.
#[derive(Clone)]
pub struct LibrarySources(Arc<dyn LibrarySourceReader>);

impl LibrarySources {
    /// Wraps an immutable reader view for a classpath.
    pub fn new(reader: Arc<dyn LibrarySourceReader>) -> Self {
        Self(reader)
    }

    /// Accesses the reader of this classpath view.
    pub fn reader(&self) -> &dyn LibrarySourceReader {
        self.0.as_ref()
    }
}

impl PartialEq for LibrarySources {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for LibrarySources {}

impl std::fmt::Debug for LibrarySources {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LibrarySources")
            .finish_non_exhaustive()
    }
}
