// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory observations of resolved classpath entries.

use std::io;
use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_sync_core::resolve::{ClasspathSource, ResolveError};

/// Scripted archive and class directory observations without disk reads.
#[derive(Default)]
pub struct MemoryClasspathSource {
    hashes: FxHashMap<PathBuf, Result<[u8; 16], io::ErrorKind>>,
    directories: FxHashSet<PathBuf>,
    hashed: Mutex<Vec<PathBuf>>,
    probed: Mutex<Vec<PathBuf>>,
}

impl MemoryClasspathSource {
    /// Register the fingerprint of an archive.
    pub fn archive(&mut self, path: impl Into<PathBuf>, hash: [u8; 16]) {
        self.hashes.insert(path.into(), Ok(hash));
    }

    /// Register a class directory and its content fingerprint.
    pub fn directory(&mut self, path: impl Into<PathBuf>, hash: [u8; 16]) {
        let path = path.into();
        self.directories.insert(path.clone());
        self.archive(path, hash);
    }

    /// Script an error when a path is fingerprinted.
    pub fn fail_hash(&mut self, path: impl Into<PathBuf>, error: io::ErrorKind) {
        self.hashes.insert(path.into(), Err(error));
    }

    /// All paths fingerprinted, in invocation order.
    pub fn hashed_paths(&self) -> Vec<PathBuf> {
        self.hashed.lock().clone()
    }

    /// All paths checked for directory status, in invocation order.
    pub fn directory_probes(&self) -> Vec<PathBuf> {
        self.probed.lock().clone()
    }
}

impl ClasspathSource for MemoryClasspathSource {
    fn hash(&self, path: &Path) -> Result<[u8; 16], ResolveError> {
        self.hashed.lock().push(path.to_path_buf());
        self.hashes
            .get(path)
            .copied()
            .unwrap_or(Err(io::ErrorKind::NotFound))
            .map_err(|error| ResolveError::IoError(error.into()))
    }

    fn is_directory(&self, path: &Path) -> bool {
        self.probed.lock().push(path.to_path_buf());
        self.directories.contains(path)
    }
}
