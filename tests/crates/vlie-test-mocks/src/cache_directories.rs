// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory cache selection observations and attempted writes.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

use vlie_sync_core::process::CacheDirectorySource;
use vlie_sync_inputs::hashes::BuildDiscoverySource;

use crate::MemoryWorkspaceSource;

/// The build files, directory metadata, and outcomes of cache write probes.
/// Creating a fallback records the attempted path without performing disk I/O.
pub struct MemoryCacheDirectories {
    pub files: MemoryWorkspaceSource,
    roots: [PathBuf; 2],
    denied: BTreeMap<PathBuf, io::ErrorKind>,
    unwritable: BTreeSet<PathBuf>,
    cannot_create: BTreeSet<PathBuf>,
    pub probes: RefCell<Vec<PathBuf>>,
    pub creations: RefCell<Vec<PathBuf>>,
}

impl MemoryCacheDirectories {
    pub fn new(root: impl Into<PathBuf>, roots: [PathBuf; 2]) -> Self {
        Self {
            files: MemoryWorkspaceSource::new(root),
            roots,
            denied: BTreeMap::new(),
            unwritable: BTreeSet::new(),
            cannot_create: BTreeSet::new(),
            probes: RefCell::new(Vec::new()),
            creations: RefCell::new(Vec::new()),
        }
    }

    pub fn deny_entry(&mut self, path: impl Into<PathBuf>, error: io::ErrorKind) {
        self.denied.insert(path.into(), error);
    }

    pub fn deny_write(&mut self, path: impl Into<PathBuf>) {
        self.unwritable.insert(path.into());
    }

    pub fn deny_creation(&mut self, path: impl Into<PathBuf>) {
        self.cannot_create.insert(path.into());
    }
}

impl CacheDirectorySource for MemoryCacheDirectories {
    fn files(&self) -> &dyn BuildDiscoverySource {
        &self.files
    }

    fn entry(&self, path: &Path) -> io::Result<()> {
        if let Some(error) = self.denied.get(path) {
            return Err((*error).into());
        }
        self.files.entry_no_follow(path)
    }

    fn probe(&self, path: &Path) -> bool {
        self.probes.borrow_mut().push(path.to_path_buf());
        !self.unwritable.contains(path)
    }

    fn create_directory(&self, path: &Path) -> bool {
        self.creations.borrow_mut().push(path.to_path_buf());
        !self.cannot_create.contains(path)
    }

    fn fallback_roots(&self) -> [PathBuf; 2] {
        self.roots.clone()
    }
}
