// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An in-memory substitute for the user configuration text source.

use std::io::{self, ErrorKind, Read as _};
use std::path::{Path, PathBuf};

use rustc_hash::FxHashMap;
use vlie_config::ConfigSource;

enum ConfigFile {
    Bytes(Vec<u8>),
    Refused(ErrorKind),
}

/// A configuration source with explicit byte contents or read errors at
/// individual paths. Unlisted paths are absent.
#[derive(Default)]
pub struct MemoryConfigSource {
    files: FxHashMap<PathBuf, ConfigFile>,
}

impl MemoryConfigSource {
    /// Set the bytes available at `path`, including malformed UTF-8.
    pub fn insert(&mut self, path: impl Into<PathBuf>, bytes: &[u8]) {
        self.files
            .insert(path.into(), ConfigFile::Bytes(bytes.to_vec()));
    }

    /// Make a path unreadable with a specified I/O error kind.
    pub fn refuse(&mut self, path: impl Into<PathBuf>, kind: ErrorKind) {
        self.files.insert(path.into(), ConfigFile::Refused(kind));
    }
}

impl ConfigSource for MemoryConfigSource {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        match self.files.get(path) {
            Some(ConfigFile::Bytes(bytes)) => {
                let mut text = String::new();
                bytes.as_slice().read_to_string(&mut text)?;
                Ok(text)
            }
            Some(ConfigFile::Refused(kind)) => Err(io::Error::from(*kind)),
            None => Err(io::Error::from(ErrorKind::NotFound)),
        }
    }
}
