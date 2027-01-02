// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Immutable binary archive source for tests of the classpath's consumers.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use vlie_core::ContentHash;
use vlie_salsa::{ArchiveContent, ArchiveDirectory, ArchiveSource, JarEntry, VlieDatabase};

/// A copy-on-write fixture builder. Installing it attaches an immutable
/// source snapshot, so a later edit to the builder cannot change an active
/// database or its snapshots until installation is requested.
#[derive(Clone, Default)]
pub struct MemoryArchiveSource {
    archives: Arc<BTreeMap<PathBuf, ArchiveContent>>,
}

impl MemoryArchiveSource {
    /// Create an empty, isolated archive source.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register the actual ZIP bytes and return their classpath identity.
    pub fn zip(&mut self, path: impl Into<PathBuf>, bytes: impl Into<Arc<[u8]>>) -> JarEntry {
        let path = path.into();
        let bytes = bytes.into();
        let hash = *ContentHash::of_archive_bytes(&bytes).as_bytes();
        Arc::make_mut(&mut self.archives).insert(path.clone(), ArchiveContent::Zip(bytes));
        JarEntry::new(path, hash)
    }

    /// Register the ordinary files of a class directory. Names are relative,
    /// slash-delimited paths, identical to paths in a directory index.
    pub fn directory(
        &mut self,
        path: impl Into<PathBuf>,
        files: impl IntoIterator<Item = (String, Vec<u8>)>,
    ) -> JarEntry {
        let path = path.into();
        let files = files
            .into_iter()
            .map(|(name, bytes)| (name, Arc::<[u8]>::from(bytes)))
            .collect();
        let directory =
            ArchiveDirectory::new(files).expect("valid class directory fixture entries");
        let hash = *directory.identity().as_bytes();
        Arc::make_mut(&mut self.archives)
            .insert(path.clone(), ArchiveContent::Directory(Arc::new(directory)));
        JarEntry::new(path, hash)
    }

    /// Remove an archive's availability while holding its classpath identity.
    pub fn remove(&mut self, path: &std::path::Path) {
        Arc::make_mut(&mut self.archives).remove(path);
    }

    /// Include the entries of another fixture in this source snapshot.
    pub fn extend(&mut self, other: &Self) {
        Arc::make_mut(&mut self.archives).extend(
            other
                .archives
                .iter()
                .map(|(path, content)| (path.clone(), content.clone())),
        );
    }

    /// Attach this snapshot to a database. Missing paths never fall back to
    /// the filesystem adapter.
    pub fn install(&self, db: &mut VlieDatabase) {
        db.set_archive_source(ArchiveSource::Memory(Arc::clone(&self.archives)));
    }
}
