// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory filesystem substitute for development tooling.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

use vlie_xtask_core::filesystem::ReadFileSystem;

/// Files and directories held in memory. Directory entries follow the same
/// immediate-child contract as the operating system reader.
#[derive(Clone, Default)]
pub struct MemoryFiles {
    files: BTreeMap<PathBuf, Vec<u8>>,
    directories: BTreeSet<PathBuf>,
}

impl MemoryFiles {
    /// Adds a directory and all its ancestors.
    pub fn directory(&mut self, path: &Path) {
        self.directories
            .extend(path.ancestors().map(Path::to_path_buf));
    }

    /// Adds a file and creates its ancestor directories.
    pub fn insert(&mut self, path: PathBuf, contents: impl Into<Vec<u8>>) {
        if let Some(parent) = path.parent() {
            self.directory(parent);
        }
        self.files.insert(path, contents.into());
    }
}

impl ReadFileSystem for MemoryFiles {
    fn read_text(&self, path: &Path) -> io::Result<String> {
        let bytes = self.files.get(path).ok_or(io::ErrorKind::NotFound)?;
        String::from_utf8(bytes.to_vec())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    fn children(&self, path: &Path) -> io::Result<Vec<PathBuf>> {
        if self.files.contains_key(path) {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        if !self.directories.contains(path) {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(self
            .directories
            .iter()
            .chain(self.files.keys())
            .filter(|entry| entry.parent() == Some(path))
            .cloned()
            .collect())
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.directories.contains(path)
    }

    fn file_len(&self, path: &Path) -> Option<u64> {
        self.files
            .get(path)
            .and_then(|bytes| u64::try_from(bytes.len()).ok())
    }
}
