// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scripted atomic model-template cache observations.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use vlie_sync_core::template::TemplateCacheSource;

#[derive(Default)]
struct State {
    files: BTreeMap<PathBuf, Vec<u8>>,
    fail_writes: BTreeMap<PathBuf, io::ErrorKind>,
    marker_on_read: BTreeMap<PathBuf, PathBuf>,
}

/// Atomic memory cache with scripted write failure and a marker becoming
/// visible while a reader is loading a template.
#[derive(Default)]
pub struct MemoryTemplateCache(Mutex<State>);

impl MemoryTemplateCache {
    pub fn file(&self, path: impl Into<PathBuf>, bytes: impl AsRef<[u8]>) {
        self.0
            .lock()
            .files
            .insert(path.into(), bytes.as_ref().to_vec());
    }

    pub fn fail_write(&self, path: impl Into<PathBuf>, error: io::ErrorKind) {
        self.0.lock().fail_writes.insert(path.into(), error);
    }

    pub fn mark_during_read(&self, model: impl Into<PathBuf>, marker: impl Into<PathBuf>) {
        self.0
            .lock()
            .marker_on_read
            .insert(model.into(), marker.into());
    }
}

impl TemplateCacheSource for MemoryTemplateCache {
    fn marker_present(&self, path: &Path) -> bool {
        self.0.lock().files.contains_key(path)
    }

    fn read_regular(&self, path: &Path) -> io::Result<Vec<u8>> {
        let mut state = self.0.lock();
        let value = state
            .files
            .get(path)
            .cloned()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound));
        if let Some(marker) = state.marker_on_read.remove(path) {
            state.files.insert(marker, Vec::new());
        }
        value
    }

    fn replace(&self, path: &Path, contents: &[u8]) -> io::Result<()> {
        let mut state = self.0.lock();
        if let Some(error) = state.fail_writes.remove(path) {
            return Err(error.into());
        }
        state.files.insert(path.to_path_buf(), contents.to_vec());
        Ok(())
    }

    fn remove(&self, path: &Path) {
        self.0.lock().files.remove(path);
    }
}
