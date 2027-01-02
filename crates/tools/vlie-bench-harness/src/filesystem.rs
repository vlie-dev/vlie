// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Filesystem observations used in benchmark setup and cache accounting.

use std::path::Path;

/// The directory and file metadata the benchmark needs from its filesystem.
pub trait Filesystem {
    /// Whether a path names a directory, following links.
    fn is_dir(&self, path: &Path) -> bool;

    /// Lengths of ordinary files under a path (or of the file itself).
    /// Missing and unreadable entries contribute nothing.
    fn file_lengths(&self, path: &Path) -> Vec<u64>;
}

/// The host filesystem used by the benchmark commands.
pub struct OsFilesystem;

impl Filesystem for OsFilesystem {
    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn file_lengths(&self, path: &Path) -> Vec<u64> {
        walkdir::WalkDir::new(path)
            .into_iter()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_type().is_file())
            .filter_map(|entry| entry.metadata().ok())
            .map(|meta| meta.len())
            .collect()
    }
}
