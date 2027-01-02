// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use vlie_project_model::format::editorconfig::EditorConfigSource;

/// Configuration files held entirely in memory within one workspace.
pub struct MemoryEditorConfigSource {
    root: PathBuf,
    files: BTreeMap<PathBuf, Vec<u8>>,
}

impl MemoryEditorConfigSource {
    /// Create an empty source confined to `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            files: BTreeMap::new(),
        }
    }

    /// Set a file's contents, relative to the source root.
    pub fn insert(&mut self, path: impl AsRef<Path>, content: impl AsRef<[u8]>) {
        self.files
            .insert(self.root.join(path), content.as_ref().to_vec());
    }
}

impl EditorConfigSource for MemoryEditorConfigSource {
    fn contains(&self, directory: &Path) -> bool {
        directory.starts_with(&self.root)
    }

    fn read(&self, path: &Path, limit: u64) -> io::Result<String> {
        let bytes = self.files.get(path).ok_or(io::ErrorKind::NotFound)?;
        if bytes.len() as u64 > limit {
            return Err(io::ErrorKind::InvalidData.into());
        }
        String::from_utf8(bytes.clone())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }
}
