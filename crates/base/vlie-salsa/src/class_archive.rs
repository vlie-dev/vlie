// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Read-only class-archive reader port and its Salsa-tracked revision token.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use smol_str::SmolStr;

/// Monotonic identity of the [`ClassArchiveReader`] currently installed on a
/// [`crate::VlieDatabase`].
///
/// Stored in the database's `HIGH`-durability singleton handles so installing,
/// replacing, or clearing a reader cancels outstanding snapshots and
/// invalidates warm archive queries that read the port.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ClassArchiveReaderId(u64);

impl ClassArchiveReaderId {
    /// Sentinel identity when no [`ClassArchiveReader`] is installed.
    pub const NONE: Self = Self(0);

    /// Allocates a fresh non-zero identity for a newly installed reader.
    pub fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// Three-way outcome returned by [`ClassArchiveReader`] so queries distinguish
/// handled absences and stale content hashes from unhandled archive paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArchiveLookup<T> {
    /// The archive is managed by this reader, matches the requested content
    /// hash (when non-zero), and holds the requested data.
    Found(T),
    /// The archive is managed by this reader, so callers must not fall back to
    /// disk adapters. `replaced` is `true` when the archive's current content
    /// hash no longer matches a non-zero requested hash (REQ-3108), and
    /// `false` when the requested entry is simply absent.
    Missing {
        /// Whether the managed archive's content hash no longer matches the
        /// requested hash.
        replaced: bool,
    },
    /// This reader does not manage `path`; callers fall back to the real
    /// filesystem archive adapters.
    Unhandled,
}

/// Read-only port supplying archive class entries and raw `.class` bytes for
/// classpath archives without touching the filesystem.
///
/// Production databases leave this unset (`None`), so `vlie-library-index`
/// reads archives through its real ZIP, jimage, `ct.sym`, and class-directory
/// adapters. Tests can install an in-memory substitute (such as
/// `MemoryClassArchive` in `vlie-test-mocks`) paired with a content-hashed
/// [`crate::JarEntry`] in [`crate::ClasspathInput`].
pub trait ClassArchiveReader: Send + Sync {
    /// Lists `(fqn, entry_path)` pairs for the archive at
    /// `(path, hash, release)`.
    fn class_entries(
        &self,
        path: &Path,
        hash: [u8; 16],
        release: Option<u16>,
    ) -> ArchiveLookup<Vec<(SmolStr, SmolStr)>>;

    /// Reads raw `.class` bytes for `entry_path` from the archive at
    /// `(path, hash)`.
    fn read_class_bytes(
        &self,
        path: &Path,
        hash: [u8; 16],
        entry_path: &str,
    ) -> ArchiveLookup<Vec<u8>>;
}
