// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Immutable backing of classpath archives. The database tracks replacement
//! of the source independently of the identities by which archives are read.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use vlie_core::ContentHash;

/// Which backing supplies classpath contents to the library index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ArchiveSource {
    /// The archive is opened from its registered file or directory path.
    #[default]
    FileSystem,
    /// An immutable snapshot of archives supplied directly to the database.
    Memory(Arc<BTreeMap<PathBuf, ArchiveContent>>),
}

impl ArchiveSource {
    /// Select the backing of `path`. An absent path in an explicit memory
    /// source is missing, with no attempt to open it on disk.
    pub fn content(&self, path: &Path) -> ArchiveContent {
        match self {
            Self::FileSystem => ArchiveContent::FileSystem,
            Self::Memory(archives) => archives
                .get(path)
                .cloned()
                .unwrap_or(ArchiveContent::Missing),
        }
    }
}

/// An archive's raw contents at the boundary before binary decoding.
#[derive(Clone, PartialEq, Eq, salsa::SalsaValue)]
pub enum ArchiveContent {
    /// Read the registered file or directory with the filesystem adapter.
    FileSystem,
    /// The original bytes of a ZIP-format archive, including `ct.sym`.
    Zip(Arc<[u8]>),
    /// The entries of an immutable class directory.
    Directory(Arc<ArchiveDirectory>),
    /// The source has no readable archive at this location.
    Missing,
}

impl std::fmt::Debug for ArchiveContent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::FileSystem => f.write_str("FileSystem"),
            Self::Zip(bytes) => f.debug_struct("Zip").field("len", &bytes.len()).finish(),
            Self::Directory(directory) => directory.fmt(f),
            Self::Missing => f.write_str("Missing"),
        }
    }
}

/// Owned relative entries of an immutable class directory with the same
/// content identity as a directory scanned from the filesystem.
#[derive(Clone, PartialEq, Eq, salsa::SalsaValue)]
pub struct ArchiveDirectory {
    files: BTreeMap<String, Arc<[u8]>>,
    identity: ContentHash,
}

impl std::fmt::Debug for ArchiveDirectory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArchiveDirectory")
            .field("files", &self.files.len())
            .field("identity", &self.identity)
            .finish()
    }
}

/// Backdate unchanged archive contents when a replacement source supplies
/// another archive. Readers depend on the resolved path, not on all entries.
#[salsa::tracked(returns(clone))]
pub(crate) fn archive_content_at<'db>(
    db: &'db dyn crate::Db,
    path: crate::InternedPath<'db>,
) -> ArchiveContent {
    db.archive_source()
        .content(Path::new(path.path(db).as_str()))
}

impl ArchiveDirectory {
    /// Build from slash-delimited relative files. Invalid relative paths
    /// are rejected before the contents can enter the database.
    pub fn new(files: BTreeMap<String, Arc<[u8]>>) -> std::io::Result<Self> {
        if files.keys().any(|name| {
            name.is_empty()
                || name.contains('\\')
                || name.split('/').any(|part| matches!(part, "" | "." | ".."))
                || !Path::new(name)
                    .components()
                    .all(|part| matches!(part, Component::Normal(_)))
        }) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "invalid class directory entry path",
            ));
        }
        let identity = vlie_runtime::archive_hash::class_directory_identity(
            files
                .iter()
                .filter(|(name, _)| {
                    name.ends_with(".class") || vlie_core::classpath_service_name(name).is_some()
                })
                .map(|(name, bytes)| (name.as_str(), ContentHash::of_bytes(bytes))),
        );
        Ok(Self { files, identity })
    }

    /// The class directory identity, including its service descriptors.
    pub fn identity(&self) -> ContentHash {
        self.identity
    }

    /// The entries in relative-path order.
    pub fn entries(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.files
            .iter()
            .map(|(path, bytes)| (path.as_str(), bytes.as_ref()))
    }

    /// The contents of one relative entry.
    pub fn file(&self, path: &str) -> Option<&[u8]> {
        self.files.get(path).map(AsRef::as_ref)
    }
}
